//! Where works can be read free, across providers.
//!
//! Crossref and `DataCite` say nothing of open access, OpenAlex and Europe
//! PMC do, and either may be unreachable or out of budget, or not have the
//! work. So a work whose own record doesn't say is looked up at each that
//! does, at once, and what they say is joined: the best free copy, every
//! other beside it. Their records also give the PMID and PMCID a registry's
//! lacks, and PMC's open data is asked by PMCID
//! ([`Engine::free_copy`]).

use std::collections::BTreeMap;

use aspero_core::matching::same_work_id;
use aspero_core::{
    Field, FreeCopyKind, IdKind, OpenAccess, ProviderId, SourceRecord, Usage, WorkId,
};

use crate::enrich::{Asked, found_records};
use crate::{Engine, EngineError, LookupReport, Outcome, add_usage, push_new, registry};

/// The identifiers taken from another provider's record of a work.
const LENT: [IdKind; 2] = [IdKind::Pmid, IdKind::Pmcid];

/// What is known of one work's open access ([`Engine::open_access`]).
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct WorkOpenAccess {
    /// The best known, its own record's among them, with every free copy
    /// known in `copies`; `None` when nobody who answered says.
    pub open_access: Option<OpenAccess>,
    /// The PMID and PMCID the record lacks and another's has.
    pub gained_ids: Vec<WorkId>,
    /// The providers asked about it, whatever they answered, in priority
    /// order: those that report open access and take one of its
    /// identifiers, but its record's own, which has said. None for a work
    /// with a PDF a program can fetch.
    pub asked: Vec<ProviderId>,
    /// The providers that failed when asked: one may know of a copy, so
    /// it's worth asking again. With no free copy and none of these, nobody
    /// knows of one. Of a call past the cache, also those whose old answer
    /// stood in for a new one. None once there's a PDF a program can fetch.
    pub errors: Vec<EngineError>,
}

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct OpenAccessReport {
    /// One per work, in order.
    pub works: Vec<WorkOpenAccess>,
    pub usage: Vec<(ProviderId, Usage)>,
}

impl Engine {
    /// Where each work can be read free: as its own record says when that's
    /// a PDF a program can fetch, else that joined with what every provider
    /// that reports open access says, asked at once by any identifier it
    /// accepts. Batched and cached, like lookups. Not, for a record of the
    /// DOI's registry, from a record it overrules (another work's, #183).
    pub async fn open_access(&self, works: &[&SourceRecord]) -> OpenAccessReport {
        let mut out = OpenAccessReport::default();
        let mut records: Vec<SourceRecord> = works.iter().map(|r| (*r).clone()).collect();
        let wanted: Vec<(usize, &SourceRecord)> = works
            .iter()
            .copied()
            .enumerate()
            .filter(|(_, r)| !has_pdf(r))
            .collect();
        let asked = self.ask_open_access(&wanted, &mut out.usage).await;
        let mut errors: Vec<Vec<EngineError>> = vec![Vec::new(); works.len()];
        let mut sources: Vec<Vec<ProviderId>> = vec![Vec::new(); works.len()];
        for one in &asked {
            let found = one.found.iter().map(|(i, r)| (*i, &r.source));
            let missed = one.failed.iter().map(|(i, a)| (*i, &a.provider));
            for (i, provider) in found.chain(missed) {
                sources[i].push(provider.clone());
            }
            let failed = one.failed.iter().filter_map(|(i, a)| match &a.outcome {
                Outcome::Failed(error) => Some((*i, a.provider.clone(), error.clone())),
                _ => None,
            });
            for (i, provider, error) in failed.chain(one.unrenewed.iter().cloned()) {
                push_new(&mut errors[i], EngineError::Provider { provider, error });
            }
        }
        for (i, found) in by_work(asked) {
            self.join_open_access(&mut records[i], found);
        }
        out.works = records
            .into_iter()
            .zip(works)
            .zip(sources.into_iter().zip(errors))
            .map(|((record, given), (asked, errors))| WorkOpenAccess {
                asked,
                errors: if has_pdf(&record) { Vec::new() } else { errors },
                gained_ids: record.ids[given.ids.len()..].to_vec(),
                open_access: record.work.open_access,
            })
            .collect();
        out
    }

    /// Fills in where works can be read free, for records whose provider
    /// didn't say, from every provider that does, asked at once: the best
    /// of what they say, with every copy. Not, for a record of the DOI's
    /// registry, from a record it overrules (another work's link, #183).
    pub async fn add_open_access(&self, report: &mut LookupReport) {
        let mut usage = Vec::new();
        let lacks = |r: &SourceRecord| {
            let oa = r.work.open_access.as_ref();
            oa.is_none_or(|oa| lent(oa, &r.source))
        };
        let wanted: Vec<(usize, &SourceRecord)> = found_records(&report.results, lacks).collect();
        let asked = self.ask_open_access(&wanted, &mut usage).await;
        for (provider, u) in usage {
            add_usage(&mut report.usage, &provider, u);
        }
        for one in &asked {
            one.note_on(&mut report.results);
        }
        for (i, found) in by_work(asked) {
            if let Some(record) = report.results[i].record.as_mut() {
                self.join_open_access(record, found);
            }
        }
    }

