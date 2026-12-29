//! Filling in what a record's provider didn't say, from the providers
//! that know: notices (both directions), authors and the print date. Open
//! access is `open_access.rs`'s.

use aspero_core::{Error, FieldSet, IdKind, Notice, ProviderId, SourceRecord, Usage, WorkId};
use futures::stream::{self, StreamExt as _};

use crate::inflight::Answer;
use crate::limit::Limit;
use crate::open_access::take_place;
use crate::{
    Attempt, Engine, Entry, LookupReport, LookupResult, Outcome, Served, add_usage, cited,
    registry, resolve,
};

/// At most this many works are asked of the registry one by one, for
/// their notices, rather than in one list.
const SINGLY: usize = 10;

/// How many of those are asked at once: a slow one holds up no other, and
/// claims still being checked get their turn at the registry.
const AT_ONCE: usize = 3;

/// What asking cost, by provider.
type Spent = Vec<(ProviderId, Usage)>;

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
    /// PMC's. Europe PMC's PMID, PMCID and open access are taken where the
    /// record has none. Batched and cached, like lookups.
    pub async fn add_notices(&self, report: &mut LookupReport) {
        self.add_notices_besides(report, &[], &Limit::default())
            .await;
    }

    /// As [`add_notices`](Self::add_notices), not asking the registry
    /// about the results `registry_said` marks: its notices are in them
    /// already (it found the work too). At the `limit`, each work has what
    /// arrived, and names as timed out the sources still out for it (#342).
    pub(crate) async fn add_notices_besides(
        &self,
        report: &mut LookupReport,
        registry_said: &[bool],
        limit: &Limit,
    ) {
        // The registry and the index at once: neither waits for the other.
        let registry = async {
            let entry = self.registry()?;
            let works: Vec<(usize, &SourceRecord)> = found_records(&report.results, |_| true)
                .filter(|(i, _)| !registry_said.get(*i).copied().unwrap_or(false))
                .collect();
            // A few works one by one: the registry's single works are
            // quicker than a list, and don't take the searches' (Crossref).
            let size = if works.len() <= SINGLY {
                1
            } else {
                works.len()
            };
            let asks: Vec<_> = works
                .chunks(size)
                .map(|works| self.ask_within(entry, works, limit))
                .collect();
            Some(
                stream::iter(asks)
                    .buffered(AT_ONCE)
                    .collect::<Vec<_>>()
                    .await,
            )
        };
        let lists = |e: &&Entry| {
            e.provider.capabilities().corrections && !e.provider.capabilities().notices
        };
        let indexes: Vec<_> = self
            .entries
            .iter()
            .filter(lists)
            .map(|entry| self.ask_index(entry, &report.results, limit))
            .collect();
        let asks = futures::future::join(registry, futures::future::join_all(indexes));
        let (registry, indexes) = Box::pin(asks).await;

        for (asked, usage) in registry.into_iter().flatten() {
            add_all(&mut report.usage, usage);
            asked.note_on(&mut report.results);
            for (i, found) in asked.found {
                if let Some(record) = report.results[i].record.as_mut() {
                    take_authors(record, &found);
                    record.work.issued_print = resolve::print_date(record, &found);
                    self.take_notices(record, found);
                }
            }
        }
        let mut cited = Vec::new();
        for (provider, answers, usage) in indexes {
            add_all(&mut report.usage, usage);
            // Its own records name their notices already.
            for (i, record) in found_records(&report.results, |r| r.source == provider) {
                cited.extend(cited::cited_in(i, record));
            }
            for (i, asked, answer) in answers {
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
                take_place(record, &found);
                take_authors(record, &found);
                record.work.issued_print = resolve::print_date(record, &found);
                self.take_notices(record, found);
            }
        }
        self.date_notices(report, limit).await;
        self.resolve_cited(report, cited, limit).await;
    }

    /// PubMed's corrections, which the registry may lack, from an index
    /// that lists them (Europe PMC), asked by PMID, else PMCID, else DOI: a
    /// notice's own record says what it corrects, though the record found
    /// names no PMID. Per work asked about, what it was asked by and the
    /// answer.
    async fn ask_index(
        &self,
        entry: &Entry,
        results: &[LookupResult],
        limit: &Limit,
    ) -> (ProviderId, Vec<(usize, WorkId, Answer)>, Spent) {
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
        let wanted: Vec<(usize, WorkId)> = found_records(results, |r| r.source != provider)
            .filter_map(|(i, r)| Some((i, indexed(r)?)))
            .collect();
        if wanted.is_empty() {
            return (provider, Vec::new(), Vec::new());
        }
        let ids: Vec<WorkId> = wanted.iter().map(|(_, id)| id.clone()).collect();
        let mut usage = Vec::new();
        let answers = limit
            .within(self.answers_at(entry, &ids, FieldSet::ALL, &mut usage))
            .await
            .unwrap_or_else(|| {
                let late = || Answer::new(timed_out(&provider), None);
                ids.iter().map(|_| late()).collect()
            });
        let answers = wanted
            .into_iter()
            .zip(answers)
            .map(|((i, id), answer)| (i, id, answer))
            .collect();
        (provider, answers, usage)
    }

    /// [`ask_about`](Self::ask_about) `works`, all timed out at the `limit`.
    async fn ask_within(
        &self,
        entry: &Entry,
        works: &[(usize, &SourceRecord)],
        limit: &Limit,
    ) -> (Asked, Spent) {
        let mut usage = Vec::new();
        let ask = self.ask_about(entry, works.iter().copied(), &mut usage);
        let asked = limit.within(ask).await.unwrap_or_else(|| {
            let provider = entry.provider.id();
            let kinds = &entry.provider.capabilities().lookup_kinds;
            let mut late = Asked::default();
            for (i, record) in works {
                let askable = record.ids.iter().any(|id| kinds.contains(&id.kind()));
                if record.source != provider && askable {
                    late.failed.push((*i, timed_out(&provider)));
                }
            }
            late
        });
        (asked, usage)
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

/// The attempt at a work still out at a limit.
pub(crate) fn timed_out(provider: &ProviderId) -> Attempt {
    Attempt {
        provider: provider.clone(),
        outcome: Outcome::Failed(Error::Timeout),
        served: Served::Live,
    }
}

fn add_all(usage: &mut Spent, spent: Spent) {
    for (provider, u) in spent {
        add_usage(usage, &provider, u);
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
