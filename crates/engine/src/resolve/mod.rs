//! `resolve` and `verify`: from a citation claim to scored candidate works.
//!
//! Candidates are gathered in cost order, cheapest first ([`gather`]):
//!
//! 1. **Lookup** of identifiers the claim asserts (free at OpenAlex and
//!    Crossref).
//! 2. **Citation matchers** (Crossref) with the whole reference. Good at
//!    picking the title out of a messy string, even when the work they
//!    return is a lookalike.
//! 3. **Title searches** on keyword providers (OpenAlex, $0.001 each): the
//!    claim's title, or the title the reference cites as located via the
//!    matchers' hits ([`matching::shared_title`]). Bare titles rank far
//!    better there than whole references (DESIGN "Provider notes and
//!    gotchas"), and locating the title in the reference keeps derivative
//!    hits ("Faculty Opinions recommendation of …") from steering the
//!    search.
//!
//! A claim from an article page without identifiers names the page's site
//! ([`Claim::site`]): Crossref is also asked for the title among the works
//! of the site's publisher (its DOI prefixes, `filter=prefix:…`, free), and
//! between candidates that match about as well the publisher's is
//! preferred (`rank::prefer_site`).
//!
//! Candidates sharing an identifier are merged ([`merge`]); each is scored
//! against the claim with [`assess`] and ranked
//! ([`rank`](rank::rank)). `verify` stops as soon as a candidate verifies,
//! so paid searches only run when the free sources weren't conclusive.
//!
//! [`matching::shared_title`]: aspero_core::matching::shared_title

use aspero_core::matching::PLAUSIBLE;
use aspero_core::{
    Assessment, Claim, FieldSet, IdKind, Notice, ProviderId, SourceRecord, Usage, WorkId,
};

use futures::FutureExt as _;
use futures::stream::{self, Stream, StreamExt};

use crate::limit::Limit;
use crate::verdict::{Verification, best_of, judge};
use crate::{Engine, EngineError, LookupResult, Progress, progress};
use std::sync::Arc;

mod gather;
mod merge;
mod rank;

use merge::assess;
pub use merge::compare;
pub(crate) use merge::{merge_notices, print_date};
use rank::rank;

/// When a verification asks for its best match's notices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Notices {
    /// Before the verdict: a claim verified alone.
    Now,
    /// Once the batch's claims are verified, all together; and never for
    /// a provisional verdict.
    Later,
}

/// Per work, its notices and the sources that failed asking
/// ([`Engine::notices_of`]).
pub(crate) type WorksNotices = Vec<Option<(SourceRecord, Vec<EngineError>)>>;

/// Claims verified at once in batches. Providers pace themselves, so this
/// overlaps different providers' waits rather than adding load to any one;
/// and it keeps a batch from queueing so many requests that a caller
/// sharing the engine (someone waiting) is stuck behind them.
const CLAIM_CONCURRENCY: usize = 4;

/// How a candidate was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Via {
    Lookup,
    CitationMatch,
    TitleSearch,
    KeywordSearch,
    /// A search by volume and first page.
    PlaceSearch,
}

impl Via {
    pub fn as_str(self) -> &'static str {
        match self {
            Via::Lookup => "lookup",
            Via::CitationMatch => "citation_match",
            Via::TitleSearch => "title_search",
            Via::KeywordSearch => "keyword_search",
            Via::PlaceSearch => "place_search",
        }
    }
}