    /// Every provider that reports open access, asked at once about
    /// `works`: their answers in priority order.
    async fn ask_open_access(
        &self,
        works: &[(usize, &SourceRecord)],
        usage: &mut Vec<(ProviderId, Usage)>,
    ) -> Vec<Asked> {
        let reports = self.entries.iter().filter(|e| {
            let fields = e.provider.capabilities().fields;
            fields.contains(Field::OpenAccess)
        });
        let asks = reports.map(|entry| async move {
            let mut usage = Vec::new();
            let asked = self
                .ask_about(entry, works.iter().copied(), &mut usage)
                .await;
            (asked, usage)
        });
        let answers = futures::future::join_all(asks.collect::<Vec<_>>()).await;
        let mut out = Vec::new();
        for (asked, spent) in answers {
            for (provider, u) in spent {
                add_usage(usage, &provider, u);
            }
            out.push(asked);
        }
        out
    }

    /// Joins into `record` what the others `found` of it (in the providers'
    /// order) say: open access, the first's first, and identifiers, those
    /// of the index of PMIDs (Europe PMC) before an aggregator's.
    fn join_open_access(&self, record: &mut SourceRecord, mut found: Vec<SourceRecord>) {
        found.retain(|f| !self.overruled(f, record));
        // What another lent before is the last word, not the first.
        let given = record.work.open_access.take();
        let lent = given.as_ref().is_some_and(|oa| lent(oa, &record.source));
        let (mut open_access, before) = if lent { (None, given) } else { (given, None) };
        for f in &found {
            if !(self.indexes(&f.source) && another_work(record, f)) {
                open_access = join(open_access, f.work.open_access.clone());
            }
        }
        record.work.open_access = join(open_access, before);
        found.sort_by_key(|f| !self.indexes(&f.source));
        for f in &found {
            take_ids(record, f);
        }
    }

    /// Whether `source` is the index of PMIDs itself (Europe PMC).
    fn indexes(&self, source: &ProviderId) -> bool {
        self.entries.iter().any(|e| {
            let misses = &e.provider.capabilities().final_misses;
            e.provider.id() == *source && misses.contains(&IdKind::Pmid)
        })
    }
}

/// Takes into `record` what `found`, another provider's record of the work
/// in hand for something else, says that it lacks: its PMID and PMCID, and
/// its open access.
pub(crate) fn take_place(record: &mut SourceRecord, found: &SourceRecord) {
    if another_work(record, found) {
        return;
    }
    take_ids(record, found);
    if record.work.open_access.is_none() {
        record.work.open_access.clone_from(&found.work.open_access);
    }
}

/// Adds the PMID and PMCID `found` has and `record` doesn't, unless it's
/// another work's ([`another_work`]).
fn take_ids(record: &mut SourceRecord, found: &SourceRecord) {
    if another_work(record, found) {
        return;
    }
    for kind in LENT {
        if !record.ids.iter().any(|id| id.kind() == kind) {
            let theirs = found.ids.iter().find(|id| id.kind() == kind);
            record.ids.extend(theirs.cloned());
        }
    }
}

/// Whether `found`, asked for by one of `record`'s identifiers, is another
/// work's record: it names a different DOI, PMID or PMCID, or, with the DOI
/// alone in common, describes another work (an erratum's record in PubMed
/// may give the article's DOI).
fn another_work(record: &SourceRecord, found: &SourceRecord) -> bool {
    // Whether both have one of `kind`, and the same.
    let same = |kind| {
        let of = |r: &SourceRecord| -> Vec<WorkId> {
            let ids = r.ids.iter().filter(|id| id.kind() == kind);
            ids.cloned().collect()
        };
        let (mine, theirs) = (of(record), of(found));
        (!mine.is_empty() && !theirs.is_empty()).then(|| {
            mine.iter()
                .any(|a| theirs.iter().any(|b| same_work_id(a, b)))
        })
    };
    let [doi, pmid, pmcid] = [IdKind::Doi, IdKind::Pmid, IdKind::Pmcid].map(same);
    if [doi, pmid, pmcid].contains(&Some(false)) {
        return true;
    }
    pmid.or(pmcid).is_none() && !registry::disagreements(record, found).is_empty()
}

/// The records `asked` found, by work, in the order asked.
fn by_work(asked: Vec<Asked>) -> BTreeMap<usize, Vec<SourceRecord>> {
    let mut out: BTreeMap<usize, Vec<SourceRecord>> = BTreeMap::new();
    for (i, record) in asked.into_iter().flat_map(|a| a.found) {
        out.entry(i).or_default().push(record);
    }
    out
}

/// Whether the open access of a record from `source` is another provider's.
fn lent(oa: &OpenAccess, source: &ProviderId) -> bool {
    oa.source.as_deref().is_some_and(|s| s != source.as_str())
}

fn has_pdf(record: &SourceRecord) -> bool {
    let oa = record.work.open_access.as_ref();
    oa.is_some_and(|oa| oa.free_copy() == FreeCopyKind::Pdf)
}

/// Two providers' open access of one work: the first's, unless only the
/// second knows a free copy, or one a program can fetch; with both's
/// copies.
fn join(first: Option<OpenAccess>, second: Option<OpenAccess>) -> Option<OpenAccess> {
    let (first, second) = match (first, second) {
        (Some(a), Some(b)) => (a, b),
        (a, b) => return a.or(b),
    };
    let rank = |oa: &OpenAccess| (oa.is_oa, oa.free_copy() == FreeCopyKind::Pdf);
    let (mut best, other) = if rank(&second) > rank(&first) {
        (second, first)
    } else {
        (first, second)
    };
    if other.is_oa {
        best.add_copies(other.copies);
        if best.status.is_none() {
            best.status = other.status;
        }
    }
    Some(best)
}
