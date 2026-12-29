//! Checking records against the registry that issued their DOI (Crossref):
//! aggregators occasionally merge two works into one record, so another
//! provider's answer can carry one work's DOI with another's date and page.
//! Where the aggregator's record contradicts the registry's record of a DOI
//! it carries, the registry's wins for that DOI (#183): a lookup serves it
//! instead, and the record loses that DOI ([`overrules`],
//! [`drop_foreign`]). A full lookup checks every record; a plain one only
//! those that look merged ([`looks_merged`]), so the rest cost no request.

use std::collections::BTreeSet;

use aspero_core::id::another_works_doi;
use aspero_core::matching::{normalise, same_work_id, title_similarity};
use aspero_core::publication::{first_page, same_page};
use aspero_core::{
    FieldSet, IdKind, Notice, NoticeKind, PartialDate, Person, ProviderId, SourceRecord, Work,
    WorkId,
};

use crate::enrich::timed_out;
use crate::limit::Limit;
use crate::{Attempt, Engine, Entry, LookupReport, LookupResult};

/// Whether `record`, found by `asked`, looks like two works an aggregator
/// merged into one: OpenAlex's record naming two works' PMIDs or DOIs in
/// its locations, or found by a DOI not its own
/// ([`aspero_openalex::looks_merged`]).
#[cfg(feature = "openalex")]
fn looks_merged(record: &SourceRecord, asked: &WorkId) -> bool {
    aspero_openalex::looks_merged(record, asked)
}

#[cfg(not(feature = "openalex"))]
fn looks_merged(_: &SourceRecord, _: &WorkId) -> bool {
    false
}

/// Whether `record` looks like two works merged into one by its record
/// alone ([`aspero_openalex::merges_works`]).
#[cfg(feature = "openalex")]
fn merges_works(record: &SourceRecord) -> bool {
    aspero_openalex::merges_works(record)
}

#[cfg(not(feature = "openalex"))]
fn merges_works(_: &SourceRecord) -> bool {
    false
}

/// One field on which a record and the registry's record of the same DOI
/// disagree.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Disagreement {
    /// `issued`, `volume`, `page` or `title`.
    pub field: &'static str,
    /// The record's value.
    pub value: String,
    /// The registry's value.
    pub registry_value: String,
    pub registry: ProviderId,
}

/// Below this title similarity, two records are of different works.
const SAME_TITLE: f64 = 0.5;

/// Where `record` contradicts `registry`'s record of the same DOI. Dates
/// compare by year, any of either record's years counting (online-first
/// and print years differ legitimately); pages by first page, one that is
/// only the DOI's own ending saying nothing.
pub fn disagreements(record: &SourceRecord, registry: &SourceRecord) -> Vec<Disagreement> {
    let (w, r) = (&record.work, &registry.work);
    let mut out = Vec::new();
    let mut differ = |field, value: String, registry_value: String| {
        out.push(Disagreement {
            field,
            value,
            registry_value,
            registry: registry.source.clone(),
        });
    };
    if let (Some(a), Some(b)) = (w.issued, r.issued)
        && !share_a_year(w, r)
    {
        differ("issued", a.to_string(), b.to_string());
    }
    if let (Some(a), Some(b)) = (&w.volume, &r.volume)
        && !a.trim().eq_ignore_ascii_case(b.trim())
    {
        differ("volume", a.clone(), b.clone());
    }
    if let (Some(a), Some(b)) = (&w.page, &r.page)
        && !same_page(first_page(a), first_page(b))
        && !names_the_doi(a, record)
        && !names_the_doi(b, registry)
    {
        differ("page", a.clone(), b.clone());
    }
    if let (Some(a), Some(b)) = (&w.title, &r.title)
        && title_similarity(a, b) < SAME_TITLE
    {
        differ("title", a.clone(), b.clone());
    }
    out
}

