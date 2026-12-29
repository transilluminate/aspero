//! What the engine remembers about each provider between calls, so a
//! long-lived engine stops asking providers that can't answer:
//!
//! - a spent quota, until it resets: paid calls at once, free ones (single
//!   lookups at OpenAlex) once one of those is refused for it too;
//! - rejected credentials, for the engine's life (new credentials mean a
//!   new engine);
//! - a circuit breaker: after `breaker_threshold` consecutive failing
//!   calls the provider is skipped for `breaker_cooldown`, then one probe
//!   call decides whether to close it again or wait another cooldown.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::rt::Instant;
use aspero_core::{Error, ProviderId, ResiliencePolicy};
use jiff::Timestamp;

use crate::lock;

/// How long to wait out a spent quota whose reset time is unknown.
const UNKNOWN_RESET: Duration = Duration::from_secs(3600);

/// The least a spent quota is waited out: its reset may pass while the
/// answer that gave it is read.
const SHORTEST_WAIT: Duration = Duration::from_secs(1);

/// Stands in for a cooldown too long to add to an `Instant`: about 30 years.
const FAR_FUTURE: Duration = Duration::from_hours(30 * 365 * 24);

#[derive(Default)]
pub(crate) struct Health {
    providers: Mutex<HashMap<ProviderId, State>>,
}

#[derive(Default)]
struct State {
    /// Consecutive calls that failed in a way that trips the breaker.
    failures: u32,
    open_until: Option<Until>,
    probing: bool,
    /// Refusing calls: the error to answer with, and until when (`None`:
    /// for good).
    blocked: Option<(Error, Option<Until>)>,
    /// Blocked, free calls are refused too: one was, for the same quota.
    free_refused: bool,
}

/// A time to wait for, by both clocks: over once either says so. The
/// monotonic one stands still while a Mac sleeps, so by it alone a reset
/// at midnight would come as many hours late as the lid was closed; the
/// wall clock can be set back.
#[derive(Clone, Copy)]
struct Until {
    at: Instant,
    wall: Timestamp,
}

impl Until {
    /// `wait` from now (`at` and `now`); `None` when that's too far off to
    /// represent.
    fn after(at: Instant, now: Timestamp, wait: Duration) -> Option<Until> {
        Some(Until {
            at: at.checked_add(wait)?,
            wall: wall(now, wait),
        })
    }

    /// How long is left; `None` once it's over.
    fn left(self, at: Instant, now: Timestamp) -> Option<Duration> {
        let by_wall = Duration::try_from(self.wall.duration_since(now)).unwrap_or_default();
        let left = self.at.saturating_duration_since(at).min(by_wall);
        (!left.is_zero()).then_some(left)
    }
}

/// Permission for one call; report how it went with [`Pass::record`].
pub(crate) struct Pass {
    health: Arc<Health>,
    provider: ProviderId,
    probe: bool,
    /// The call costs nothing.
    free: bool,
    recorded: bool,
}

impl Health {
    /// Whether `provider` may be called now, or the error to answer with. A
    /// `free` call may be while a quota is spent, until one is refused.
    pub(crate) fn admit(
        self: &Arc<Self>,
        provider: &ProviderId,
        now: Timestamp,
        free: bool,
    ) -> Result<Pass, Error> {
        let mut providers = lock(&self.providers);
        let state = providers.entry(provider.clone()).or_default();
        let at = Instant::now();
        if let Some((error, until)) = &state.blocked {
            match until {
                Some(until) if until.left(at, now).is_none() => state.blocked = None,
                _ if free && state.free_goes_on() => {}
                _ => return Err(error.clone()),
            }
        }
        let mut probe = false;
        if let Some(until) = state.open_until {
            let left = until.left(at, now);
            if left.is_some() || state.probing {
                return Err(Error::CircuitOpen {
                    until: Some(wall(now, left.unwrap_or_default())),
                });
            }
            state.probing = true;
            probe = true;
        }
        drop(providers);
        Ok(Pass {
            health: self.clone(),
            provider: provider.clone(),
            probe,
            free,
            recorded: false,
        })
    }