/// One provider surfacing a candidate.
#[derive(Debug, Clone)]
pub struct Sighting {
    pub provider: ProviderId,
    pub via: Via,
    /// 1-based rank in that provider's results.
    pub rank: usize,
    pub score: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct Candidate {
    /// The best-matching record among those merged into this candidate.
    pub record: SourceRecord,
    /// Every identifier any merged record asserted.
    pub ids: Vec<WorkId>,
    pub sightings: Vec<Sighting>,
    pub assessment: Assessment,
    /// Editorial notices from every merged record, most detailed kept.
    pub notices: Vec<Notice>,
}

impl Candidate {
    /// The first retraction or withdrawal notice, if any.
    pub fn retraction(&self) -> Option<&Notice> {
        self.notices.iter().find(|u| u.kind.is_retraction())
    }
}

#[derive(Debug, Clone, Default)]
pub struct ResolveReport {
    /// Most confident first, but for the first: the claim's site's
    /// publisher's, when it matches about as well (`chosen_by_site`).
    pub candidates: Vec<Candidate>,
    /// Whether the first candidate is first for being the claim's site's
    /// publisher's ([`Claim::site`]): another would be first without it.
    pub chosen_by_site: bool,
    /// Lookups of the claim's identifiers, if it had any.
    pub lookups: Vec<LookupResult>,
    /// Providers that failed; their absence from candidates is not evidence.
    pub errors: Vec<EngineError>,
    /// Providers that failed when asked for the candidates' notices (they
    /// may be incomplete), or to search past the cache
    /// ([`CallOptions::fresh`](crate::CallOptions::fresh)), an old answer
    /// standing in. Never evidence about the claim.
    pub notice_errors: Vec<EngineError>,
    pub usage: Vec<(ProviderId, Usage)>,
}

impl ResolveReport {
    /// Every failure, once each: providers' searches, lookups of the
    /// claimed identifiers (another source's finding the record or not),
    /// and asks for notices.
    pub fn failures(&self) -> Vec<EngineError> {
        let lookups = self.lookups.iter().flat_map(|l| {
            l.attempts
                .iter()
                .filter_map(|a| match &a.outcome {
                    crate::Outcome::Failed(error) => Some(EngineError::Provider {
                        provider: a.provider.clone(),
                        error: error.clone(),
                    }),
                    _ => None,
                })
                .chain(l.errors.iter().cloned())
        });
        let mut all = Vec::new();
        for e in self
            .errors
            .iter()
            .cloned()
            .chain(lookups)
            .chain(self.notice_errors.iter().cloned())
        {
            crate::push_new(&mut all, e);
        }
        all
    }
}

impl Engine {
    /// Gathers and scores every candidate for `claim`. `limit` caps results
    /// per provider search.
    pub async fn resolve(&self, claim: &Claim, limit: u32) -> ResolveReport {
        let work = Box::pin(self.gather(claim, limit, None));
        let input = || format!("{claim:?}");
        self.observed("resolve", 1, input, work, crate::observe::never_fails)
            .await
    }

    /// Decides whether `claim` refers to a real work, stopping early once it
    /// does.
    ///
    /// A panic in aspero's own code (a bug) is caught here: the claim is
    /// [unverifiable](crate::Reason::InternalError), and the rest of a batch
    /// goes on.
    ///
    /// The best match's notices are asked for here, as a full lookup asks
    /// ([`add_notices`](Self::add_notices)); a batch asks for them all
    /// together once its claims are verified ([`Batch::late_notices`]).
    ///
    /// [`Batch::late_notices`]: crate::Batch::late_notices
    pub async fn verify(&self, claim: &Claim, limit: u32) -> Verification {
        self.verify_now(claim, limit, Notices::Now).await
    }

    async fn verify_now(&self, claim: &Claim, limit: u32, notices: Notices) -> Verification {
        let work = Box::pin(async {
            std::panic::AssertUnwindSafe(self.verify_claim(claim, limit, notices))
                .catch_unwind()
                .await
                .unwrap_or_else(|panic| Verification::internal(claim, &*panic))
        });
        let input = || format!("{claim:?}");
        self.observed("verify", 1, input, work, crate::observe::never_fails)
            .await
    }

    async fn verify_claim(&self, claim: &Claim, limit: u32, notices: Notices) -> Verification {
        // Alternative readings of claimed identifiers are looked up with
        // them, alongside the citation matchers; which was meant is settled
        // after, so a broken DOI costs no extra round of lookups.
        let mut wide = claim.clone();
        for a in &claim.alternatives {
            if claim.ids.contains(&a.claimed) && !wide.ids.contains(&a.alternative) {
                wide.ids.push(a.alternative.clone());
            }
        }
        let report = self.gather(&wide, limit, Some(claim)).await;
        self.judged(claim, report, notices).await
    }

