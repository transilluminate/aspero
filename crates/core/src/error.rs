//! The error contract between providers, the engine and front ends.
//!
//! Variants are grouped by what the caller should *do*, not by where the
//! failure happened. Providers map their HTTP/transport failures into these;
//! the engine decides on retry, fallback or giving up from [`Error::is_retryable`]
//! and [`Error::category`]; the CLI maps [`ErrorCategory`] to exit codes.
//!
//! `Error` is `Clone` (sources are behind `Arc`) so one in-flight request's
//! result can be shared with every caller that was waiting on it.

use std::sync::Arc;
use std::time::Duration;

use jiff::Timestamp;

use crate::id::IdError;

pub type Result<T, E = Error> = std::result::Result<T, E>;

/// A boxed, shareable underlying cause.
pub type Source = Arc<dyn std::error::Error + Send + Sync>;

#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// Too many requests right now; back off and retry.
    #[error("rate limited{}", retry_hint(.retry_after.as_ref()))]
    RateLimited { retry_after: Option<Duration> },

    /// The provider's usage budget (e.g. OpenAlex daily credits) is spent.
    /// Not retryable until `resets_at`; fall back to other providers.
    #[error("usage quota exhausted{}", reset_hint(.resets_at.as_ref()))]
    QuotaExhausted { resets_at: Option<Timestamp> },

    /// One of the caller's own daily caps on the provider's spend is
    /// reached, so its paid calls stop until `resets_at`; `which` says
    /// which, and `cap` is that cap. For the allowance's cap, `used` is the
    /// day's use of the allowance as the provider reports it, counting
    /// everything using the key; for the credit's, the prepaid credit
    /// spent today through aspero here (the engines sharing a store, not
    /// other tools using the key). Free calls go on; fall back to other
    /// providers.
    #[error("{}{}", cap_reached(*.which, *.cap, *.used), reset_hint(.resets_at.as_ref()))]
    BudgetCapped {
        cap: f64,
        used: f64,
        resets_at: Option<Timestamp>,
        which: CapKind,
    },

    #[error("network error: {0}")]
    Network(#[source] Source),

    #[error("request timed out")]
    Timeout,

    #[error("server error (HTTP {status}){}", message_hint(.message.as_deref()))]
    Server {
        status: u16,
        message: Option<String>,
    },

    /// The caller asked for cached answers only, and there was none.
    #[error("offline, and not in the cache")]
    Offline,

    /// The engine's circuit breaker for this provider is open.
    #[error("provider temporarily disabled after repeated failures")]
    CircuitOpen { until: Option<Timestamp> },

    /// Credentials missing, invalid or not yet activated. Retrying won't help.
    #[error("authentication rejected{}", message_hint(.message.as_deref()))]
    AuthRejected { message: Option<String> },

    /// The addressed entity doesn't exist at this provider. Batch lookups
    /// report per-item absence in their result instead.
    #[error("not found")]
    NotFound,

    /// The provider rejected the request as malformed.
    #[error("bad request: {0}")]
    BadRequest(String),

    /// The provider doesn't offer this operation or identifier kind.
    #[error("unsupported: {0}")]
    Unsupported(&'static str),

    /// The provider can't say this query: its tree, or its date added
    /// ([`SearchQuery::since`](crate::SearchQuery::since)), or lacks a field
    /// or the sort it asks for: why, in English and as data.
    #[error("unsupported: {0}")]
    UnsupportedQuery(crate::Refusal),

    /// The response arrived but couldn't be understood.
    #[error("could not decode response: {0}")]
    Decode(#[source] Source),

    #[error(transparent)]
    InvalidId(#[from] IdError),
}

/// Which of a caller's daily caps on a provider's spend was reached
/// ([`Error::BudgetCapped`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CapKind {
    /// The cap on the provider's daily allowance (OpenAlex's free $1 a
    /// day with a key).
    Allowance,
    /// The cap on prepaid credit spent in a day, which applies once the
    /// allowance is used up.
    Credit,
}

impl CapKind {
    pub fn as_str(self) -> &'static str {
        match self {
            CapKind::Allowance => "allowance",
            CapKind::Credit => "credit",
        }
    }
}

/// What a caller should do about an error. Stable: the CLI derives exit
/// codes from it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorCategory {
    /// Transient; retrying later may succeed.
    Unavailable,
    /// Out of budget or rate; wait or use another provider.
    Throttled,
    /// Credentials need fixing.
    Auth,
    NotFound,
    /// The caller's input or request was wrong.
    Usage,
    /// The provider can't do this.
    Unsupported,
    /// The provider sent something unexpected; likely an aspero bug or an
    /// upstream API change.
    Protocol,
}