/// Whether `page` is the ending of the record's own DOI, not a page: PubMed
/// gives an author manuscript's so (`journal-2024-000001`, #340), the issue's
/// pages known or not.
fn names_the_doi(page: &str, record: &SourceRecord) -> bool {
    let page = page.trim();
    page.contains(|c: char| c.is_alphabetic())
        && record.ids.iter().any(|id| match id {
            WorkId::Doi(doi) => doi.suffix().eq_ignore_ascii_case(page),
            _ => false,
        })
}

/// Whether two works' dates share a year, any of either's years counting
/// (online-first and print years differ legitimately). True when either
/// has no date.
fn share_a_year(a: &Work, b: &Work) -> bool {
    let (Some(x), Some(y)) = (a.issued, b.issued) else {
        return true;
    };
    let years = |d: PartialDate, others: &[i16]| {
        std::iter::once(d.year())
            .chain(others.iter().copied())
            .collect::<Vec<_>>()
    };
    let ours = years(x, &a.other_years);
    years(y, &b.other_years).iter().any(|y| ours.contains(y))
}

/// Whether `record`'s date may be another work's than `own`'s, the DOI
/// registry's record of one of the same works (sharing a DOI or PMID),
/// one version's alone: `record` is the aggregator's, looks like two works
/// merged into one ([`merges_works`]), and shares no year with `own`. OpenAlex's record of a Cochrane review's `.pub5` (2023),
/// merged with its earlier versions, has the 2011 version's date; of a
/// book's 2020 reissue, the first edition's. Of the 9,835 DOIs the
/// red-team tape has from both OpenAlex and Crossref (2026-11-27), 140
/// records show the signs and 22 of those share no year with Crossref's:
/// in 21 OpenAlex's is another version's or work's (Cochrane versions,
/// reissued books, updated guidelines and statistics, F1000 versions), in
/// one the article's online-first date where Crossref gives only print.
/// Where OpenAlex's record shows no such sign, its earlier year is mostly
/// the online-first date (Crossref's `created`), which stands: a merge of
/// records keeps the earliest.
pub(crate) fn dates_another_work(record: &SourceRecord, own: &SourceRecord) -> bool {
    record.source.as_str() == AGGREGATOR
        && own.source.as_str() == DATED_BY
        && own.work.issued.is_some()
        && !share_a_year(&record.work, &own.work)
        && merges_works(record)
}

/// The registry whose dates win over the aggregator's merged records
/// ([`dates_another_work`]): Crossref, the one measured. DataCite's
/// record of a dataset's DOI may have its latest version's year (MIMIC-III,
/// 2023 for v1.4 of 2016), and Europe PMC's, PubMed's, the print date
/// beside OpenAlex's online-first one.
const DATED_BY: &str = "crossref";

/// `record` dated as `own` is ([`dates_another_work`]): its year is kept
/// among its other years, where a citation's year still finds it.
pub(crate) fn date_as(record: &mut SourceRecord, own: &SourceRecord) {
    let w = &mut record.work;
    if let Some(year) = w.issued.map(|d| d.year())
        && !w.other_years.contains(&year)
    {
        w.other_years.push(year);
        w.other_years.sort_unstable();
    }
    w.issued = own.work.issued;
    w.other_years
        .retain(|&y| Some(y) != w.issued.map(|d| d.year()));
}

/// Whether `record`, an aggregator's record whose date is another work's
/// than `own`'s ([`dates_another_work`]), also names other authors: it is
/// then another version's record under the DOI, and `own`'s, the DOI's
/// own, wins for who wrote it and what it's called ([`authored_as`],
/// [`yield_to`]). OpenAlex's record of a Cochrane review's `.pub5` (2023,
/// Aregbesola et al.), merged with its earlier versions, has `.pub4`'s
/// authors (2018, Gates et al.). Of the 22 records on the red-team tape
/// that `dates_another_work` (2026-11-28), 4 name other authors than
/// Crossref's ([`others_wrote`]), each another version's: two Cochrane reviews' earlier
/// versions, a 2026 guideline's 2012 one, a 2026 policy statement's 2025
/// one. A record that shares a year with Crossref's isn't counted: there
/// the authors differ by a misspelling (Stiell, Crossref's "Shell").
pub(crate) fn authored_by_another(record: &SourceRecord, own: &SourceRecord) -> bool {
    dates_another_work(record, own) && others_wrote(&record.work, &own.work)
}