    /// `report` judged for `claim`: its alternative readings settled,
    /// retraction notices detailed (and, `Now`, the best match's asked
    /// for), a book's edition checked.
    pub(super) async fn judged(
        &self,
        claim: &Claim,
        mut report: ResolveReport,
        notices: Notices,
    ) -> Verification {
        let settled = settle_alternatives(claim, &mut report);
        // Rescored against the reading settled on.
        progress::candidates(&report.candidates);
        self.detail_notices(&mut report).await;
        if notices == Notices::Now {
            self.best_notices(&settled, &mut report).await;
        }
        let mut v = judge(&settled, report);
        self.check_edition(&settled, &mut v).await;
        // As written, not as settled: a DOI cut short at a line break shows
        // beside the one found.
        let best = v.best_match.map(|i| &v.report.candidates[i].record.work);
        v.read = claim.as_read_beside(best);
        v
    }

    /// Verifies many claims, several at a time (each provider's pacing
    /// still applies), yielding each with its claim's index as soon as it
    /// completes: a slow claim doesn't hold up the rest.
    pub fn verify_many<'a>(
        &'a self,
        claims: &'a [Claim],
        limit: u32,
    ) -> impl Stream<Item = (usize, Verification)> + 'a {
        self.verify_many_with(claims, limit, None)
    }

    /// As [`verify_many`](Self::verify_many), saying each claim's progress
    /// to `progress` while it's verified ([`crate::Progress`]).
    pub(crate) fn verify_many_with<'a>(
        &'a self,
        claims: &'a [Claim],
        limit: u32,
        progress: Option<Arc<dyn Progress>>,
    ) -> impl Stream<Item = (usize, Verification)> + 'a {
        stream::iter(claims.iter().enumerate())
            .map(move |(i, claim)| {
                let scope = progress.clone().map(|p| progress::Scope::new(p, i));
                async move {
                    let verify = self.verify_now(claim, limit, Notices::Later);
                    let v = progress::within(scope.clone(), verify).await;
                    if let Some(scope) = scope {
                        scope.close();
                    }
                    (i, v)
                }
            })
            .buffer_unordered(CLAIM_CONCURRENCY)
    }

    /// For candidates known to be retracted only by a bare flag (OpenAlex's
    /// `is_retracted`), asks the other providers by identifier for the
    /// notice itself: date, notice DOI, source. Free, cached, and only for
    /// flagged works.
    async fn detail_notices(&self, report: &mut ResolveReport) {
        let bare = |c: &Candidate| {
            c.notices
                .iter()
                .any(|u| u.kind.is_retraction() && u.notice.is_none())
        };
        for entry in &self.entries {
            let provider = entry.provider.id();
            let kinds = &entry.provider.capabilities().lookup_kinds;
            let wanted: Vec<(usize, WorkId)> = report
                .candidates
                .iter()
                .enumerate()
                .filter(|(_, c)| bare(c) && !c.sightings.iter().any(|s| s.provider == provider))
                .filter_map(|(i, c)| {
                    Some((
                        i,
                        c.ids.iter().find(|id| kinds.contains(&id.kind()))?.clone(),
                    ))
                })
                .collect();
            if wanted.is_empty() {
                continue;
            }
            let ids: Vec<WorkId> = wanted.iter().map(|(_, id)| id.clone()).collect();
            let answers = self
                .answers_at(entry, &ids, FieldSet::ALL, &mut report.usage)
                .await;
            for ((i, _), answer) in wanted.into_iter().zip(answers) {
                let failed = match &answer.attempt.outcome {
                    crate::Outcome::Failed(error) => Some(error.clone()),
                    _ => self.unrenewed(&answer),
                };
                if let Some(error) = failed {
                    let provider = provider.clone();
                    crate::push_new(
                        &mut report.notice_errors,
                        EngineError::Provider { provider, error },
                    );
                }
                if let Some(record) = answer.record {
                    merge_notices(&mut report.candidates[i].notices, &record.work.notices);
                }
            }
        }
    }

    /// The notices of the work the verdict will be about, as a full lookup
    /// gives them ([`notices_of`](Self::notices_of)); failures go to
    /// `notice_errors`.
    async fn best_notices(&self, claim: &Claim, report: &mut ResolveReport) {
        let Some(c) = best_of(claim, report).and_then(|i| report.candidates.get_mut(i)) else {
            return;
        };
        let said = self.registry_said(c);
        let (mut asked, usage) = self
            .notices_of(vec![(c.merged_record(), said)], &Limit::default())
            .await;
        for (p, u) in usage {
            crate::add_usage(&mut report.usage, &p, u);
        }
        if let Some((work, errors)) = asked.pop().flatten() {
            c.notices = work.work.notices;
            // With what the index's record gave besides (#340).
            c.ids = work.ids;
            c.record.work.open_access = work.work.open_access;
            for e in errors {
                crate::push_new(&mut report.notice_errors, e);
            }
        }
    }

    /// Whether the DOI's registry found `c` too: its notices are merged in
    /// already, so it needn't be asked again.
    pub(crate) fn registry_said(&self, c: &Candidate) -> bool {
        self.registry()
            .is_some_and(|r| c.sightings.iter().any(|s| s.provider == r.provider.id()))
    }

    /// Each work with its notices as a full lookup gives them ([`add_notices`]):
    /// the DOI's registry's and Europe PMC's, in both directions, dated;
    /// with the sources that failed; the registry not asked about a work
    /// marked as one it found ([`registry_said`](Self::registry_said)).
    /// Asked together, cached as lookups are, and waited for until the
    /// `limit`, if one is set. `None` for a work with no
    /// identifier to ask by.
    ///
    /// [`add_notices`]: Self::add_notices
    pub(crate) async fn notices_of(
        &self,
        works: Vec<(SourceRecord, bool)>,
        limit: &Limit,
    ) -> (WorksNotices, Vec<(ProviderId, Usage)>) {
        let asked: Vec<bool> = works.iter().map(|(r, _)| !r.ids.is_empty()).collect();
        let (works, said): (Vec<SourceRecord>, Vec<bool>) =
            works.into_iter().filter(|(r, _)| !r.ids.is_empty()).unzip();
        let mut lookups = crate::LookupReport {
            results: works
                .into_iter()
                .map(|record| LookupResult {
                    id: record.ids[0].clone(),
                    record: Some(record),
                    attempts: Vec::new(),
                    errors: Vec::new(),
                })
                .collect(),
            usage: Vec::new(),
        };
        if !lookups.results.is_empty() {
            self.add_notices_besides(&mut lookups, &said, limit).await;
        }
        let mut answered = lookups.results.into_iter();
        let out = asked
            .into_iter()
            .map(|asked| {
                if !asked {
                    return None;
                }
                let result = answered.next()?;
                Some((result.record?, result.errors))
            })
            .collect();
        (out, lookups.usage)
    }

    /// Looks up every identifier the claims assert, in one batched call per
    /// provider. With a cache attached, this warms it so verifying the
    /// claims one by one (and streaming results) doesn't look them up one
    /// by one.
    pub async fn prefetch(&self, claims: &[Claim]) -> crate::LookupReport {
        let mut ids: Vec<WorkId> = Vec::new();
        for id in claims.iter().flat_map(|c| &c.ids) {
            if !ids.contains(id) {
                ids.push(id.clone());
            }
        }
        self.lookup(&ids, FieldSet::DEFAULT).await
    }
}

