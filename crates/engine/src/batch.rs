//! Verifying a batch of claims: every claimed identifier looked up in one
//! batched call first, then the claims verified several at a time, their
//! best matches' notices asked for in chunks as they finish.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use std::time::Duration;

use aspero_core::{Claim, Error, Notice, OpenAccess, ProviderId, SourceRecord, Usage, WorkId};
use futures::FutureExt as _;
use futures::future::BoxFuture;
use futures::stream::{self, BoxStream, FuturesUnordered, Stream, StreamExt};

use crate::observe::{self, CallScope};
use crate::resolve::WorksNotices;
use crate::{Engine, EngineError, Progress, Verification, add_usage, push_new};

/// Claims whose best matches' notices are asked for together, as they
/// finish: few enough that the last chunk, asked once every claim is
/// verified, is quick; enough that the requests are few.
const CHUNK: usize = 10;

/// The longest [`Batch::late_notices`] waits once every claim is verified:
/// a slow registry doesn't hold the call open. Claims still waiting then
/// name the sources asked as timed out.
pub const NOTICES_WAIT: Duration = Duration::from_secs(10);

/// A chunk's answer: its number, each work's notices, the usage.
type Answered = (usize, WorksNotices, Vec<(ProviderId, Usage)>);

/// Verifications as they complete, each with its claim's index, in any
/// order, without their best matches' notices: those are asked for in
/// chunks while the rest are verified, and come from
/// [`late_notices`](Batch::late_notices) once the stream ends.
/// [`usage`](Batch::usage) totals what the batch has cost so far, its
/// prefetch included.
pub struct Batch<'a> {
    engine: &'a Engine,
    steps: BoxStream<'a, Step>,
    /// Verified claims' best matches not yet asked about.
    pending: Vec<Asked>,
    /// Chunks asked about and not yet answered, by number.
    asking: Vec<(usize, Vec<Asked>)>,
    inflight: FuturesUnordered<BoxFuture<'a, Answered>>,
    /// Answered, to give at the end.
    late: Vec<LateNotices>,
    chunks: usize,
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
    /// The DOI's registry found it too: not asked again.
    registry_said: bool,
    errors: Vec<EngineError>,
}

impl Asked {
    /// What an answer (the work with its notices, and the sources that
    /// failed) changes: `None` when nothing.
    fn answered(self, work: SourceRecord, failed: Vec<EngineError>) -> Option<LateNotices> {
        let mut errors = self.errors;
        let before = errors.len();
        for e in failed {
            push_new(&mut errors, e);
        }
        let (was, is) = (&self.work, &work);
        let changed = is.work.notices != was.work.notices
            || is.ids != was.ids
            || is.work.open_access != was.work.open_access
            || errors.len() > before;
        changed.then_some(LateNotices {
            index: self.index,
            notices: work.work.notices,
            ids: work.ids,
            open_access: work.work.open_access,
            errors,
        })
    }
}