/// Whether `a` and `b` each name authors, and each names one the other
/// doesn't: by family name, normalised, in any order. A list that holds
/// the other is the same team, one source listing fewer (Crossref's record
/// of a 59-author survey's book edition names its two lead authors).
fn others_wrote(a: &Work, b: &Work) -> bool {
    let families = |w: &Work| -> BTreeSet<String> {
        w.authors
            .iter()
            .filter_map(Person::parts)
            .map(|(family, _)| normalise(&family))
            .filter(|f| !f.is_empty())
            .collect()
    };
    let (a, b) = (families(a), families(b));
    !a.is_empty() && !b.is_empty() && !a.is_subset(&b) && !b.is_subset(&a)
}

/// `record` written as `own` says it was ([`authored_by_another`]): its
/// authors, and its title where it has one. In verify's merge, where the
/// records' dates and other values are reconciled field by field.
pub(crate) fn authored_as(record: &mut SourceRecord, own: &SourceRecord) {
    record.work.authors.clone_from(&own.work.authors);
    if own.work.title.is_some() {
        record.work.title.clone_from(&own.work.title);
    }
}

/// Whether `found`, another provider's record of the work `record` is,
/// asked for by an identifier `record` carries, may give it the authors it
/// lacks: `record` names none, `found` does, and the two aren't two
/// works': titles alike where both have one ([`SAME_TITLE`]), and no
/// contradiction on date, volume and page ([`contradicts`]), as where an
/// aggregator's PMID is another work's. OpenAlex's and Crossref's records
/// of the TREC Collaborative Group's trial (BMJ 2003, PMID 14512476) name
/// no authors; Europe PMC's names the group. Of the 1,764 records on the
/// red-team tape (2026-11-29) in which OpenAlex names no authors, 10 have
/// another source's record of the same DOI or PMID that names some: 9 a
/// group (NICE's National Guideline Centre, a society, a collaboration),
/// one three people. Five more name only Crossref's "&NA;", no author
/// ([`Person::is_named`]).
///
/// [`Person::is_named`]: aspero_core::Person::is_named
pub(crate) fn lends_authors(record: &SourceRecord, found: &SourceRecord) -> bool {
    let titled_alike = match (&record.work.title, &found.work.title) {
        (Some(a), Some(b)) => title_similarity(a, b) >= SAME_TITLE,
        _ => true,
    };
    record.work.authors.is_empty()
        && !found.work.authors.is_empty()
        && titled_alike
        && !contradicts(record, found)
}

/// The record a lookup serves for `record`, found by `asked`, where it
/// [`authored_by_another`] than `own`, or is another work's
/// ([`another_works`]): `own`, the DOI's own record, as where it
/// [`overrules`] `record`, keeping only what holds for the work whichever
/// version it's of: `record`'s aggregator id, its cited-by count, and its
/// open access where `own` has none (a version's other copies are dropped
/// as it's read, #236).
pub(crate) fn yield_to(record: &SourceRecord, own: SourceRecord, asked: &WorkId) -> SourceRecord {
    let mut theirs = own;
    let kept = record
        .ids
        .iter()
        .filter(|id| id.kind() == IdKind::OpenAlex)
        .chain(std::iter::once(asked));
    for id in kept {
        if !theirs.ids.iter().any(|r| same_work_id(r, id)) {
            theirs.ids.push(id.clone());
        }
    }
    let w = &mut theirs.work;
    w.cited_by_count = record.work.cited_by_count.or(w.cited_by_count);
    if w.open_access.is_none() {
        w.open_access.clone_from(&record.work.open_access);
    }
    theirs
}

/// Whether `record` contradicts `registry`'s record of a DOI it carries on
/// at least two of date, volume and page ([`disagreements`]): it is then,
/// at least in part, another work's record (two corrections one aggregator
/// merged into one work, #183). One alone differs routinely between
/// records of one work (an online-first year beside the print year, an
/// article number for a page, "Volume 15", a Cochrane issue as volume);
/// two works differ in where they appeared, and when. A title differing
/// isn't counted: translations and subtitles do.
fn contradicts(record: &SourceRecord, registry: &SourceRecord) -> bool {
    let differ = disagreements(record, registry)
        .iter()
        .filter(|d| d.field != "title")
        .count();
    differ >= CONTRADICTION
}