pub(crate) trait ClaimExt {
    fn is_descriptive(&self) -> bool;
}

impl ClaimExt for Claim {
    /// Whether the claim says anything besides identifiers.
    fn is_descriptive(&self) -> bool {
        self.text.is_some() || self.title.is_some() || !self.authors.is_empty()
    }
}

/// The claim with each claimed identifier that doesn't exist replaced by
/// an alternative reading that does, and the report made about that
/// claim: lookups of readings not taken dropped, candidates rescored.
fn settle_alternatives(claim: &Claim, report: &mut ResolveReport) -> Claim {
    let mut claim = claim.clone();
    let lookup = |id: &WorkId| report.lookups.iter().find(|l| l.id == *id);
    let missing = |id: &WorkId| lookup(id).is_some_and(LookupResult::is_not_found);
    let mut settled: Vec<(WorkId, WorkId)> = Vec::new();
    // The most confident candidate's confidence among those `id` names.
    let confidence = |id: &WorkId| {
        report
            .candidates
            .iter()
            .filter(|c| c.ids.contains(id))
            .map(|c| c.assessment.confidence)
            .reduce(f64::max)
    };
    for a in &claim.alternatives {
        if missing(&a.claimed) && lookup(&a.alternative).is_some_and(|l| l.record.is_some()) {
            settled.push((a.claimed.clone(), a.alternative.clone()));
            continue;
        }
        // A DOI as read cut short at a `.` where a line break became a
        // space, its first part another work's DOI or none (`10.1016/j` of
        // `10.1016/j. techsoc.2021.101500`, real-1 #707), beside the
        // reading that goes on: taken when that reading exists, or its
        // work, found by the citation's text, matches the citation at
        // least plausibly, and no work the DOI as read names does. (A
        // DOI printed whole that exists, beside another reading, was
        // meant.)
        let extends = a
            .alternative
            .to_string()
            .starts_with(&format!("{}.", a.claimed));
        let resolves = lookup(&a.alternative).is_some_and(|l| l.record.is_some())
            || confidence(&a.alternative).is_some_and(|c| c >= PLAUSIBLE);
        if extends && resolves && confidence(&a.claimed).is_none_or(|c| c < PLAUSIBLE) {
            settled.push((a.claimed.clone(), a.alternative.clone()));
        }
    }
    // A DOI that doesn't exist, and a work found by the citation's text
    // whose DOI starts with it: the same DOI, cut short at a line break
    // (#39). Or whose DOI is it without one of its hyphens: one a line
    // break put in a word and the reading kept (`10.1161/CIRCULA-TIONAHA…`,
    // real-1 #182).
    for id in claim
        .ids
        .iter()
        .filter(|id| id.kind() == IdKind::Doi && missing(id))
    {
        let cited = id.to_string();
        let unhyphenated = |doi: &str| {
            doi.len() + 1 == cited.len()
                && cited
                    .match_indices('-')
                    .any(|(at, _)| doi.starts_with(&cited[..at]) && doi.ends_with(&cited[at + 1..]))
        };
        let longer = report.candidates.iter().flat_map(|c| &c.ids).find(|c| {
            let doi = c.to_string();
            c.kind() == IdKind::Doi && (doi.starts_with(&cited) || unhyphenated(&doi)) && *c != id
        });
        if let Some(longer) = longer
            && !settled.iter().any(|(from, _)| from == id)
        {
            settled.push((id.clone(), longer.clone()));
        }
    }
    if claim.alternatives.is_empty() && settled.is_empty() {
        return claim;
    }
    for (from, to) in settled {
        for id in claim.ids.iter_mut().filter(|id| **id == from) {
            *id = to.clone();
        }
    }
    report.lookups.retain(|l| claim.ids.contains(&l.id));
    for c in &mut report.candidates {
        c.assessment = assess(&claim, &c.record, &c.ids, &c.notices);
        c.assessment.ids = merge::judge_ids(&claim, &c.ids, &c.record);
    }
    merge::contest(&mut report.candidates, &claim, &report.lookups);
    report.chosen_by_site = rank(&mut report.candidates, &claim);
    claim
}

#[cfg(test)]
mod tests {
    use aspero_core::{FieldSet, PartialDate, ProviderId, Raw, SourceRecord, Work, WorkType};
    use jiff::Timestamp;

    /// A record of a work titled `title`, by `authors`, in `year`.
    pub(super) fn titled(doi: &str, title: &str, authors: &[&str], year: i16) -> SourceRecord {
        let mut work = Work::default();
        work.title = Some(title.into());
        work.authors = authors
            .iter()
            .map(|a| aspero_core::Person::literal(*a))
            .collect();
        work.issued = Some(PartialDate::from_year(year));
        work.work_type = Some(WorkType::JournalArticle);
        SourceRecord::new(
            ProviderId::from_static("openalex"),
            vec![doi.parse().unwrap()],
            work,
            FieldSet::ALL,
            Raw {
                media_type: "application/json".into(),
                body: "{}".into(),
            },
            Timestamp::UNIX_EPOCH,
        )
    }
}