/// Exactly what went wrong, for front ends that word or localise it
/// themselves. Finer than [`ErrorCategory`]; new kinds may be added.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ErrorKind {
    RateLimited,
    /// The provider's usage budget is spent until it resets.
    BudgetSpent,
    /// The caller's daily cap on the provider's spend is reached until the
    /// budget resets.
    BudgetCapped,
    Network,
    Timeout,
    /// The provider answered with a server error.
    Server,
    /// Offline, and not in the cache.
    NotCached,
    /// Skipped after repeated failures, for a cooldown.
    CircuitOpen,
    /// The API key (or other credential) was rejected.
    KeyRejected,
    NotFound,
    BadRequest,
    Unsupported,
    /// The answer couldn't be understood.
    Decode,
    InvalidId,
}

/// `ErrorKind::ALL`: each kind once. An exhaustive match over the same
/// list makes a new kind fail to compile until it's listed.
macro_rules! listed_kinds {
    ($($kind:ident),* $(,)?) => {
        /// Every kind, for front ends to test their mappings.
        pub const ALL: &[ErrorKind] = &[$(ErrorKind::$kind),*];

        #[allow(dead_code)]
        const fn listed(&self) {
            match self {
                $(ErrorKind::$kind => {})*
            }
        }
    };
}

impl ErrorKind {
    listed_kinds!(
        RateLimited,
        BudgetSpent,
        BudgetCapped,
        Network,
        Timeout,
        Server,
        NotCached,
        CircuitOpen,
        KeyRejected,
        NotFound,
        BadRequest,
        Unsupported,
        Decode,
        InvalidId,
    );

    pub fn as_str(self) -> &'static str {
        match self {
            ErrorKind::RateLimited => "rate_limited",
            ErrorKind::BudgetSpent => "budget_spent",
            ErrorKind::BudgetCapped => "budget_capped",
            ErrorKind::Network => "network",
            ErrorKind::Timeout => "timeout",
            ErrorKind::Server => "server",
            ErrorKind::NotCached => "not_cached",
            ErrorKind::CircuitOpen => "circuit_open",
            ErrorKind::KeyRejected => "key_rejected",
            ErrorKind::NotFound => "not_found",
            ErrorKind::BadRequest => "bad_request",
            ErrorKind::Unsupported => "unsupported",
            ErrorKind::Decode => "decode",
            ErrorKind::InvalidId => "invalid_id",
        }
    }
}

impl Error {
    pub fn network(e: impl std::error::Error + Send + Sync + 'static) -> Self {
        Error::Network(Arc::new(e))
    }

    pub fn decode(e: impl std::error::Error + Send + Sync + 'static) -> Self {
        Error::Decode(Arc::new(e))
    }

    /// Whether retrying the *same* request against the *same* provider, after
    /// backoff, could plausibly succeed. A refusal (401 or 403, where no
    /// key was) isn't worth insisting on.
    pub fn is_retryable(&self) -> bool {
        match self {
            Error::RateLimited { .. } | Error::Network(_) | Error::Timeout => true,
            Error::Server { status, .. } => !matches!(status, 401 | 403),
            _ => false,
        }
    }

    /// Whether this failure counts towards opening the circuit breaker.
    /// Rate limiting is handled by backoff and does not count.
    pub fn trips_breaker(&self) -> bool {
        matches!(
            self,
            Error::Network(_) | Error::Timeout | Error::Server { .. }
        )
    }

    pub fn kind(&self) -> ErrorKind {
        match self {
            Error::RateLimited { .. } => ErrorKind::RateLimited,
            Error::QuotaExhausted { .. } => ErrorKind::BudgetSpent,
            Error::BudgetCapped { .. } => ErrorKind::BudgetCapped,
            Error::Network(_) => ErrorKind::Network,
            Error::Timeout => ErrorKind::Timeout,
            Error::Server { .. } => ErrorKind::Server,
            Error::Offline => ErrorKind::NotCached,
            Error::CircuitOpen { .. } => ErrorKind::CircuitOpen,
            Error::AuthRejected { .. } => ErrorKind::KeyRejected,
            Error::NotFound => ErrorKind::NotFound,
            Error::BadRequest(_) => ErrorKind::BadRequest,
            Error::Unsupported(_) | Error::UnsupportedQuery(_) => ErrorKind::Unsupported,
            Error::Decode(_) => ErrorKind::Decode,
            Error::InvalidId(_) => ErrorKind::InvalidId,
        }
    }

