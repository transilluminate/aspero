//! Verifying a batch of claims: every claimed identifier looked up in one
//! batched call first, then the claims verified several at a time, then
//! their best matches' notices asked for together.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use aspero_core::{Claim, Notice, ProviderId, SourceRecord, Usage};
use futures::stream::{self, BoxStream, Stream, StreamExt};

use crate::observe::{self, CallScope};
use crate::{Engine, EngineError, Progress, Verification, add_usage, push_new};

/// Verifications as they complete, each with its claim's index, in any
/// order, without their best matches' notices: those come together once
/// the stream ends, from [`late_notices`](Batch::late_notices).
/// [`usage`](Batch::usage) totals what the batch has cost so far, its
/// prefetch included.
pub struct Batch<'a> {
    engine: &'a Engine,
    steps: BoxStream<'a, Step>,
    /// Per verification with a best match, what to ask its notices by.
    asked: Vec<Asked>,
    usage: Vec<(ProviderId, Usage)>,
    /// More than one claim, the batch's id not yet taken: it is at the
    /// first poll.
    unnamed: bool,
    /// With more than one claim, outside an engine call: the id its
    /// claims' calls and prefetch name as `parent`.
    scope: Option<Arc<CallScope>>,
}

/// A verified claim's best match, as it was when its verification was
/// given.
struct Asked {
    index: usize,
    work: SourceRecord,
    errors: Vec<EngineError>,
}

/// A verified claim's best match's notices, asked for once its batch's
/// claims were verified ([`Batch::late_notices`]). Only for claims whose
/// notices or errors changed; never its verdict, reason or best match,
/// which notices don't decide.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct LateNotices {
    /// The claim's index in the batch's claims.
    pub index: usize,
    /// Every notice of the best match: to replace those its verification
    /// gave.
    pub notices: Vec<Notice>,
    /// Every source that failed for the claim, once each: those its
    /// verification gave and any that failed asking for notices.
    pub errors: Vec<EngineError>,
}

// One step at a time, straight from the stream: not worth boxing.
#[allow(clippy::large_enum_variant)]
enum Step {
    Prefetched(Vec<(ProviderId, Usage)>),
    Verified(usize, Verification),
}

impl Engine {
    /// Verifies many claims as one batch: with more than one, their
    /// identifiers are looked up together first (warming the cache), then
    /// claims are verified as by [`verify_many`](Engine::verify_many).
    ///
    /// Each claim's verify is an engine call, and so is the prefetch. With
    /// more than one claim, they're the batch's parts: each says the
    /// batch's id as its `parent` (DESIGN "Diagnostics events"). The batch
    /// takes its id when it's first polled: a [`CallId`](crate::CallId)
    /// given there, else a new one. One claim's verify is the call itself.
    /// Within another engine call (a check), all are that call's parts.
    pub fn verify_batch<'a>(&'a self, claims: &'a [Claim], limit: u32) -> Batch<'a> {
        self.verify_batch_with(claims, limit, None)
    }

    /// As [`verify_batch`](Self::verify_batch), saying each claim's
    /// progress to `progress` as it's verified, each claim by its index in
    /// `claims`. Everything said about a claim comes before its result.
    /// The prefetch says nothing: what it found comes from the cache.
    pub fn verify_batch_with<'a>(
        &'a self,
        claims: &'a [Claim],
        limit: u32,
        progress: Option<Arc<dyn Progress>>,
    ) -> Batch<'a> {
        let prefetch = async move {
            if claims.len() > 1 {
                self.prefetch(claims).await.usage
            } else {
                Vec::new()
            }
        };
        let verified = self
            .verify_many_with(claims, limit, progress)
            .map(|(i, v)| Step::Verified(i, v));
        Batch {
            engine: self,
            asked: Vec::new(),
            steps: stream::once(prefetch)
                .map(Step::Prefetched)
                .chain(verified)
                .boxed(),
            usage: Vec::new(),
            unnamed: claims.len() > 1,
            scope: None,
        }
    }
}

impl Batch<'_> {
    /// Usage per provider so far.
    pub fn usage(&self) -> &[(ProviderId, Usage)] {
        &self.usage
    }

    /// Adds usage spent alongside the batch (abstracts fetched for its
    /// results) to its total.
    pub fn add_usage(&mut self, usage: &[(ProviderId, Usage)]) {
        for (p, u) in usage {
            add_usage(&mut self.usage, p, *u);
        }
    }

    /// Once the stream has ended, the best matches' notices of the claims
    /// it gave, asked for together (a request or two per source, cached)
    /// as a full lookup asks: the DOI's registry's and Europe PMC's, in
    /// both directions, dated. One per claim whose notices or errors
    /// changed; a source that failed is in `errors` of each claim it was
    /// asked about. Asked once: called again, it answers nothing. A batch
    /// dropped before the end asks nothing.
    pub async fn late_notices(&mut self) -> Vec<LateNotices> {
        let asked = std::mem::take(&mut self.asked);
        if asked.is_empty() {
            return Vec::new();
        }
        let engine = self.engine;
        let works: Vec<SourceRecord> = asked.iter().map(|a| a.work.clone()).collect();
        let n = works.len();
        let input = || format!("{n} best matches' notices");
        let work = Box::pin(engine.notices_of(works));
        let mut call = std::pin::pin!(engine.observed(
            crate::observe::op::LOOKUP,
            n,
            input,
            work,
            crate::observe::never_fails,
        ));
        let scope = self.scope.clone();
        let (answers, usage) =
            std::future::poll_fn(|cx| observe::within(scope.clone(), || call.as_mut().poll(cx)))
                .await;
        self.add_usage(&usage);
        asked
            .into_iter()
            .zip(answers)
            .filter_map(|(a, answer)| {
                let (notices, failed) = answer?;
                let mut errors = a.errors;
                let before = errors.len();
                for e in failed {
                    push_new(&mut errors, e);
                }
                let changed = notices != a.work.work.notices || errors.len() > before;
                changed.then_some(LateNotices {
                    index: a.index,
                    notices,
                    errors,
                })
            })
            .collect()
    }

    /// The batch's total usage, once it's done.
    pub fn into_usage(self) -> Vec<(ProviderId, Usage)> {
        self.usage
    }
}

impl Stream for Batch<'_> {
    type Item = (usize, Verification);

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        loop {
            let this = &mut *self;
            if std::mem::take(&mut this.unnamed) {
                this.scope = observe::batch();
            }
            let polled = observe::within(this.scope.clone(), || this.steps.poll_next_unpin(cx));
            let step = match polled {
                Poll::Ready(Some(step)) => step,
                Poll::Ready(None) => return Poll::Ready(None),
                Poll::Pending => return Poll::Pending,
            };
            match step {
                Step::Prefetched(usage) => self.add_usage(&usage),
                Step::Verified(i, v) => {
                    self.add_usage(&v.report.usage);
                    if let Some(best) = v.best_match.map(|b| &v.report.candidates[b]) {
                        self.asked.push(Asked {
                            index: i,
                            work: best.merged_record(),
                            errors: v.report.failures(),
                        });
                    }
                    return Poll::Ready(Some((i, v)));
                }
            }
        }
    }
}