/// A verified claim's best match's notices, asked for after its verdict
/// ([`Batch::late_notices`]). Only for claims for which any of these
/// changed; never its verdict, reason or best match, which notices don't
/// decide.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct LateNotices {
    /// The claim's index in the batch's claims.
    pub index: usize,
    /// Every notice of the best match: to replace those its verification
    /// gave.
    pub notices: Vec<Notice>,
    /// Every identifier of the best match, to replace its own: with the
    /// PMID and PMCID Europe PMC's record gave, asked for its notices.
    pub ids: Vec<WorkId>,
    /// The best match's open access, to replace its own: Europe PMC's
    /// where it had none.
    pub open_access: Option<OpenAccess>,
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
            pending: Vec::new(),
            asking: Vec::new(),
            inflight: FuturesUnordered::new(),
            late: Vec::new(),
            chunks: 0,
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
    /// it gave, asked for as a full lookup asks (the DOI's registry's and
    /// Europe PMC's, in both directions, dated), in chunks of a few claims
    /// as they finished, cached: what's still out is waited for at most
    /// [`NOTICES_WAIT`]. One per claim whose notices, identifiers, open access or
    /// errors changed; a
    /// source that failed, or was still out at the limit, is in `errors`
    /// of each claim it was asked about. Answers once: called again, it
    /// answers nothing. A batch dropped before the end gives nothing.
    pub async fn late_notices(&mut self) -> Vec<LateNotices> {
        self.ask();
        let scope = self.scope.clone();
        let inflight = &mut self.inflight;
        let mut answered = Vec::new();
        let drain = std::future::poll_fn(|cx| {
            observe::within(scope.clone(), || {
                loop {
                    match inflight.poll_next_unpin(cx) {
                        Poll::Ready(Some(chunk)) => answered.push(chunk),
                        Poll::Ready(None) => return Poll::Ready(()),
                        Poll::Pending => return Poll::Pending,
                    }
                }
            })
        });
        let finished = crate::rt::timeout(NOTICES_WAIT, drain).await.is_ok();
        for chunk in answered {
            self.take(chunk);
        }
        if !finished {
            // Still out at the limit: those claims name the sources asked.
            let sources = self.engine.notice_sources();
            for (_, asked) in std::mem::take(&mut self.asking) {
                for a in asked {
                    let work = a.work.clone();
                    let timed_out = sources.iter().map(|provider| EngineError::Provider {
                        provider: provider.clone(),
                        error: Error::Timeout,
                    });
                    self.late.extend(a.answered(work, timed_out.collect()));
                }
            }
            observe::drop_for(observe::Why::Deadline, std::mem::take(&mut self.inflight));
        }
        std::mem::take(&mut self.late)
    }

    /// Asks about the pending claims' best matches, in the background, a
    /// chunk at a time.
    fn ask(&mut self) {
        let mut pending = std::mem::take(&mut self.pending);
        while !pending.is_empty() {
            let rest = pending.split_off(pending.len().min(CHUNK));
            self.ask_chunk(pending);
            pending = rest;
        }
    }

    /// Asks about the next chunk of pending claims, the first finished.
    fn ask_next(&mut self) {
        let rest = self.pending.split_off(self.pending.len().min(CHUNK));
        let chunk = std::mem::replace(&mut self.pending, rest);
        self.ask_chunk(chunk);
    }

    /// Asks about one chunk's best matches, in the background.
    fn ask_chunk(&mut self, asked: Vec<Asked>) {
        let works: Vec<(SourceRecord, bool)> = asked
            .iter()
            .map(|a| (a.work.clone(), a.registry_said))
            .collect();
        let (number, engine) = (self.chunks, self.engine);
        self.chunks += 1;
        self.asking.push((number, asked));
        let n = works.len();
        let call = async move {
            let input = || format!("{n} best matches' notices");
            let work = Box::pin(engine.notices_of(works));
            let asking = engine.observed(
                crate::observe::op::LOOKUP,
                n,
                input,
                work,
                crate::observe::never_fails,
            );
            // A bug in asking loses the notices, not the batch.
            let (answers, usage) = std::panic::AssertUnwindSafe(asking)
                .catch_unwind()
                .await
                .unwrap_or_else(|_| (vec![None; n], Vec::new()));
            (number, answers, usage)
        };
        self.inflight.push(call.boxed());
    }

    /// Takes in a chunk's answer.
    fn take(&mut self, (number, answers, usage): Answered) {
        self.add_usage(&usage);
        let Some(at) = self.asking.iter().position(|(n, _)| *n == number) else {
            return;
        };
        let (_, asked) = self.asking.remove(at);
        for (a, answer) in asked.into_iter().zip(answers) {
            if let Some((work, failed)) = answer {
                self.late.extend(a.answered(work, failed));
            }
        }
    }

    /// Takes in the chunks answered so far, without waiting, and asks the
    /// next once none is out.
    fn take_answered(&mut self, cx: &mut Context<'_>) {
        let scope = self.scope.clone();
        loop {
            // Polled, so a chunk's answer wakes this stream.
            while let Poll::Ready(Some(chunk)) =
                observe::within(scope.clone(), || self.inflight.poll_next_unpin(cx))
            {
                self.take(chunk);
            }
            if self.pending.len() < CHUNK || !self.inflight.is_empty() {
                return;
            }
            self.ask_next();
        }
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
            // Chunks asked about meanwhile go on, beside the claims.
            this.take_answered(cx);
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
                        let registry_said = self.engine.registry_said(best);
                        self.pending.push(Asked {
                            index: i,
                            work: best.merged_record(),
                            registry_said,
                            errors: v.report.failures(),
                        });
                        // One chunk out at a time: the claims' searches
                        // come first at sources that pace both.
                        if self.pending.len() >= CHUNK && self.inflight.is_empty() {
                            self.ask_next();
                        }
                    }
                    return Poll::Ready(Some((i, v)));
                }
            }
        }
    }
}