/// How many of date, volume and page must differ for a contradiction.
const CONTRADICTION: usize = 2;

/// Whether `record`, the aggregator's, found by `asked`, is another work's
/// than `asked`'s: it carries `other`, a DOI of another work's
/// ([`another_works_doi`]), and the registry's records of the two
/// (`registered`, of `other`; `own`, of `asked`) are two works' by where
/// and when they appeared ([`contradicts`]), and `record` differs from
/// `own` ([`disagreements`]): it is then, in part, the other work's. The
/// registry's record of `asked` wins ([`yield_to`]): it's what was asked
/// for. A record that agrees with `own` stands, without `other` and the
/// PMIDs the registry doesn't confirm where `registered` overrules it
/// (#183's two corrections). OpenAlex's
/// record W2120737609, found by the 2005 Lancet CRASH trial's DOI, is a
/// CRC Press chapter's of 2026 reprinting it (`10.1201/9781003416197-38`,
/// pages 201-204), with the Lancet's volume: one contradiction with the
/// Lancet's record, too few for [`overrules`], and a chapter's type. Of
/// the 456 lookups the red-team tape has OpenAlex answer with another
/// DOI's record (2026-11-29), 41 are by another work's DOI; 9 have
/// Crossref's records of both DOIs on the tape, 8 of them one article's
/// two registrations (JSTOR's beside the publisher's: no contradiction)
/// and one a reprint (Molecular Psychiatry 2023, reprinted in Focus 2026:
/// date, volume and page differ).
pub(crate) fn another_works(
    record: &SourceRecord,
    asked: &WorkId,
    other: &WorkId,
    registered: &SourceRecord,
    own: &SourceRecord,
) -> bool {
    let (WorkId::Doi(asked), WorkId::Doi(other)) = (asked, other) else {
        return false;
    };
    record.source.as_str() == AGGREGATOR
        && another_works_doi(asked, other)
        && contradicts(registered, own)
        && !disagreements(record, own).is_empty()
}

/// The aggregator whose records the registry's overrule: it builds its
/// works from many sources, and occasionally merges two into one (#183).
/// Other providers' records are each a source's own (Europe PMC's are
/// PubMed's, one per article), and where one contradicts the registry
/// either may be wrong: a reprint's metadata deposited under the
/// original's DOI (wild-4 #131), an advance-access deposit with no volume
/// and an article number for a page (wild-3 #291). Those merge as before.
const AGGREGATOR: &str = "openalex";

/// Whether the registry's record (`registry`) wins over `record` for its
/// DOI: `record` is the aggregator's and [`contradicts`] it, or names
/// another year in its title ([`another_years_title`]).
pub(crate) fn overrules(registry: &SourceRecord, record: &SourceRecord) -> bool {
    record.source.as_str() == AGGREGATOR
        && (contradicts(record, registry) || another_years_title(record, registry))
}

/// Whether `record`'s title and `registry`'s each name a year, not the
/// same ones, beside dates that share no year ([`share_a_year`]): the
/// record is then of another year's work, a title similarity notwithstanding.
/// OpenAlex's record of the corrigendum to the 2025 ESC/EACTS valvular
/// guideline (`10.1093/ejcts/ezag193`, 2026) is the 2021 guideline's
/// corrigendum (2022), and of GLOBOCAN 2024 (`10.3322/caac.70090`, 2026)
/// GLOBOCAN 2020 (2021). Of the 9,829 DOIs the red-team tape has from both
/// OpenAlex and Crossref (2026-11-27), 5 have titles naming different
/// years: GLOBOCAN's, and four book reviews whose Crossref titles add the
/// book's year, each sharing its year with OpenAlex's record.
fn another_years_title(record: &SourceRecord, registry: &SourceRecord) -> bool {
    let (w, r) = (&record.work, &registry.work);
    let (Some(a), Some(b)) = (&w.title, &r.title) else {
        return false;
    };
    let (a, b) = (title_years(a), title_years(b));
    w.issued.is_some()
        && r.issued.is_some()
        && !share_a_year(w, r)
        && !a.is_empty()
        && !b.is_empty()
        && a != b
}

