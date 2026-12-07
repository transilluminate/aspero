//! Progress while a claim is verified: each source as it's asked, held
//! back, answered or failed, and the ranked candidates so far
//! ([`Engine::verify_batch_with`](crate::Engine::verify_batch_with)).
//!
//! A claim's verify runs with a task-local scope naming its index and
//! the caller's [`Progress`]. The places that ask providers (a search, a
//! batch of lookups), wait for them (pacing, a retry's delay) and rank
//! candidates say what happened through it; outside a scope they say
//! nothing. A paid request finished detached carries the scope
//! ([`carried`]), and the scope closes when its claim's verify returns,
//! so nothing for a claim comes after its result.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;

use aspero_core::{Error, ProviderId, WorkId};

use crate::lock;
use crate::observe::op;
use crate::resolve::Candidate;
use crate::verdict::Verification;

/// Receives a batch's progress, claim by claim. Called on the engine's
/// tasks while they work: return quickly, and never call back into the
/// engine from here.
pub trait Progress: Send + Sync {
    /// A source asked, held back, answered or failed for the claim at
    /// `index` (its position in the batch's claims).
    fn source(&self, index: usize, step: &SourceStep);
    /// The claim's candidates so far, most confident first, after each
    /// answer that changes them.
    fn candidates(&self, index: usize, candidates: &[Candidate]);

    /// The claim's verdict so far, at most once: when every source
    /// searched but those `waiting` has answered and the search goes on
    /// (it stops early only once a work is seen by two sources), the
    /// verification as it would be if they never answered (#278). Its
    /// result still follows, whether the same or not. Ignored unless
    /// overridden.
    fn provisional(&self, index: usize, verification: &Verification, waiting: &[ProviderId]) {
        let _ = (index, verification, waiting);
    }
}

/// One step at one source.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct SourceStep {
    pub provider: ProviderId,
    /// An identifier lookup, else a search.
    pub lookup: bool,
    pub state: SourceState,
    /// Which request this step is of, from 1, unique within the claim's
    /// verify (#277): every step of one request has it, from its
    /// [`Asked`](SourceState::Asked) through any
    /// [`Waiting`](SourceState::Waiting) to its
    /// [`Answered`](SourceState::Answered) or
    /// [`Failed`](SourceState::Failed). A cached answer, fresh or served
    /// when a source failed, has a number of its own. A request that
    /// waited on another caller's asking the same, which gave it up, is
    /// asked again under its number. One still out when the claim's
    /// result comes says nothing more.
    pub request: u32,
}

/// What a source is doing.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum SourceState {
    /// Sent (a lookup batch, a search).
    Asked,
    /// Held back before it's sent or sent again: pacing, a 429's backoff,
    /// a retry's delay. `None`: until a request in flight there finishes.
    Waiting {
        seconds: Option<f64>,
    },
    /// Answered, with `works` found. A fresh cached answer comes with no
    /// [`Asked`](Self::Asked) before it; an older one served when the
    /// source failed comes after the [`Failed`](Self::Failed).
    Answered {
        works: usize,
        cached: bool,
    },
    Failed(Error),
}

/// Waits shorter than this aren't worth saying: pacing's usual gaps.
const WORTH_SAYING: Duration = Duration::from_millis(200);

tokio::task_local! {
    static SCOPE: Arc<Scope>;
    /// The number of the request in progress ([`numbered`]).
    static REQUEST: u32;
}

/// One claim's verify in progress.
pub(crate) struct Scope {
    sink: Arc<dyn Progress>,
    index: usize,
    open: AtomicBool,
    /// The last request number given, none at first.
    requests: AtomicU32,
    /// The candidates last said, none at first: each one's identifiers
    /// and confidence.
    said: std::sync::Mutex<Vec<(Vec<WorkId>, u64)>>,
}

impl Scope {
    pub(crate) fn new(sink: Arc<dyn Progress>, index: usize) -> Arc<Self> {
        Arc::new(Scope {
            sink,
            index,
            open: AtomicBool::new(true),
            requests: AtomicU32::new(0),
            said: std::sync::Mutex::default(),
        })
    }

    /// Ends the claim's progress: a detached request finishing later says
    /// nothing.
    pub(crate) fn close(&self) {
        self.open.store(false, Ordering::Relaxed);
    }

    fn next_request(&self) -> u32 {
        self.requests.fetch_add(1, Ordering::Relaxed) + 1
    }
}

/// Runs `work` in `scope`, if any.
pub(crate) async fn within<F: Future>(scope: Option<Arc<Scope>>, work: F) -> F::Output {
    match scope {
        Some(scope) => SCOPE.scope(scope, work).await,
        None => work.await,
    }
}

/// `work`, to be spawned, with the scope and request in progress here.
pub(crate) fn carried<F: Future>(work: F) -> impl Future<Output = F::Output> {
    let request = REQUEST.try_with(|n| *n).ok();
    within(SCOPE.try_with(Arc::clone).ok(), async move {
        match request {
            Some(n) => REQUEST.scope(n, work).await,
            None => work.await,
        }
    })
}

/// Runs `work` as one request: the steps it says (asked, waiting, then
/// answered or failed) share a number of their own. Inside another
/// request, it's part of that one: sent again for it.
pub(crate) async fn numbered<F: Future>(work: F) -> F::Output {
    match open().filter(|_| REQUEST.try_with(|_| ()).is_err()) {
        Some(scope) => REQUEST.scope(scope.next_request(), work).await,
        None => work.await,
    }
}

fn open() -> Option<Arc<Scope>> {
    SCOPE
        .try_with(Arc::clone)
        .ok()
        .filter(|s| s.open.load(Ordering::Relaxed))
}

/// Whether anyone is listening: worth preparing candidates for.
pub(crate) fn listening() -> bool {
    open().is_some()
}

/// Says `state` at `provider` for `op`: a lookup or a search, the only
/// steps said.
pub(crate) fn source(provider: &ProviderId, op: &str, state: SourceState) {
    let lookup = match op {
        op::LOOKUP => true,
        op::SEARCH => false,
        _ => return,
    };
    if let Some(scope) = open() {
        let request = REQUEST
            .try_with(|n| *n)
            .unwrap_or_else(|_| scope.next_request());
        let step = SourceStep {
            provider: provider.clone(),
            lookup,
            state,
            request,
        };
        scope.sink.source(scope.index, &step);
    }
}

/// Says a wait of `wait` (`None`: unknown) before the provider call in
/// progress sends, if it's long enough to notice.
pub(crate) fn waiting(wait: Option<Duration>) {
    if wait.is_some_and(|w| w < WORTH_SAYING) {
        return;
    }
    if let Some((provider, op)) = crate::observe::retrying() {
        let seconds = wait.map(|w| w.as_secs_f64());
        source(&provider, op, SourceState::Waiting { seconds });
    }
}

/// Says the ranked `candidates`, unless they're what was said last (or
/// none, when none were).
pub(crate) fn candidates(candidates: &[Candidate]) {
    let Some(scope) = open() else { return };
    let now: Vec<(Vec<WorkId>, u64)> = candidates
        .iter()
        .map(|c| (c.ids.clone(), c.assessment.confidence.to_bits()))
        .collect();
    {
        let mut said = lock(&scope.said);
        if *said == now {
            return;
        }
        *said = now;
    }
    scope.sink.candidates(scope.index, candidates);
}

/// Says the claim's verdict so far, waiting on `waiting`.
pub(crate) fn provisional(verification: &Verification, waiting: &[ProviderId]) {
    if let Some(scope) = open() {
        scope.sink.provisional(scope.index, verification, waiting);
    }
}