    /// Whether `provider`'s quota is spent, and its free calls still go on.
    pub(crate) fn only_free(&self, provider: &ProviderId, now: Timestamp) -> bool {
        let at = Instant::now();
        lock(&self.providers).get(provider).is_some_and(|state| {
            let until = state.blocked.as_ref().and_then(|(_, until)| *until);
            state.free_goes_on() && until.is_none_or(|u| u.left(at, now).is_some())
        })
    }

    /// Providers refusing calls now, and why: a spent quota (free calls may
    /// still go on) whose reset the provider didn't say gives when it will
    /// be tried again.
    pub(crate) fn unavailable(&self, now: Timestamp) -> Vec<(ProviderId, Error)> {
        let providers = lock(&self.providers);
        let at = Instant::now();
        let mut out: Vec<(ProviderId, Error)> = providers
            .iter()
            .filter_map(|(p, s)| {
                if let Some((error, until)) = &s.blocked {
                    let left = until.map(|u| u.left(at, now));
                    let error = match (error, left) {
                        (Error::QuotaExhausted { resets_at: None }, Some(Some(left))) => {
                            Some(Error::QuotaExhausted {
                                resets_at: Some(wall(now, left)),
                            })
                        }
                        (_, Some(None)) => None,
                        _ => Some(error.clone()),
                    };
                    if let Some(error) = error {
                        return Some((p.clone(), error));
                    }
                }
                let left = s.open_until?.left(at, now)?;
                let until = Some(wall(now, left));
                Some((p.clone(), Error::CircuitOpen { until }))
            })
            .collect();
        drop(providers);
        out.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
        out
    }
}

impl State {
    /// Whether its quota is spent, and no free call was refused for it.
    fn free_goes_on(&self) -> bool {
        matches!(self.blocked, Some((Error::QuotaExhausted { .. }, _))) && !self.free_refused
    }
}

impl Pass {
    /// Records the call's outcome under `policy`'s breaker settings. An
    /// error that isn't the provider's doing (not `fair` to count: time ran
    /// out in a queue here) says nothing about it either way.
    pub(crate) fn record(
        mut self,
        policy: &ResiliencePolicy,
        error: Option<&Error>,
        fair: bool,
        now: Timestamp,
    ) {
        self.recorded = true;
        let mut providers = lock(&self.health.providers);
        let state = providers.entry(self.provider.clone()).or_default();
        if self.probe {
            state.probing = false;
        }
        let at = Instant::now();
        match error {
            Some(e @ Error::AuthRejected { .. }) => state.blocked = Some((e.clone(), None)),
            Some(e @ Error::QuotaExhausted { resets_at }) => {
                let wait = resets_at.map_or(UNKNOWN_RESET, |r| {
                    Duration::try_from(r.duration_since(now))
                        .unwrap_or_default()
                        .max(SHORTEST_WAIT)
                });
                // Refused a free call, the provider refuses them all; a paid
                // one refused beside it doesn't unsay that.
                let known = state.blocked.is_some() && state.free_refused;
                state.free_refused = self.free || known;
                // A reset too far off to represent blocks for good.
                state.blocked = Some((e.clone(), Until::after(at, now, wait)));
            }
            Some(e) if e.trips_breaker() && !fair => {}
            Some(e) if e.trips_breaker() => {
                state.failures += 1;
                if self.probe || state.failures >= policy.breaker_threshold {
                    state.open_until = Until::after(at, now, policy.breaker_cooldown)
                        .or_else(|| Until::after(at, now, FAR_FUTURE));
                }
            }
            // Answered, even if not as hoped: the provider is up.
            _ => {
                state.failures = 0;
                state.open_until = None;
            }
        }
    }
}

impl Drop for Pass {
    /// A probe abandoned before it finished (its caller cancelled) frees
    /// the way for another.
    fn drop(&mut self) {
        if self.probe && !self.recorded {
            let mut providers = lock(&self.health.providers);
            if let Some(state) = providers.get_mut(&self.provider) {
                state.probing = false;
            }
        }
    }
}

/// Wall-clock time `after` from `now`.
fn wall(now: Timestamp, after: Duration) -> Timestamp {
    jiff::SignedDuration::try_from(after)
        .ok()
        .map_or(Timestamp::MAX, |d| {
            now.checked_add(d).unwrap_or(Timestamp::MAX)
        })
}
