//! Lookups by identifier: routing across providers, the cache, and
//! sharing calls in flight.

use aspero_core::matching::same_work_id;
use aspero_core::{
    Error, ErrorCategory, FieldSet, IdKind, Lookup, ProviderId, SourceRecord, Usage, WorkId,
};

use crate::inflight::Answer;
use crate::observe::{self, FromCache, op};
use crate::progress::{self, SourceState};
use crate::rt::{self, Instant};
use crate::{Engine, EngineError, Entry, Served, add_usage, transport};

/// The outcome of one provider's attempt at one ID.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum Outcome {
    Found,
    NotFound,
    Failed(Error),
}

/// A cached answer to a lookup, as one call may use it.
#[derive(Debug, Clone)]
// As big as the `Option<Option<SourceRecord>>` it stands for, and as
// short-lived: a call's answers, moved out as they're read.
#[allow(clippy::large_enum_variant)]
pub(crate) enum Cached {
    Found(SourceRecord),
    NotFound,
    /// Nothing usable cached: ask the provider (or, falling back, fail).
    Uncached,
}

impl Cached {
    /// The outcome and record to answer with; `None` when uncached.
    pub(crate) fn answer(self) -> Option<(Outcome, Option<SourceRecord>)> {
        match self {
            Cached::Found(record) => Some((Outcome::Found, Some(record))),
            Cached::NotFound => Some((Outcome::NotFound, None)),
            Cached::Uncached => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Attempt {
    pub provider: ProviderId,
    pub outcome: Outcome,
    pub served: Served,
}

#[derive(Debug, Clone)]
pub struct LookupResult {
    /// As requested.
    pub id: WorkId,
    pub record: Option<SourceRecord>,
    /// Every provider tried, in order. Empty: no enabled provider accepts
    /// this kind of identifier.
    pub attempts: Vec<Attempt>,
    /// Providers that failed while the record found was filled in after
    /// the lookup (its notices, open access, abstract, the DOI's registry's
    /// check):
    /// what they'd have added is unknown, and its absence is no evidence.
    /// Of a record not found, those that failed when no source whose "not
    /// found" is final ([`Capabilities::final_misses`]) said so: one of
    /// them might have it. Of a call past the cache
    /// ([`CallOptions::fresh`](crate::CallOptions::fresh)), also those
    /// that failed where their old answer stands in for the new one: what
    /// they say now is unknown.
    ///
    /// [`Capabilities::final_misses`]: aspero_core::Capabilities::final_misses
    pub errors: Vec<EngineError>,
}

impl LookupResult {
    /// No provider found it, and none that might have failed: every one
    /// that takes it answered, or one whose "not found" is final did.
    pub fn is_not_found(&self) -> bool {
        self.record.is_none()
            && self.errors.is_empty()
            && self
                .attempts
                .iter()
                .any(|a| matches!(a.outcome, Outcome::NotFound))
    }

    /// Whether the identifier doesn't exist: not found ([`is_not_found`]),
    /// of a kind the sources know all of. A PMCID, ISBN or PII none has may
    /// still be a real one.
    ///
    /// [`is_not_found`]: Self::is_not_found
    pub(crate) fn is_dead(&self) -> bool {
        matches!(self.id.kind(), IdKind::Doi | IdKind::Pmid | IdKind::Arxiv) && self.is_not_found()
    }

    /// Where the record came from: the last attempt that found it.
    pub fn served(&self) -> Option<Served> {
        self.attempts
            .iter()
            .rfind(|a| matches!(a.outcome, Outcome::Found))
            .map(|a| a.served)
    }

    /// Notes `attempt`, if it failed and what it would have said matters:
    /// once per provider and error.
    pub(crate) fn note_failed(&mut self, attempt: &Attempt) {
        if let Outcome::Failed(error) = &attempt.outcome {
            self.note(&attempt.provider, error);
        }
    }

    /// Notes that `provider` failed: once per provider and error.
    pub(crate) fn note(&mut self, provider: &ProviderId, error: &Error) {
        let (provider, error) = (provider.clone(), error.clone());
        crate::push_new(&mut self.errors, EngineError::Provider { provider, error });
    }

    /// Why nothing was asked, when no enabled provider accepts this kind
    /// of identifier.
    pub fn unsupported(&self) -> Option<String> {
        (self.record.is_none() && self.attempts.is_empty()).then(|| {
            format!(
                "no enabled provider looks up {} identifiers",
                self.id.kind()
            )
        })
    }
}

#[derive(Debug, Clone)]
pub struct LookupReport {
    /// One per requested ID, in request order.
    pub results: Vec<LookupResult>,
    /// Combined usage per provider that reported any.
    pub usage: Vec<(ProviderId, Usage)>,
}

impl Engine {
    /// Looks up every ID, falling through providers by priority. Never fails
    /// as a whole: per-ID outcomes are in the report.
    pub async fn lookup(&self, ids: &[WorkId], fields: FieldSet) -> LookupReport {
        let input = || {
            ids.iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(" ")
        };
        let work = Box::pin(self.lookup_skipping(ids, fields, None));
        self.observed(op::LOOKUP, ids.len(), input, work, observe::never_fails)
            .await
    }

    /// As [`lookup`](Self::lookup), without asking `skip` (a provider
    /// whose answer is already known).
    pub(crate) async fn lookup_skipping(
        &self,
        ids: &[WorkId],
        fields: FieldSet,
        skip: Option<&ProviderId>,
    ) -> LookupReport {
        let mut report = self.chain(ids, fields, skip).await;
        self.follow_piis(&mut report, fields, skip).await;
        self.drop_notice_abstracts(report.results.iter_mut().filter_map(|r| r.record.as_mut()));
        report
    }

    /// A PII found (by Crossref, the one source that can) is looked up
    /// again as the DOI its record gives, through the whole chain: the
    /// answer is the record a lookup of that DOI gives (OpenAlex's,
    /// usually), carrying the PII too, so verdicts and merging are a
    /// DOI's. The DOI's attempts follow the PII's. Where the DOI isn't
    /// found (all failing), the PII's record stands.
    async fn follow_piis(
        &self,
        report: &mut LookupReport,
        fields: FieldSet,
        skip: Option<&ProviderId>,
    ) {
        let wanted: Vec<(usize, WorkId)> = report
            .results
            .iter()
            .enumerate()
            .filter(|(_, r)| r.id.kind() == IdKind::Pii)
            .filter_map(|(i, r)| {
                let ids = &r.record.as_ref()?.ids;
                Some((i, ids.iter().find(|id| id.kind() == IdKind::Doi)?.clone()))
            })
            .collect();
        if wanted.is_empty() {
            return;
        }
        let dois: Vec<WorkId> = wanted.iter().map(|(_, doi)| doi.clone()).collect();
        let by_doi = self.chain(&dois, fields, skip).await;
        for (provider, usage) in by_doi.usage {
            add_usage(&mut report.usage, &provider, usage);
        }
        for ((i, _), found) in wanted.into_iter().zip(by_doi.results) {
            let result = &mut report.results[i];
            result.attempts.extend(found.attempts);
            if let Some(mut record) = found.record {
                for error in found.errors {
                    crate::push_new(&mut result.errors, error);
                }
                if !record.ids.contains(&result.id) {
                    record.ids.push(result.id.clone());
                }
                result.record = Some(record);
            }
        }
    }

    /// Asks each provider in turn about the IDs still missing.
    async fn chain(
        &self,
        ids: &[WorkId],
        fields: FieldSet,
        skip: Option<&ProviderId>,
    ) -> LookupReport {
        let mut results: Vec<LookupResult> = ids
            .iter()
            .map(|id| LookupResult {
                id: id.clone(),
                record: None,
                attempts: Vec::new(),
                errors: Vec::new(),
            })
            .collect();
        let mut usage: Vec<(ProviderId, Usage)> = Vec::new();

        // Not found where that is final (doi.org for DOIs): ask no further.
        let mut settled = vec![false; results.len()];
        let mut unrenewed: Vec<(usize, ProviderId, Error)> = Vec::new();
        for entry in &self.entries {
            if skip.is_some_and(|p| *p == entry.provider.id()) {
                continue;
            }
            let caps = entry.provider.capabilities();
            let eligible: Vec<usize> = (0..results.len())
                .filter(|&i| results[i].record.is_none() && !settled[i])
                .filter(|&i| caps.lookup_kinds.contains(&results[i].id.kind()))
                .collect();
            let ids: Vec<WorkId> = eligible.iter().map(|&i| results[i].id.clone()).collect();
            let answers = self.answers_at(entry, &ids, fields, &mut usage).await;
            for (&i, answer) in eligible.iter().zip(answers) {
                if let Some(error) = self.unrenewed(&answer) {
                    unrenewed.push((i, entry.provider.id(), error));
                }
                let (attempt, mut record) = (answer.attempt, answer.record);
                settled[i] = matches!(attempt.outcome, Outcome::NotFound)
                    && caps.final_misses.contains(&results[i].id.kind());
                // A record found for an identifier it doesn't list (OpenAlex
                // answers a Zenodo version's DOI with the concept's record)
                // is that identifier's: it carries it. Found by another
                // work's DOI (an article's, on its reprint's record), it's
                // named by that DOI.
                if let Some(r) = &mut record {
                    if !r.ids.iter().any(|id| same_work_id(id, &results[i].id)) {
                        r.ids.push(results[i].id.clone());
                    }
                    aspero_core::id::name_by(&mut r.ids, &results[i].id);
                }
                results[i].record = record;
                results[i].attempts.push(attempt);
            }
        }
        for (result, settled) in results.iter_mut().zip(settled) {
            if result.record.is_none() && !settled {
                for attempt in std::mem::take(&mut result.attempts) {
                    result.note_failed(&attempt);
                    result.attempts.push(attempt);
                }
            }
        }
        // Of an identifier nobody has, an old "not found" (a day old at
        // most) is answer enough.
        for (i, provider, error) in unrenewed {
            if results[i].record.is_some() {
                results[i].note(&provider, &error);
            }
        }
        LookupReport { results, usage }
    }

    /// Why `answer` is an old one, where the call asked past the cache.
    pub(crate) fn unrenewed(&self, answer: &Answer) -> Option<Error> {
        let asked_past = self.options.fresh && !self.options.offline;
        answer.stands_in_for.clone().filter(|_| asked_past)
    }

    /// As [`answers_at`](Self::answers_at), without saying which answers
    /// stand in for one that failed but by [`Attempt::served`].
    pub(crate) async fn lookup_at(
        &self,
        entry: &Entry,
        ids: &[WorkId],
        fields: FieldSet,
        usage: &mut Vec<(ProviderId, Usage)>,
    ) -> Vec<(Attempt, Option<SourceRecord>)> {
        let answers = self.answers_at(entry, ids, fields, usage).await;
        answers.into_iter().map(|a| (a.attempt, a.record)).collect()
    }

    /// Asks one provider about `ids` (all of kinds it accepts): fresh cached
    /// answers first (none, past the cache), the rest in batches with
    /// retries, and stale cached answers for any that fail. One answer per
    /// ID, in order.
    pub(crate) async fn answers_at(
        &self,
        entry: &Entry,
        ids: &[WorkId],
        fields: FieldSet,
        usage: &mut Vec<(ProviderId, Usage)>,
    ) -> Vec<Answer> {
        let provider = entry.provider.id();
        let caps = entry.provider.capabilities();
        let attempt = |outcome, served| Attempt {
            provider: provider.clone(),
            outcome,
            served,
        };
        if self.options.offline {
            let answers = self.offline_lookups(&provider, ids, fields);
            if answers.iter().any(|a| a.attempt.served == Served::Live) {
                progress::source(&provider, op::LOOKUP, SourceState::Failed(Error::Offline));
            }
            let cached = answers.iter().filter(|a| a.attempt.served != Served::Live);
            if answers.iter().any(|a| a.attempt.served != Served::Live) {
                answered(&provider, cached, true);
            }
            return answers;
        }
        let mut answers: Vec<Option<Answer>> = vec![None; ids.len()];

        // Fresh cached answers first (one cache read for the whole set).
        let mut pending = Vec::new();
        let mut from_cache = 0;
        for (i, cached) in self
            .cached_lookups(&provider, ids, fields)
            .into_iter()
            .enumerate()
        {
            answers[i] = if let Some((outcome, record)) = cached.answer() {
                from_cache += 1;
                Some(Answer::new(attempt(outcome, Served::Cache), record))
            } else {
                pending.push(i);
                None
            };
        }

        observe::served(&provider, op::LOOKUP, FromCache::Hit, from_cache);
        if from_cache > 0 {
            answered(&provider, answers.iter().flatten(), true);
        }
        // Ask about the rest, unless another caller is already asking.
        let wanted: Vec<(usize, WorkId)> = pending.iter().map(|&i| (i, ids[i].clone())).collect();
        let (mut leads, joined) = self.inflight.claim(&provider, &wanted, fields);
        let mut led = leads.indices();
        let free = caps.max_free_batch;
        let mut size = caps.max_batch.max(1);
        if self.taped {
            // Under a tape, one ID per request, so each ID's answer replays
            // however later batches are made up; batches recorded whole
            // replay as before.
            let replayed;
            (led, replayed) = self
                .replay_batches(entry, ids, &led, size, fields, usage)
                .await;
            for (i, answer) in replayed {
                answers[i] = Some(answer);
            }
            size = 1;
        } else if free > 0
            && led.len() > free
            && (self.health.only_free(&provider, (self.clock)())
                || self.check_cap(entry).await.is_err())
        {
            // Batches cost where single lookups don't (OpenAlex): past a
            // daily cap or a spent quota, IDs go as many at a time as is
            // free.
            size = size.min(free);
        }
        let mut rest = &led[..];
        while !rest.is_empty() {
            let (chunk, after) = rest.split_at(size.min(rest.len()));
            leads.publish(&answers);
            let batch: Vec<WorkId> = chunk.iter().map(|&i| ids[i].clone()).collect();
            let error = match self.ask_batch(entry, batch, fields).await {
                Ok((spent, answered)) => {
                    if let Some(u) = spent {
                        add_usage(usage, &provider, u);
                    }
                    if let Some(answered) = answered {
                        for (&i, answer) in chunk.iter().zip(answered) {
                            answers[i] = Some(answer);
                        }
                        rest = after;
                        continue;
                    }
                    Error::decode(ContractViolation)
                }
                // The batch that spent the quota: what's free goes on.
                Err(Error::QuotaExhausted { .. })
                    if free > 0
                        && chunk.len() > free
                        && self.health.only_free(&provider, (self.clock)()) =>
                {
                    size = free;
                    continue;
                }
                Err(error) => error,
            };

            // Out of budget or credentials: don't spend more calls on this
            // provider in this lookup.
            let give_up = matches!(
                error.category(),
                ErrorCategory::Throttled | ErrorCategory::Auth
            );
            let affected = if give_up { rest } else { chunk };
            self.fall_back(&provider, ids, affected, &error, &mut answers);
            rest = if give_up { &[] } else { after };
        }
        leads.publish(&answers);
        drop(leads);

        // Answers others fetched; ask again for any they gave up on.
        // Waited for as long as this caller would wait for its own, which
        // may be less than theirs.
        let mut abandoned = Vec::new();
        let patience = self.options.apply(&entry.policy).deadline;
        let deadline = Instant::now().checked_add(patience);
        progress::numbered(async {
            if !joined.is_empty() {
                progress::source(&provider, op::LOOKUP, SourceState::Asked);
            }
            let (mut fetched, mut late) = (Vec::new(), Vec::new());
            for (i, call) in joined {
                let answer = match deadline {
                    Some(deadline) => rt::timeout_at(deadline, call.answer()).await,
                    None => Ok(call.answer().await),
                };
                match answer {
                    Ok(Some(answer)) => {
                        fetched.push(i);
                        answers[i] = Some(answer);
                    }
                    Ok(None) => abandoned.push(i),
                    Err(_elapsed) => late.push(i),
                }
            }
            if !late.is_empty() {
                let failed = SourceState::Failed(Error::Timeout);
                progress::source(&provider, op::LOOKUP, failed);
                self.fall_back(&provider, ids, &late, &Error::Timeout, &mut answers);
            }
            if !fetched.is_empty() {
                let others = fetched.iter().filter_map(|&i| answers[i].as_ref());
                answered(&provider, others, false);
            } else if !abandoned.is_empty() {
                // Nothing answered: asked again under this request.
                self.ask_again(entry, ids, fields, usage, &mut abandoned, &mut answers)
                    .await;
            }
        })
        .await;
        self.ask_again(entry, ids, fields, usage, &mut abandoned, &mut answers)
            .await;
        answers
            .into_iter()
            .map(|a| a.expect("every ID answered from cache, provider or failure"))
            .collect()
    }

    /// Answers the `affected` (their indices in `ids`) where `provider`
    /// failed with `error`: an old answer, which beats none, or the error.
    fn fall_back(
        &self,
        provider: &ProviderId,
        ids: &[WorkId],
        affected: &[usize],
        error: &Error,
        answers: &mut [Option<Answer>],
    ) {
        let attempt = |outcome, served| Attempt {
            provider: provider.clone(),
            outcome,
            served,
        };
        let affected_ids: Vec<WorkId> = affected.iter().map(|&i| ids[i].clone()).collect();
        let mut stale = Vec::new();
        for (&i, old) in affected
            .iter()
            .zip(self.fallback_lookups(provider, &affected_ids))
        {
            answers[i] = Some(match old.answer() {
                Some((outcome, record)) => {
                    stale.push(i);
                    Answer {
                        stands_in_for: Some(error.clone()),
                        ..Answer::new(attempt(outcome, Served::Stale), record)
                    }
                }
                None => Answer::new(attempt(Outcome::Failed(error.clone()), Served::Live), None),
            });
        }
        let cached = FromCache::Stale(error.kind().as_str());
        observe::served(provider, op::LOOKUP, cached, stale.len());
        if !stale.is_empty() {
            let stale = stale.iter().filter_map(|&i| answers[i].as_ref());
            answered(provider, stale, true);
        }
    }

    /// Asks `entry` again about the `abandoned` (their indices in `ids`):
    /// the IDs another caller was asking, then gave up on.
    async fn ask_again(
        &self,
        entry: &Entry,
        ids: &[WorkId],
        fields: FieldSet,
        usage: &mut Vec<(ProviderId, Usage)>,
        abandoned: &mut Vec<usize>,
        answers: &mut [Option<Answer>],
    ) {
        if abandoned.is_empty() {
            return;
        }
        let retry: Vec<WorkId> = abandoned.iter().map(|&i| ids[i].clone()).collect();
        let again = Box::pin(self.answers_at(entry, &retry, fields, usage)).await;
        for (i, answer) in abandoned.drain(..).zip(again) {
            answers[i] = Some(answer);
        }
    }

    /// Asks `entry` about `batch` (paid past its free batch size), and
    /// remembers the answers: the call's usage, and its answers (`None`
    /// when they break the contract). Finished and cached, once sent, even
    /// if the caller stops waiting ([`finish_paid`](Self::finish_paid)).
    async fn ask_batch(
        &self,
        entry: &Entry,
        batch: Vec<WorkId>,
        fields: FieldSet,
    ) -> Result<(Option<Usage>, Option<Vec<Answer>>), Error> {
        let provider = entry.provider.id();
        let said = !transport::peeking();
        progress::numbered(async {
            if said {
                progress::source(&provider, op::LOOKUP, SourceState::Asked);
            }
            let answer = self.send_batch(entry, batch, fields).await;
            if said {
                match &answer {
                    Ok((_, Some(answers))) => answered(&provider, answers.iter(), false),
                    Ok((_, None)) => {
                        let failed = SourceState::Failed(Error::decode(ContractViolation));
                        progress::source(&provider, op::LOOKUP, failed);
                    }
                    Err(error) => {
                        let failed = SourceState::Failed(error.clone());
                        progress::source(&provider, op::LOOKUP, failed);
                    }
                }
            }
            answer
        })
        .await
    }

    /// Sends `batch` to `entry` for [`ask_batch`](Self::ask_batch).
    async fn send_batch(
        &self,
        entry: &Entry,
        batch: Vec<WorkId>,
        fields: FieldSet,
    ) -> Result<(Option<Usage>, Option<Vec<Answer>>), Error> {
        let free = entry.provider.capabilities().max_free_batch;
        let (engine, owned) = (self.clone(), entry.clone());
        let ask = async move {
            let entry = &owned;
            let ask = || entry.provider.lookup(&batch, fields);
            let answer = if batch.len() > free {
                engine.call_paid(entry, op::LOOKUP, ask).await
            } else {
                engine.call(entry, op::LOOKUP, true, ask).await
            };
            answer.map(|resp| {
                let answered = engine.answered(&entry.provider.id(), &batch, resp.value);
                (resp.usage, answered)
            })
        };
        self.finish_paid(entry, ask, |answer| answer.as_ref().ok()?.0, None)
            .await
    }

    /// A provider's answers to `batch`, live, remembered in the cache; `None`
    /// when they break the contract (one answer per ID, in order), which is
    /// a provider bug, not a miss.
    fn answered(
        &self,
        provider: &ProviderId,
        batch: &[WorkId],
        lookups: Vec<Lookup>,
    ) -> Option<Vec<Answer>> {
        let in_order =
            lookups.len() == batch.len() && lookups.iter().zip(batch).all(|(l, id)| &l.id == id);
        if !in_order {
            return None;
        }
        let stored: Vec<_> = lookups.iter().map(|l| (&l.id, l.record.as_ref())).collect();
        self.remember_lookups(provider, &stored);
        let answers = lookups
            .into_iter()
            .map(|lookup| {
                let outcome = match lookup.record {
                    Some(_) => Outcome::Found,
                    None => Outcome::NotFound,
                };
                let attempt = Attempt {
                    provider: provider.clone(),
                    outcome,
                    served: Served::Live,
                };
                Answer::new(attempt, lookup.record)
            })
            .collect();
        Some(answers)
    }

    /// Under a tape, the batches of `led` (indices into `ids`, `size` at a
    /// time, as they'd be asked untaped) that the tape holds whole, asked
    /// replay-only: a tape recorded before lookups went one ID at a time
    /// replays its batches while they're made up the same. The IDs still
    /// to ask, and the answers replayed.
    async fn replay_batches(
        &self,
        entry: &Entry,
        ids: &[WorkId],
        led: &[usize],
        size: usize,
        fields: FieldSet,
        usage: &mut Vec<(ProviderId, Usage)>,
    ) -> (Vec<usize>, Vec<(usize, Answer)>) {
        let provider = entry.provider.id();
        let (mut rest, mut replayed) = (Vec::new(), Vec::new());
        for chunk in led.chunks(size) {
            // One ID is asked alone anyway.
            if chunk.len() < 2 {
                rest.extend_from_slice(chunk);
                continue;
            }
            let batch: Vec<WorkId> = chunk.iter().map(|&i| ids[i].clone()).collect();
            let ask = entry.provider.lookup(&batch, fields);
            let answered = match transport::replaying_only(ask).await {
                Ok(resp) => {
                    if let Some(u) = resp.usage {
                        add_usage(usage, &provider, u);
                    }
                    self.answered(&provider, &batch, resp.value)
                }
                Err(_) => None,
            };
            match answered {
                Some(answers) => replayed.extend(chunk.iter().copied().zip(answers)),
                None => rest.extend_from_slice(chunk),
            }
        }
        (rest, replayed)
    }

    // Cache access. Cache failures are never fatal: a broken cache behaves
    // like an empty one, and failed writes are skipped.

    /// For each ID, a fresh cached answer covering `fields`: a record, a
    /// fresh "not found", or uncached to ask the provider (always, past
    /// the cache).
    pub(crate) fn cached_lookups(
        &self,
        provider: &ProviderId,
        ids: &[WorkId],
        fields: FieldSet,
    ) -> Vec<Cached> {
        let policy = self.cache_policy;
        self.cache_entries(provider, ids)
            .into_iter()
            .map(|entry| {
                let Some(entry) = entry else {
                    return Cached::Uncached;
                };
                let fresh = match &entry.value {
                    Some(record) => {
                        self.current(&entry, policy.records) && fields.is_subset(record.fields)
                    }
                    None => self.current(&entry, policy.misses),
                };
                match (fresh, entry.value) {
                    (true, Some(record)) => Cached::Found(record),
                    (true, None) => Cached::NotFound,
                    (false, _) => Cached::Uncached,
                }
            })
            .collect()
    }

    /// For each ID, the cached answer to serve as stale when the provider
    /// fails: any record, however old, or a "not found" within its
    /// lifetime (which only a call past the cache gets this far with;
    /// older ones aren't served). Uncached where there's neither.
    fn fallback_lookups(&self, provider: &ProviderId, ids: &[WorkId]) -> Vec<Cached> {
        let now = (self.clock)();
        self.cache_entries(provider, ids)
            .into_iter()
            .map(|entry| match entry {
                Some(e) => match e.value {
                    Some(record) => Cached::Found(record),
                    None if e.is_fresh(now, self.cache_policy.misses) => Cached::NotFound,
                    None => Cached::Uncached,
                },
                None => Cached::Uncached,
            })
            .collect()
    }

    /// Every answer from the cache, however old: offline.
    fn offline_lookups(
        &self,
        provider: &ProviderId,
        ids: &[WorkId],
        fields: FieldSet,
    ) -> Vec<Answer> {
        let fresh = self.cached_lookups(provider, ids, fields);
        let any = self.stale_lookups(provider, ids);
        let attempt = |outcome, served| Attempt {
            provider: provider.clone(),
            outcome,
            served,
        };
        let answers: Vec<Answer> = fresh
            .into_iter()
            .zip(any)
            .map(|(fresh, any)| match (fresh.answer(), any) {
                (Some((outcome, record)), _) => (attempt(outcome, Served::Cache), record),
                (None, Some(record)) => (attempt(Outcome::Found, Served::Stale), Some(record)),
                (None, None) => (attempt(Outcome::Failed(Error::Offline), Served::Live), None),
            })
            .map(|(attempt, record)| Answer::new(attempt, record))
            .collect();
        let count = |served| {
            let from = answers.iter().filter(|a| a.attempt.served == served);
            from.count()
        };
        observe::served(provider, op::LOOKUP, FromCache::Hit, count(Served::Cache));
        let stale = count(Served::Stale);
        observe::served(provider, op::LOOKUP, FromCache::Stale("offline"), stale);
        answers
    }

    /// For each ID, any cached record, however old.
    pub(crate) fn stale_lookups(
        &self,
        provider: &ProviderId,
        ids: &[WorkId],
    ) -> Vec<Option<SourceRecord>> {
        self.cache_entries(provider, ids)
            .into_iter()
            .map(|entry| entry.and_then(|e| e.value))
            .collect()
    }

    fn cache_entries(
        &self,
        provider: &ProviderId,
        ids: &[WorkId],
    ) -> Vec<Option<aspero_store::CachedLookup>> {
        self.cache
            .as_ref()
            .and_then(|c| c.get_lookups(provider, ids).ok())
            .unwrap_or_else(|| vec![None; ids.len()])
    }

    fn remember_lookups(
        &self,
        provider: &ProviderId,
        answers: &[(&WorkId, Option<&SourceRecord>)],
    ) {
        if let Some(cache) = &self.cache {
            let _ = cache.put_lookups(provider, answers, (self.clock)());
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error("provider answered a batch lookup out of order or incompletely")]
struct ContractViolation;

/// Says `answers` (a provider's to a lookup) as answered: the works they
/// found.
fn answered<'a>(provider: &ProviderId, answers: impl Iterator<Item = &'a Answer>, cached: bool) {
    if progress::listening() {
        let works = answers.filter(|a| a.record.is_some()).count();
        progress::source(
            provider,
            op::LOOKUP,
            SourceState::Answered { works, cached },
        );
    }
}