    pub fn category(&self) -> ErrorCategory {
        match self {
            Error::Network(_)
            | Error::Timeout
            | Error::Server { .. }
            | Error::CircuitOpen { .. }
            | Error::Offline => ErrorCategory::Unavailable,
            Error::RateLimited { .. }
            | Error::QuotaExhausted { .. }
            | Error::BudgetCapped { .. } => ErrorCategory::Throttled,
            Error::AuthRejected { .. } => ErrorCategory::Auth,
            Error::NotFound => ErrorCategory::NotFound,
            Error::BadRequest(_) | Error::InvalidId(_) => ErrorCategory::Usage,
            Error::Unsupported(_) | Error::UnsupportedQuery(_) => ErrorCategory::Unsupported,
            Error::Decode(_) => ErrorCategory::Protocol,
        }
    }
}

fn retry_hint(d: Option<&Duration>) -> String {
    d.map(|d| format!(" (retry after {}s)", d.as_secs()))
        .unwrap_or_default()
}

fn reset_hint(t: Option<&Timestamp>) -> String {
    t.map(|t| format!(" (resets at {t})")).unwrap_or_default()
}

/// "stopped at the daily cap of $0.5000 ($0.5012 used today)", or for
/// credit, "stopped at today's credit cap of $1.00 ($1.02 of credit spent
/// today through aspero here)".
fn cap_reached(which: CapKind, cap: f64, used: f64) -> String {
    match which {
        CapKind::Allowance => {
            format!("stopped at the daily cap of ${cap:.4} (${used:.4} used today)")
        }
        CapKind::Credit => format!(
            "stopped at today's credit cap of {} ({} of credit spent today through aspero here)",
            usd(cap),
            usd(used)
        ),
    }
}

/// Dollars to the cent, or to a hundredth of a cent where cents would
/// round it off: "$1.02", "$0.0015".
fn usd(v: f64) -> String {
    let cents = (v * 100.0).round() / 100.0;
    if (cents - v).abs() < 1e-9 {
        format!("${v:.2}")
    } else {
        format!("${v:.4}")
    }
}

fn message_hint(m: Option<&str>) -> String {
    m.map(|m| format!(": {m}")).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_limits_retry_but_do_not_trip_the_breaker() {
        let e = Error::RateLimited { retry_after: None };
        assert!(e.is_retryable());
        assert!(!e.trips_breaker());
        assert_eq!(e.category(), ErrorCategory::Throttled);
    }

    #[test]
    fn quota_and_auth_are_not_retryable() {
        assert!(!Error::QuotaExhausted { resets_at: None }.is_retryable());
        assert!(!Error::AuthRejected { message: None }.is_retryable());
    }

    #[test]
    fn a_reached_cap_throttles_without_retrying_or_tripping() {
        let e = Error::BudgetCapped {
            cap: 0.5,
            used: 0.5012,
            resets_at: Some(Timestamp::UNIX_EPOCH),
            which: CapKind::Allowance,
        };
        assert!(!e.is_retryable() && !e.trips_breaker());
        assert_eq!(e.category(), ErrorCategory::Throttled);
        assert_eq!(e.kind(), ErrorKind::BudgetCapped);
        assert_eq!(
            e.to_string(),
            "stopped at the daily cap of $0.5000 ($0.5012 used today) (resets at 1970-01-01T00:00:00Z)"
        );
    }

    #[test]
    fn a_reached_credit_cap_says_so() {
        let credit = |cap, used| Error::BudgetCapped {
            cap,
            used,
            resets_at: None,
            which: CapKind::Credit,
        };
        let e = credit(1.0, 1.02);
        assert_eq!(e.kind(), ErrorKind::BudgetCapped);
        assert_eq!(
            e.to_string(),
            "stopped at today's credit cap of $1.00 ($1.02 of credit spent today through aspero here)"
        );
        assert_eq!(
            credit(0.0, 0.0015).to_string(),
            "stopped at today's credit cap of $0.00 ($0.0015 of credit spent today through aspero here)"
        );
    }

    #[test]
    fn every_kind_is_listed_once() {
        let mut names: Vec<&str> = ErrorKind::ALL.iter().map(|k| k.as_str()).collect();
        let listed = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), listed);
    }

    #[test]
    fn server_errors_retry_and_trip() {
        let e = Error::Server {
            status: 503,
            message: Some("Service Unavailable".into()),
        };
        assert!(e.is_retryable() && e.trips_breaker());
        assert_eq!(
            e.to_string(),
            "server error (HTTP 503): Service Unavailable"
        );
    }

    #[test]
    fn errors_are_cloneable_with_sources() {
        let e = Error::network(std::io::Error::other("reset"));
        let shared = e.clone();
        assert_eq!(shared.to_string(), "network error: reset");
        assert!(std::error::Error::source(&shared).is_some());
    }
}
