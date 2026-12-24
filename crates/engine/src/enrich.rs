//! Filling in what a record's provider didn't say, from the providers
//! that know: notices (both directions), authors, the print date and open
//! access.

use aspero_core::{
    Error, Field, FieldSet, IdKind, Notice, ProviderId, SourceRecord, Usage, WorkId,
};

use crate::{Attempt, Engine, Entry, LookupReport, LookupResult, cited, registry, resolve};

/// At most this many works are asked of the registry one by one, for
/// their notices, rather than in one list.
const SINGLY: usize = 10;

impl Engine {
    /// Adds editorial notices, in both directions, to records that another
    /// provider supplied, from the providers that report them in detail
    /// (Crossref), then from the index that lists PubMed's corrections
    /// (Europe PMC), asked by PMID, PMCID or DOI: an original then lists
    /// its corrections and retractions, a correction the work it corrects.
    /// Notices are typed as such and dated by when they appeared; one
    /// PubMed names by reference alone is found in the registry by its
    /// journal, volume and first page (one search each). A record that
    /// names no authors takes those the other's names, where the two are
    /// one work's, and the print date is the registry's, else Europe
    /// PMC's. Batched and cached, like lookups.
    pub async fn add_notices(&self, report: &mut LookupReport) {
        self.add_notices_besides(report, &[]).await;
    }

    /// As [`add_notices`](Self::add_notices), not asking the registry
    /// about the results `registry_said` marks: its notices are in them
    /// already (it found the work too).
    pub(crate) async fn add_notices_besides(
        &self,
        report: &mut LookupReport,
        registry_said: &[bool],
    ) {
        if let Some(entry) = self.registry() {
            let works: Vec<(usize, &SourceRecord)> = found_records(&report.results, |_| true)
                .filter(|(i, _)| !registry_said.get(*i).copied().unwrap_or(false))
                .collect();
            // A few works one by one: the registry's single works are
            // quicker than a list, and don't take the searches' (Crossref).
            let asked = if works.len() <= SINGLY {
                let mut asked = Asked::default();
                for work in works {
                    let one = self.ask_about(entry, [work], &mut report.usage).await;
                    asked.found.extend(one.found);
                    asked.failed.extend(one.failed);
                    asked.unrenewed.extend(one.unrenewed);
                }
                asked
            } else {
                self.ask_about(entry, works, &mut report.usage).await
            };
            asked.note_on(&mut report.results);
            for (i, found) in asked.found {
                if let Some(record) = report.results[i].record.as_mut() {
                    take_authors(record, &found);
                    record.work.issued_print = resolve::print_date(record, &found);
                    self.take_notices(record, found);
                }
            }
        }
        // PubMed's corrections, which the registry may lack, from the
        // index that lists them (Europe PMC), asked by PMID, else PMCID,
        // else DOI: a notice's own record says what it corrects, though
        // the record found names no PMID.
        let lists = |e: &&Entry| {
            e.provider.capabilities().corrections && !e.provider.capabilities().notices
        };
        let mut cited = Vec::new();
        for entry in self.entries.iter().filter(lists) {
            let provider = entry.provider.id();
            let kinds = &entry.provider.capabilities().lookup_kinds;
            let indexed = |r: &SourceRecord| {
                let of = |kind| r.ids.iter().find(|id| id.kind() == kind);
                let doi = || of(IdKind::Doi).filter(|_| kinds.contains(&IdKind::Doi));
                of(IdKind::Pmid)
                    .or_else(|| of(IdKind::Pmcid))
                    .or_else(doi)
                    .cloned()
            };
            // Its own records name their notices already.
            for (i, record) in found_records(&report.results, |r| r.source == provider) {
                cited.extend(cited::cited_in(i, record));
            }
            let wanted: Vec<(usize, WorkId)> =
                found_records(&report.results, |r| r.source != provider)
                    .filter_map(|(i, r)| Some((i, indexed(r)?)))
                    .collect();
            if wanted.is_empty() {
                continue;
            }
            let ids: Vec<WorkId> = wanted.iter().map(|(_, id)| id.clone()).collect();
            let answers = self
                .answers_at(entry, &ids, FieldSet::ALL, &mut report.usage)
                .await;
            for ((i, asked), answer) in wanted.into_iter().zip(answers) {
                report.results[i].note_failed(&answer.attempt);
                if let Some(error) = self.unrenewed(&answer) {
                    report.results[i].note(&provider, &error);
                }
                let found = answer.record;
                let Some(record) = report.results[i].record.as_mut() else {
                    continue;
                };
                // Found by DOI, the index's record may be another work's
                // that gives the DOI (an erratum's, in PubMed).
                let Some(found) = found.filter(|f| {
                    asked.kind() != IdKind::Doi || registry::disagreements(record, f).is_empty()
                }) else {
                    continue;
                };
                cited.extend(cited::cited_in(i, &found));
                take_authors(record, &found);
                record.work.issued_print = resolve::print_date(record, &found);
                self.take_notices(record, found);
            }
        }
        self.date_notices(report).await;
        self.resolve_cited(report, cited).await;
    }

    /// The sources [`add_notices`](Self::add_notices) asks: the DOI's
    /// registry, and the indexes that list corrections.
    pub(crate) fn notice_sources(&self) -> Vec<ProviderId> {
        let registry = self.registry().map(|e| e.provider.id());
        let lists = self.entries.iter().filter(|e| {
            e.provider.capabilities().corrections && !e.provider.capabilities().notices
        });
        registry
            .into_iter()
            .chain(lists.map(|e| e.provider.id()))
            .collect()
    }