/// The years a title names: runs of four digits from 1800 to 2099, not
/// part of a longer number.
fn title_years(title: &str) -> Vec<u16> {
    let mut years: Vec<u16> = title
        .split(|c: char| !c.is_ascii_digit())
        .filter(|run| run.len() == 4)
        .filter_map(|run| run.parse().ok())
        .filter(|y| (1800..2100).contains(y))
        .collect();
    years.sort_unstable();
    years.dedup();
    years
}

/// Whether `ids` carry a DOI of `registry`'s record.
pub(crate) fn carries_doi(ids: &[WorkId], registry: &SourceRecord) -> bool {
    registry
        .ids
        .iter()
        .filter(|r| r.kind() == IdKind::Doi)
        .any(|r| ids.iter().any(|id| same_work_id(id, r)))
}

/// The identifiers of a record that `registry`'s [`overrules`], as far as
/// they may be its own: not the registry record's DOI, whose work it isn't,
/// nor the PMIDs and PMCIDs the registry's record doesn't confirm, which
/// may be either merged work's.
pub(crate) fn drop_foreign(ids: &mut Vec<WorkId>, registry: &SourceRecord) {
    let confirmed = |id: &WorkId| registry.ids.iter().any(|r| same_work_id(r, id));
    ids.retain(|id| match id.kind() {
        IdKind::Doi => !confirmed(id),
        IdKind::Pmid | IdKind::Pmcid => confirmed(id),
        _ => true,
    });
}

