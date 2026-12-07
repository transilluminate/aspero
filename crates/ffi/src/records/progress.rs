//! Progress while a citation is verified: what was read, each source as
//! it's asked, held back, answered or failed, and the candidates so far
//! ([`VerifyProgress`](crate::VerifyProgress)).

use std::sync::Arc;

use aspero_engine as engine;
use aspero_json::InputClaim;

use super::{Candidate, Claim, Failure, Verification, count};
use crate::VerifyProgress;

/// One step at one source, for one claim.
#[derive(Debug, Clone, uniffi::Record)]
pub struct SourceStep {
    /// The source: the same ids as `ProviderUsage.provider` and
    /// `Config.disabledSources`.
    pub provider: String,
    /// An identifier lookup, else a search.
    pub lookup: bool,
    pub state: SourceState,
    /// Which request this step is of, from 1, unique within the claim's
    /// verify: the same on every step of one request, from its `asked`
    /// through any `waiting` to its `answered` or `failed`, so each can
    /// be paired with its answer when a source is asked more than once.
    /// A cached answer, fresh or served because the source failed, has a
    /// number of its own. A request that waited on another call's asking
    /// the same, which gave it up, is asked again under its number. One
    /// still out when the claim's result comes says nothing more.
    #[uniffi(default = 0)]
    pub request: u32,
}

/// What a source is doing.
#[derive(Debug, Clone, uniffi::Enum)]
pub enum SourceState {
    /// Sent: a lookup of the claim's identifiers, or a search.
    Asked,
    /// Held back before it's sent or sent again: pacing, a 429's backoff,
    /// a retry's delay. `seconds` is how long, `nil` until a request in
    /// flight there finishes.
    Waiting { seconds: Option<f64> },
    /// Answered, with `works` found. A fresh cached answer comes with no
    /// `asked` before it; an older one served because the source failed
    /// comes after the `failed`.
    Answered { works: u32, cached: bool },
    /// Failed: the record `Verification.errors` holds.
    Failed { failure: Failure },
}

impl From<&engine::SourceStep> for SourceStep {
    fn from(step: &engine::SourceStep) -> Self {
        let state = match &step.state {
            engine::SourceState::Waiting { seconds } => SourceState::Waiting { seconds: *seconds },
            engine::SourceState::Answered { works, cached } => SourceState::Answered {
                works: count(*works),
                cached: *cached,
            },
            engine::SourceState::Failed(error) => SourceState::Failed {
                failure: Failure::from(&engine::EngineError::Provider {
                    provider: step.provider.clone(),
                    error: error.clone(),
                }),
            },
            // Asked, and any step added later: said as asked.
            _ => SourceState::Asked,
        };
        SourceStep {
            provider: step.provider.to_string(),
            lookup: step.lookup,
            state,
            request: step.request,
        }
    }
}

/// The engine's progress passed on to the app's, each claim by its
/// position in the call's claims.
pub(crate) struct Relay {
    pub(crate) to: Arc<dyn VerifyProgress>,
    /// The call's position of each claim the engine verifies.
    pub(crate) positions: Vec<usize>,
    /// The call's claims and whether it wants every field, for a
    /// provisional verification.
    pub(crate) claims: Arc<Vec<InputClaim>>,
    pub(crate) full: bool,
}

impl Relay {
    /// Says what was read of the claim at `index`.
    pub(crate) fn read(&self, index: usize, claim: &InputClaim) {
        if let Ok(read) = &claim.claim {
            let read = Claim::read(&read.as_read(), super::verify::key(claim));
            self.to.on_read(count(index), read);
        }
    }
}

impl engine::Progress for Relay {
    fn source(&self, index: usize, step: &engine::SourceStep) {
        self.to
            .on_source(count(self.positions[index]), SourceStep::from(step));
    }

    fn candidates(&self, index: usize, candidates: &[engine::Candidate]) {
        let candidates = candidates.iter().map(Candidate::from).collect();
        self.to
            .on_candidates(count(self.positions[index]), candidates);
    }

    fn provisional(
        &self,
        index: usize,
        verification: &engine::Verification,
        waiting: &[aspero_core::ProviderId],
    ) {
        let i = self.positions[index];
        let verification = Verification::new(i, &self.claims[i], verification, self.full);
        let waiting = waiting.iter().map(ToString::to_string).collect();
        self.to.on_provisional(count(i), verification, waiting);
    }
}