    /// Merges into `record` the notices `found` (another provider's record
    /// of the work) reports, in both directions.
    fn take_notices(&self, record: &mut SourceRecord, found: SourceRecord) {
        let work = &mut record.work;
        resolve::merge_notices(&mut work.notices, &found.work.notices);
        for target in found.work.notice_for {
            if !work.notice_for.contains(&target) {
                work.notice_for.push(target);
            }
        }
        work.type_as_notice();
        // OpenAlex flags a retraction or withdrawal notice itself as
        // retracted, without details: name the record as its own notice,
        // so every row about the one event shares `notice`.
        let own_doi = record.ids.iter().find(|id| id.kind() == IdKind::Doi);
        if work.notice_for.iter().any(|t| t.kind.is_retraction())
            && let Some(own) = own_doi
        {
            let bare = |u: &&mut Notice| u.kind.is_retraction() && u.notice.is_none();
            for update in work.notices.iter_mut().filter(bare) {
                update.notice = Some(own.clone());
            }
        }
        // A notice by what its notice links say it corrects: no abstract
        // read off a page.
        self.drop_notice_abstracts([record]);
    }

    /// Fills in where works can be read free, for records whose provider
    /// didn't say, from the first provider (by priority) that does; not,
    /// for a record of the DOI's registry, from a record it overrules
    /// (another work's link, #183).
    pub async fn add_open_access(&self, report: &mut LookupReport) {
        for entry in &self.entries {
            if !entry
                .provider
                .capabilities()
                .fields
                .contains(Field::OpenAccess)
            {
                continue;
            }
            let works = found_records(&report.results, |r| r.work.open_access.is_none());
            let asked = self.ask_about(entry, works, &mut report.usage).await;
            asked.note_on(&mut report.results);
            for (i, found) in asked.found {
                let Some(record) = report.results[i].record.as_mut() else {
                    continue;
                };
                if self.overruled(&found, record) {
                    continue;
                }
                if let Some(oa) = found.work.open_access {
                    record.work.open_access = Some(oa);
                }
            }
        }
    }

    /// Whether `record` is the DOI registry's and it [overrules] `other`:
    /// what `other` says is then of another work.
    ///
    /// [overrules]: crate::registry::overrules
    pub(crate) fn overruled(&self, other: &SourceRecord, record: &SourceRecord) -> bool {
        self.registry()
            .is_some_and(|r| r.provider.id() == record.source)
            && crate::registry::overrules(record, other)
    }

    /// One provider's records of works it didn't supply itself, each asked
    /// for by an identifier it accepts: `(work index, record)` per work it
    /// knows, and the asks that failed.
    pub(crate) async fn ask_about<'a>(
        &self,
        entry: &Entry,
        works: impl IntoIterator<Item = (usize, &'a SourceRecord)>,
        usage: &mut Vec<(ProviderId, Usage)>,
    ) -> Asked {
        let provider = entry.provider.id();
        let kinds = &entry.provider.capabilities().lookup_kinds;
        let wanted: Vec<(usize, WorkId)> = works
            .into_iter()
            .filter(|(_, r)| r.source != provider)
            .filter_map(|(i, r)| {
                let id = r.ids.iter().find(|id| kinds.contains(&id.kind()))?;
                Some((i, id.clone()))
            })
            .collect();
        let mut asked = Asked::default();
        if wanted.is_empty() {
            return asked;
        }
        let ids: Vec<WorkId> = wanted.iter().map(|(_, id)| id.clone()).collect();
        let answers = self.answers_at(entry, &ids, FieldSet::ALL, usage).await;
        for ((i, _), answer) in wanted.into_iter().zip(answers) {
            if let Some(error) = self.unrenewed(&answer) {
                asked.unrenewed.push((i, provider.clone(), error));
            }
            match answer.record {
                Some(record) => asked.found.push((i, record)),
                None => asked.failed.push((i, answer.attempt)),
            }
        }
        asked
    }
}

/// What one provider said of works asked about ([`Engine::ask_about`]).
#[derive(Default)]
pub(crate) struct Asked {
    /// `(work index, record)` per work it knows.
    pub found: Vec<(usize, SourceRecord)>,
    /// `(work index, attempt)` per work it didn't, failed or not.
    pub failed: Vec<(usize, Attempt)>,
    /// Per work whose answer is an old one, asked past the cache: the
    /// provider, and why it gave no new one.
    pub unrenewed: Vec<(usize, ProviderId, Error)>,
}

impl Asked {
    /// Notes the failed asks on the results asked about, those an old
    /// answer stands in for among them.
    pub(crate) fn note_on(&self, results: &mut [LookupResult]) {
        for (i, attempt) in &self.failed {
            if let Some(result) = results.get_mut(*i) {
                result.note_failed(attempt);
            }
        }
        for (i, provider, error) in &self.unrenewed {
            if let Some(result) = results.get_mut(*i) {
                result.note(provider, error);
            }
        }
    }
}

/// `record` given the authors `found`, another provider's record of the
/// work asked for while filling it in, names where it names none
/// ([`lends_authors`]): a group author only Europe PMC lists.
///
/// [`lends_authors`]: crate::registry::lends_authors
fn take_authors(record: &mut SourceRecord, found: &SourceRecord) {
    if crate::registry::lends_authors(record, found) {
        record.work.authors.clone_from(&found.work.authors);
    }
}

/// The records found among `results`, by index, that `keep` selects.
pub(crate) fn found_records(
    results: &[LookupResult],
    keep: impl Fn(&SourceRecord) -> bool,
) -> impl Iterator<Item = (usize, &SourceRecord)> {
    results
        .iter()
        .enumerate()
        .filter_map(move |(i, r)| Some((i, r.record.as_ref().filter(|r| keep(r))?)))
}