impl Engine {
    /// The provider that issues DOIs' metadata and notices (Crossref).
    pub(crate) fn registry(&self) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.provider.capabilities().notices)
    }

    /// For each result, where its record contradicts the registry's record
    /// of the same DOI (as asked for, else the record's); empty when they
    /// agree, or there's nothing to compare (no DOI, or the registry
    /// answered itself). Cached, like lookups.
    ///
    /// The registry's record wins for its DOI (#183): the aggregator's
    /// record, where it `contradicts` the registry's on two of date,
    /// volume and page (`overrules`), is replaced by it, with none of the
    /// record's other identifiers or links; and where it carries another
    /// DOI whose registry record it contradicts, it loses that DOI and the
    /// PMIDs and PMCIDs that record doesn't confirm (`drop_foreign`).
    pub async fn cross_check(&self, report: &mut LookupReport) -> Vec<Vec<Disagreement>> {
        self.cross_check_where(report, |_| true).await
    }

    /// [`Self::cross_check`] for the results whose record looks like two
    /// works an aggregator merged into one ([`looks_merged`]), and only
    /// those: a plain lookup's check, which spends a request on the
    /// registry only where its record shows the signs (#183).
    pub(crate) async fn cross_check_merged(
        &self,
        report: &mut LookupReport,
    ) -> Vec<Vec<Disagreement>> {
        self.cross_check_where(report, |r| {
            r.record
                .as_ref()
                .is_some_and(|rec| looks_merged(rec, &r.id))
        })
        .await
    }

    /// [`Self::cross_check`] for the results `check` picks.
    async fn cross_check_where(
        &self,
        report: &mut LookupReport,
        check: impl Fn(&LookupResult) -> bool,
    ) -> Vec<Vec<Disagreement>> {
        let mut found = vec![Vec::new(); report.results.len()];
        let Some(registry) = self.registry() else {
            return found;
        };
        let provider = registry.provider.id();
        let kinds = &registry.provider.capabilities().lookup_kinds;
        // Per result, its own DOI (the one asked for, if a DOI) first, then
        // the record's other DOIs.
        let mut wanted: Vec<(usize, WorkId)> = Vec::new();
        for (i, result) in report.results.iter().enumerate().filter(|(_, r)| check(r)) {
            let Some(record) = result.record.as_ref().filter(|r| r.source != provider) else {
                continue;
            };
            let asked = Some(&result.id).filter(|id| id.kind() == IdKind::Doi);
            let Some(own) =
                asked.or_else(|| record.ids.iter().find(|id| kinds.contains(&id.kind())))
            else {
                continue;
            };
            wanted.push((i, own.clone()));
            for other in &record.ids {
                if other.kind() == IdKind::Doi && !same_work_id(other, own) {
                    wanted.push((i, other.clone()));
                }
            }
        }
        if wanted.is_empty() {
            return found;
        }
        let ids: Vec<WorkId> = wanted.iter().map(|(_, id)| id.clone()).collect();
        let answers = self
            .lookup_at(registry, &ids, FieldSet::ALL, &mut report.usage)
            .await;
        let mut own_seen = vec![false; report.results.len()];
        // Per result, the registry's record of its own DOI.
        let mut owns: Vec<Option<SourceRecord>> = vec![None; report.results.len()];
        for ((i, other), (attempt, theirs)) in wanted.into_iter().zip(answers) {
            let own = !std::mem::replace(&mut own_seen[i], true);
            let result = &mut report.results[i];
            result.note_failed(&attempt);
            let (Some(theirs), Some(ours)) = (theirs, result.record.as_mut()) else {
                continue;
            };
            if own {
                found[i] = disagreements(ours, &theirs);
                owns[i] = Some(theirs.clone());
            } else if let Some(registered) = &owns[i]
                && another_works(ours, &result.id, &other, &theirs, registered)
            {
                // Another work's record: the DOI's own record wins.
                *ours = yield_to(ours, registered.clone(), &result.id);
                continue;
            }
            // Once replaced, the record is the registry's own.
            if !overrules(&theirs, ours) {
                // Its authors another version's: the DOI's own record wins.
                if own && authored_by_another(ours, &theirs) {
                    *ours = yield_to(ours, theirs, &result.id);
                // Its date another work's: the DOI's own date stands.
                } else if own && dates_another_work(ours, &theirs) {
                    date_as(ours, &theirs);
                }
                continue;
            }
            if own {
                let mut record = theirs;
                if !record.ids.iter().any(|id| same_work_id(id, &result.id)) {
                    record.ids.push(result.id.clone());
                }
                *ours = record;
            } else {
                drop_foreign(&mut ours.ids, &theirs);
            }
        }
        found
    }

    /// Dates each notice by when it appeared: the earliest of the date the
    /// source gives (often the issue's) and the notice's own publication
    /// dates, from the registry and from the first provider to answer when
    /// that agrees with the registry. The source's date is kept as
    /// `deposited` when earlier dates win.
    ///
    /// An index's link to a notice the registry says updates another work
    /// (PubMed links SNAP's trial to an erratum for a 2016 comment) is
    /// dropped: not the work itself, nor one it updates in turn (a revised
    /// statement and its correction both name the original).
    ///
    /// Not answered by the `limit`, a source has timed out: the notices
    /// keep the dates they came with.
    pub(crate) async fn date_notices(&self, report: &mut LookupReport, limit: &Limit) {
        let Some(registry) = self.registry() else {
            return;
        };
        let mut notices: Vec<WorkId> = Vec::new();
        for result in &report.results {
            let Some(record) = &result.record else {
                continue;
            };
            for u in &record.work.notices {
                if let Some(n) = &u.notice
                    && u.kind != NoticeKind::NewVersion
                    && n.kind() == IdKind::Doi
                    && !own_notice(result, n)
                    && !notices.contains(n)
                {
                    notices.push(n.clone());
                }
            }
        }
        if notices.is_empty() {
            return;
        }
        let registered = limit
            .within(self.lookup_at(registry, &notices, FieldSet::ALL, &mut report.usage))
            .await
            .unwrap_or_else(|| {
                let late = timed_out(&registry.provider.id());
                vec![(late, None); notices.len()]
            });
        // What each notice's record says it updates.
        let updates: Vec<Vec<WorkId>> = registered
            .iter()
            .map(|(_, r)| {
                r.iter()
                    .flat_map(|r| &r.work.notice_for)
                    .map(|t| t.work.clone())
                    .collect()
            })
            .collect();
        // Not begun, it's out nowhere.
        let begun = !limit.is_over();
        let first = limit
            .within(self.lookup(&notices, FieldSet::DEFAULT))
            .await
            .unwrap_or_else(|| self.first_timed_out(&notices, begun));
        for (p, u) in first.usage {
            crate::add_usage(&mut report.usage, &p, u);
        }
        // Per notice, every attempt at it: the failed ones are noted on
        // each work it's about.
        let asked: Vec<Vec<Attempt>> = registered
            .iter()
            .zip(&first.results)
            .map(|((a, _), r)| [a].into_iter().chain(&r.attempts).cloned().collect())
            .collect();
        for result in &mut report.results {
            let failed: Vec<Attempt> = result
                .record
                .iter()
                .flat_map(|r| &r.work.notices)
                .filter_map(|u| u.notice.as_ref().filter(|n| !own_notice(result, n)))
                .filter_map(|n| notices.iter().position(|x| x == n))
                .flat_map(|at| asked[at].iter().cloned())
                .collect();
            for attempt in &failed {
                result.note_failed(attempt);
            }
        }
        let appeared: Vec<Option<PartialDate>> = registered
            .into_iter()
            .zip(first.results)
            .map(|((_, theirs), ours)| {
                let consistent = ours.record.filter(|r| {
                    theirs
                        .as_ref()
                        .is_none_or(|t| disagreements(r, t).is_empty())
                });
                [theirs, consistent]
                    .into_iter()
                    .flatten()
                    .filter_map(|r| r.work.issued)
                    .min_by_key(|d| starts(*d))
            })
            .collect();
        let indexes: Vec<String> = self
            .entries
            .iter()
            .filter(|e| e.provider.capabilities().corrections)
            .map(|e| e.provider.id().to_string())
            .collect();
        for result in &mut report.results {
            let Some(record) = result.record.as_mut() else {
                continue;
            };
            let own: Vec<&WorkId> = record.ids.iter().chain([&result.id]).collect();
            let revised: Vec<&WorkId> = record.work.notice_for.iter().map(|t| &t.work).collect();
            // A work retracted in place is its own notice: its own dates
            // are the work's, not the notice's.
            let at = |u: &Notice| {
                u.notice
                    .as_ref()
                    .filter(|n| !own.iter().any(|x| same_work_id(x, n)))
                    .and_then(|n| notices.iter().position(|x| x == n))
            };
            record.work.notices.retain(|u| {
                let Some(at) = at(u) else { return true };
                let theirs = |t: &WorkId| own.iter().chain(&revised).any(|x| same_work_id(x, t));
                let indexed = u.source.as_ref().is_some_and(|s| indexes.contains(s));
                !indexed || updates[at].is_empty() || updates[at].iter().any(theirs)
            });
            for u in &mut record.work.notices {
                let Some(at) = at(u) else { continue };
                if let Some(first) = appeared[at].filter(|a| earlier(*a, u.date)) {
                    u.deposited = u.date;
                    u.date = Some(first);
                }
            }
        }
    }
}

impl Engine {
    /// A lookup of `ids` that a limit cut off: once `begun`, at the first
    /// provider, which is asked, and waited for, before any other.
    fn first_timed_out(&self, ids: &[WorkId], begun: bool) -> LookupReport {
        let attempts: Vec<Attempt> = (self.entries.first())
            .filter(|_| begun)
            .map(|e| timed_out(&e.provider.id()))
            .into_iter()
            .collect();
        let late = |id: &WorkId| LookupResult {
            id: id.clone(),
            record: None,
            attempts: attempts.clone(),
            errors: Vec::new(),
        };
        LookupReport {
            results: ids.iter().map(late).collect(),
            usage: Vec::new(),
        }
    }
}

/// Whether `notice` is `result`'s own work: retracted in place, it's
/// named as its own notice.
fn own_notice(result: &LookupResult, notice: &WorkId) -> bool {
    same_work_id(&result.id, notice)
        || result
            .record
            .iter()
            .flat_map(|r| &r.ids)
            .any(|id| same_work_id(id, notice))
}

/// When a date's period starts: 2026-12 is no earlier than 2026-12-01.
fn starts(d: PartialDate) -> (i16, u8, u8) {
    (d.year(), d.month().unwrap_or(1), d.day().unwrap_or(1))
}

/// Whether `a` is an earlier date for a notice than `than`, if known: it
/// starts earlier and isn't `than`'s month or year, less precisely (the
/// Lancet's 1995-07 for its issue of 1995-07-22).
pub(crate) fn earlier(a: PartialDate, than: Option<PartialDate>) -> bool {
    than.is_none_or(|d| {
        let covers = a.year() == d.year()
            && (a.month().is_none() || (a.month() == d.month() && a.day().is_none()));
        starts(a) < starts(d) && !covers
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by(names: &[&str]) -> Work {
        let mut w = Work::default();
        w.authors = names.iter().map(|n| Person::literal(*n)).collect();
        w
    }

    #[test]
    fn other_authors_are_others_by_family_name() {
        let pub4 = by(&["Allison Gates", "Michelle Gates", "Terry P Klassen"]);
        let pub5 = by(&["Alex Aregbesola", "Terry P Klassen"]);
        assert!(others_wrote(&pub4, &pub5));
        // One author each the other lacks is another team.
        assert!(others_wrote(
            &by(&["Tina Lavender", "Anna Hart"]),
            &by(&["Tina Lavender", "Linda Cuthbert"])
        ));
        // A list cut short isn't.
        assert!(!others_wrote(
            &by(&["Peter Kairouz", "H. Brendan McMahan", "Brendan Avent"]),
            &by(&["Peter Kairouz", "H. Brendan McMahan"])
        ));
        // The same people, however written or ordered.
        assert!(!others_wrote(
            &by(&["Terry P Klassen", "Allison Gates"]),
            &by(&["GATES, A.", "Klassen, Terry P.", "Allison Gates"]),
        ));
        assert!(!others_wrote(&by(&["José Müller"]), &by(&["Jose Muller"])));
        // A record naming no one says nothing of who wrote it.
        assert!(!others_wrote(&pub4, &by(&[])));
        assert!(!others_wrote(&by(&[]), &pub5));
    }

    #[test]
    fn a_page_that_is_the_dois_ending_disagrees_with_none() {
        let at = |page: &str| {
            let mut w = Work::default();
            w.page = Some(page.into());
            let ids = vec!["10.1136/example-2024-000001".parse().unwrap()];
            let raw = aspero_core::Raw {
                media_type: String::new(),
                body: String::new(),
            };
            let source = ProviderId::from_static("europepmc");
            let at = jiff::Timestamp::UNIX_EPOCH;
            SourceRecord::new(source, ids, w, aspero_core::FieldSet::ALL, raw, at)
        };
        let printed = at("286-291");
        assert!(disagreements(&printed, &at("Example-2024-000001")).is_empty());
        assert!(disagreements(&at("example-2024-000001"), &printed).is_empty());
        assert_eq!(disagreements(&printed, &at("e1024")).len(), 1);
    }

    #[test]
    fn a_notice_is_dated_earlier_only_by_an_earlier_period() {
        let d = |s: &str| s.parse::<PartialDate>().unwrap();
        assert!(earlier(d("2012-02-14"), Some(d("2012-05"))));
        assert!(earlier(d("2011"), Some(d("2012-05"))));
        assert!(earlier(d("2012-02"), None));
        // A month or year covering the date known says less, not earlier.
        assert!(!earlier(d("1995-07"), Some(d("1995-07-22"))));
        assert!(!earlier(d("1995"), Some(d("1995-07-22"))));
        assert!(!earlier(d("2012-05-01"), Some(d("2012-05"))));
        assert!(!earlier(d("2012-06"), Some(d("2012-05-22"))));
    }
}
