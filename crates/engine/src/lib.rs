//! Routing, caching, merging and resilience over registered providers.
//!
//! The engine owns what providers deliberately don't: retries and backoff
//! ([`retry`]), request pacing and the real HTTP client ([`transport`]), and
//! choosing which provider answers what.
//!
//! - **Lookup** is interchangeable across providers: each ID goes to the
//!   providers that accept its kind, in priority order, until one finds it.
//!   A provider that doesn't know an ID or fails falls through to the next;
//!   every attempt is reported.
//! - **Search** is not interchangeable (rankings differ), so it runs against
//!   one provider: the one named, or the first capable one. Filters that
//!   provider doesn't declare are stripped and reported as ignored, never
//!   silently dropped.
//!
//! - **Resolve / verify** turn a citation claim into scored candidates and a
//!   verdict (see [`resolve`](crate::Engine::resolve)).
//!
//! - **Citation links** ([`references`](crate::Engine::references),
//!   [`analyse`](crate::Engine::analyse)): a work's references, and
//!   analyses of a set of works over them, from OpenAlex.
//!
//! - **Caching**: provider answers (records, "not found", search pages) are
//!   cached with per-kind TTLs ([`CachePolicy`]) and served stale if a
//!   provider fails; every answer says how it was [`Served`]. A call
//!   [`fresh`](CallOptions::fresh) asks past the cache and refreshes it.
//!
//! - **Sharing**: one engine serves many callers at once. Lookups already
//!   in flight are joined rather than repeated, and each caller sets its
//!   own patience with [`CallOptions`]. Providers that can't answer (a
//!   spent quota, a rejected key, repeated failures) are skipped until
//!   they can ([`Engine::unavailable`]).
//!
//! Not yet: fan-out search.

/// An enum's `ALL`: each variant once, with sample fields. An exhaustive
/// match over the same list makes a new variant fail to compile until it's
/// listed.
macro_rules! every_variant {
    ($ty:ident: $($variant:ident $({ $($field:ident: $value:expr),* })?),* $(,)?) => {
        /// Every value (with sample fields), for front ends to test their
        /// mappings.
        pub const ALL: &[$ty] = &[$($ty::$variant $({ $($field: $value),* })?),*];

        #[allow(dead_code)]
        const fn listed(&self) {
            match self {
                $($ty::$variant { .. } => {})*
            }
        }
    };
}

mod abstracts;
mod batch;
mod budget;
mod cap;
mod check;
mod cited;
mod detach;
mod editions;
mod enrich;
mod free_copy;
mod graph;
mod health;
mod identify;
mod inflight;
mod inputs;
mod keys;
mod limit;
mod lookup;
mod observe;
mod open_access;
mod options;
mod progress;
mod registry;
mod resolve;
pub mod retry;
mod rt;
mod search;
mod standard;
pub mod transport;
mod verdict;
mod versions;

pub use abstracts::{Abstract, AbstractsReport};
pub use aspero_core::matching::WorkKind;
pub use batch::{Batch, LateNotices, NOTICES_WAIT};
pub use budget::Budget;
pub use check::{
    BibliographyReport, CheckReport, CheckSummary, Checked, CheckedEntry, Finding, Severity,
    bare_doi, duplicates, findings,
};
pub use free_copy::FreeCopy;
pub use graph::{
    Analysis, AnalysisKind, Coverage, Estimate, Incomplete, IncompleteKind, LIST_PRICE, Missing,
    OddOne, OddReason, ReferencesPage, RelatedWork, RetractedReference, Section, Seed, SeedProblem,
    Stage,
};
pub use identify::{Decision, Identified, IdentifyReport, MAX_IDENTIFIERS};
#[cfg(feature = "openalex")]
pub use keys::check_openalex_key;
pub use keys::{KeyCheck, KeyStatus};
pub use registry::{Disagreement, disagreements};
pub use resolve::{Candidate, ResolveReport, Sighting, Via, compare};
/// Re-exported for credentials in provider configs.
pub use secrecy::SecretString;
#[cfg(feature = "crossref")]
pub use standard::CrossrefConfig;
#[cfg(feature = "datacite")]
pub use standard::DataciteConfig;
#[cfg(feature = "doi")]
pub use standard::DoiConfig;
#[cfg(feature = "europepmc")]
pub use standard::EuropePmcConfig;
#[cfg(feature = "openalex")]
pub use standard::OpenAlexConfig;
#[cfg(feature = "openlibrary")]
pub use standard::OpenLibraryConfig;
pub use standard::{
    DEFAULT_OPENALEX_CREDIT_CAP_USD, SOURCES, SourcesError, StandardConfig, source_name, standard,
};
pub use verdict::{CitedField, Difference, Reason, Verdict, Verification, describe_notice};
pub use versions::VersionsReport;

use std::sync::Arc;
use std::time::Duration;

use aspero_core::{
    Error, ErrorCategory, ErrorKind, Provider, ProviderId, Refusal, ResiliencePolicy, Response,
    SourceRecord, Usage,
};
pub use aspero_store::{
    Cache, Direction, Edges, MemoryCache, Pacing, PrepaidDay, PrepaidDays, Stats as CacheStats,
    StoreError, megabytes,
};
/// SQLite, natively only: a browser build runs with no cache or tape.
#[cfg(not(target_arch = "wasm32"))]
pub use aspero_store::{SqliteCache, SqliteTape};
pub use inputs::{Extras, InputLookup, InputsReport, Looked};
use jiff::Timestamp;
pub use lookup::{Attempt, LookupReport, LookupResult, Outcome};
pub use observe::{CallId, EVENTS_VERSION};
pub use open_access::{OpenAccessReport, WorkOpenAccess};
pub use options::CallOptions;
pub use progress::{Progress, SourceState, SourceStep};
pub use search::SearchReport;
#[cfg(not(target_arch = "wasm32"))]
pub use transport::{HttpTape, TapeMode};

use crate::budget::Budgets;
use crate::health::Health;
use crate::inflight::InFlight;
use crate::retry::{Jitter, random_jitter, with_retries};

/// Results per provider search when resolving, verifying or checking, unless
/// the caller asks for another number.
pub const SEARCH_LIMIT: u32 = 5;

/// A clock, injectable so cache expiry is testable.
pub type Clock = fn() -> Timestamp;

/// How long cached answers are trusted (DESIGN "Storage"). Past these, a
/// provider is asked again; if it then fails, the old answer is served as
/// stale. Provider failures and verdicts are never cached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct CachePolicy {
    pub records: Duration,
    /// "Not found" answers: short, since works get registered.
    pub misses: Duration,
    pub searches: Duration,
    /// The works a work cites: they change only when the source corrects
    /// them.
    pub references: Duration,
    /// Pages of the works citing a work, which grow.
    pub cited_by: Duration,
}

impl CachePolicy {
    /// Found records trusted for `found` days and "not found" answers for
    /// `not_found` days (0: ask every time), the rest as by default.
    pub fn from_days(found: u32, not_found: u32) -> Self {
        let days = |n: u32| Duration::from_secs(u64::from(n) * 86_400);
        CachePolicy {
            records: days(found),
            misses: days(not_found),
            ..CachePolicy::default()
        }
    }
}

impl Default for CachePolicy {
    fn default() -> Self {
        const DAY: u64 = 86_400;
        CachePolicy {
            records: Duration::from_secs(7 * DAY),
            misses: Duration::from_secs(DAY),
            searches: Duration::from_secs(DAY),
            references: Duration::from_secs(30 * DAY),
            cited_by: Duration::from_secs(DAY),
        }
    }
}

/// Where an answer came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Served {
    Live,
    /// A cached answer within its TTL.
    Cache,
    /// A cached answer served because the provider failed: expired, or,
    /// for a call [`fresh`](CallOptions::fresh), of any age.
    Stale,
}

impl Served {
    every_variant!(Served: Live, Cache, Stale);

    pub fn as_str(self) -> &'static str {
        match self {
            Served::Live => "live",
            Served::Cache => "cache",
            Served::Stale => "stale",
        }
    }
}

/// Cheap to clone: clones, and views made with
/// [`with_options`](Engine::with_options), share the cache, providers'
/// pacing and requests in flight. Hold one per process.
#[derive(Clone)]
pub struct Engine {
    /// In priority order.
    entries: Vec<Entry>,
    /// Asked only for a work's free copy ([`Engine::free_copy`]), never in
    /// the lookup chain (PMC's open data).
    free_copies: Option<Entry>,
    jitter: Jitter,
    cache: Option<Arc<dyn Cache>>,
    cache_policy: CachePolicy,
    clock: Clock,
    options: CallOptions,
    inflight: Arc<InFlight>,
    health: Arc<Health>,
    budgets: Arc<Budgets>,
    /// Daily caps on providers' spend (see [`cap`]).
    caps: Arc<Vec<(ProviderId, f64)>>,
    /// Daily caps on providers' prepaid credit spend (see [`cap`]).
    credit_caps: Arc<Vec<(ProviderId, f64)>>,
    /// Providers turned off: named in a search, they say so.
    disabled: Arc<Vec<ProviderId>>,
    /// One free budget refresh at a time, for the caps.
    refreshing: Arc<tokio::sync::Mutex<()>>,
    /// When a refresh last failed to say the day's use.
    refreshed: Arc<std::sync::Mutex<Option<rt::Instant>>>,
    /// Providers' requests go through an HTTP tape: identifiers are looked
    /// up one per request (see [`EngineBuilder::taped`]).
    taped: bool,
    /// Paid calls finishing after their callers stopped waiting.
    background: Arc<detach::Background>,
}

#[derive(Clone)]
struct Entry {
    provider: Arc<dyn Provider>,
    policy: ResiliencePolicy,
}

pub struct EngineBuilder {
    entries: Vec<(i32, Entry)>,
    free_copies: Option<Entry>,
    jitter: Jitter,
    cache: Option<Arc<dyn Cache>>,
    cache_policy: CachePolicy,
    clock: Clock,
    caps: Vec<(ProviderId, f64)>,
    credit_caps: Vec<(ProviderId, f64)>,
    prepaid_days: Option<Arc<dyn PrepaidDays>>,
    disabled: Vec<ProviderId>,
    taped: bool,
}

impl EngineBuilder {
    /// Registers a provider. Lower `priority` is tried first; ties keep
    /// registration order.
    pub fn provider(
        mut self,
        provider: Arc<dyn Provider>,
        policy: ResiliencePolicy,
        priority: i32,
    ) -> Self {
        self.entries.push((priority, Entry { provider, policy }));
        self
    }

    /// Registers the provider asked for works' fetchable free copies
    /// ([`Engine::free_copy`]) and nothing else: it never takes part in
    /// lookups, verifies or searches. One at most; a second replaces it.
    pub fn free_copies(mut self, provider: Arc<dyn Provider>, policy: ResiliencePolicy) -> Self {
        self.free_copies = Some(Entry { provider, policy });
        self
    }

    /// Replaces the backoff jitter source (for deterministic tests).
    pub fn jitter(mut self, jitter: Jitter) -> Self {
        self.jitter = jitter;
        self
    }

    /// Caches provider answers (and serves them stale if a provider fails).
    pub fn cache(mut self, cache: Arc<dyn Cache>) -> Self {
        self.cache = Some(cache);
        self
    }

    pub fn cache_policy(mut self, policy: CachePolicy) -> Self {
        self.cache_policy = policy;
        self
    }

    /// Replaces the clock (for deterministic cache-expiry tests).
    pub fn clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    /// Names a provider turned off (and so not registered): a search
    /// naming it fails with [`EngineError::Disabled`] rather than as
    /// unknown.
    pub fn disabled(mut self, provider: ProviderId) -> Self {
        if !self.disabled.contains(&provider) {
            self.disabled.push(provider);
        }
        self
    }

    /// Stops `provider`'s paid calls once its day's use, as it reports it
    /// (`limit − remaining`), reaches `usd`, until its budget resets; free
    /// calls go on. See [`Error::BudgetCapped`].
    pub fn daily_cap(mut self, provider: ProviderId, usd: f64) -> Self {
        self.caps.retain(|(p, _)| *p != provider);
        self.caps.push((provider, usd));
        self
    }

    /// Once `provider`'s daily allowance is used up (by anything using the
    /// key), lets its paid calls go on, spending prepaid credit, only while
    /// the credit spent here today ([`Budget::credit_spent_today_here`]:
    /// through this engine and any other sharing its
    /// [`prepaid_days`](Self::prepaid_days), not other tools using the
    /// key) is under `usd` (0: never spend credit); until then,
    /// [`daily_cap`](Self::daily_cap) still applies. Without one, a
    /// used-up allowance is held to the allowance's cap, as before. See
    /// `cap` and [`Error::BudgetCapped`].
    pub fn daily_credit_cap(mut self, provider: ProviderId, usd: f64) -> Self {
        self.credit_caps.retain(|(p, _)| *p != provider);
        self.credit_caps.push((provider, usd));
        self
    }

    /// Where each day's prepaid balances are kept, to tell the credit
    /// spent today ([`Budget::prepaid_spent_today`]) the same in every
    /// process sharing it, and across restarts; usually the cache file.
    /// The credit charged to these processes' own calls is kept there too
    /// ([`Budget::credit_spent_today_here`]), so they share one credit
    /// cap's count. Without one, each engine keeps its own.
    pub fn prepaid_days(mut self, days: Arc<dyn PrepaidDays>) -> Self {
        self.prepaid_days = Some(days);
        self
    }

    /// Says every provider's requests go through an HTTP tape
    /// ([`TapeClient`](transport::TapeClient)), so identifiers are looked
    /// up one per request: each ID's answer, found or not, is then an
    /// entry of its own, which replays however later batches are made up.
    /// A batch the tape holds whole (recorded before) still replays as one.
    /// Answers are the same either way; only the requests differ.
    pub fn taped(mut self, taped: bool) -> Self {
        self.taped = taped;
        self
    }

    pub fn build(mut self) -> Engine {
        self.entries.sort_by_key(|(priority, _)| *priority);
        Engine {
            entries: self.entries.into_iter().map(|(_, e)| e).collect(),
            free_copies: self.free_copies,
            jitter: self.jitter,
            cache: self.cache,
            cache_policy: self.cache_policy,
            clock: self.clock,
            options: CallOptions::default(),
            inflight: Arc::default(),
            health: Arc::default(),
            budgets: Arc::new(Budgets::new(self.prepaid_days)),
            caps: Arc::new(self.caps),
            credit_caps: Arc::new(self.credit_caps),
            disabled: Arc::new(self.disabled),
            refreshing: Arc::default(),
            refreshed: Arc::default(),
            taped: self.taped,
            background: Arc::default(),
        }
    }
}

#[derive(Debug, Clone, thiserror::Error)]
#[non_exhaustive]
pub enum EngineError {
    #[error("no enabled provider is named {0:?}")]
    UnknownProvider(String),
    /// A provider the caller turned off ([`StandardConfig::disable`]).
    #[error("{} is turned off", source_name(.0.as_str()))]
    Disabled(ProviderId),
    #[error("no enabled provider supports {0}")]
    NoCapableProvider(&'static str),
    /// A search with no keywords, no author, title or container, and no
    /// provider parameters.
    #[error("nothing to search for: give keywords, or an author, title or container")]
    NothingToSearch,
    /// A query tree given with keywords or fields, or with a leaf that
    /// can't be valid (an author id that's neither an ORCID nor an OpenAlex
    /// id, an unknown language code, …). The reason is in English, and as
    /// data for a wildcard inside a word
    /// ([`RefusalReason::WildcardInside`](aspero_core::RefusalReason::WildcardInside)).
    #[error("{0}")]
    InvalidQuery(Refusal),
    /// A relation's work couldn't be found where the search needs it (an
    /// OpenAlex work id).
    #[error("can't search by citations of {id}: {reason}")]
    Unresolved {
        id: String,
        reason: String,
        kind: ErrorKind,
        /// The provider whose failure left it unresolved, if one did.
        provider: Option<ProviderId>,
        /// That provider's error (`kind` is its kind), boxed to keep the
        /// enum small.
        #[source]
        error: Option<Box<Error>>,
    },
    #[error("{provider}: {error}")]
    Provider {
        provider: ProviderId,
        #[source]
        error: Error,
    },
}

impl EngineError {
    pub fn category(&self) -> ErrorCategory {
        match self {
            EngineError::UnknownProvider(_)
            | EngineError::NothingToSearch
            | EngineError::InvalidQuery(_) => ErrorCategory::Usage,
            EngineError::Disabled(_) | EngineError::NoCapableProvider(_) => {
                ErrorCategory::Unsupported
            }
            EngineError::Unresolved { kind, .. } => match kind {
                ErrorKind::NotFound => ErrorCategory::NotFound,
                ErrorKind::BadRequest | ErrorKind::InvalidId => ErrorCategory::Usage,
                ErrorKind::Unsupported => ErrorCategory::Unsupported,
                ErrorKind::RateLimited | ErrorKind::BudgetSpent | ErrorKind::BudgetCapped => {
                    ErrorCategory::Throttled
                }
                ErrorKind::KeyRejected => ErrorCategory::Auth,
                ErrorKind::Decode => ErrorCategory::Protocol,
                _ => ErrorCategory::Unavailable,
            },
            EngineError::Provider { error, .. } => error.category(),
        }
    }

    pub fn kind(&self) -> ErrorKind {
        match self {
            EngineError::UnknownProvider(_)
            | EngineError::NothingToSearch
            | EngineError::InvalidQuery(_) => ErrorKind::BadRequest,
            EngineError::Disabled(_) | EngineError::NoCapableProvider(_) => ErrorKind::Unsupported,
            EngineError::Unresolved { kind, .. } => *kind,
            EngineError::Provider { error, .. } => error.kind(),
        }
    }
}

impl Engine {
    pub fn builder() -> EngineBuilder {
        EngineBuilder {
            entries: Vec::new(),
            free_copies: None,
            jitter: random_jitter,
            cache: None,
            cache_policy: CachePolicy::default(),
            clock: Timestamp::now,
            caps: Vec::new(),
            credit_caps: Vec::new(),
            prepaid_days: None,
            disabled: Vec::new(),
            taped: false,
        }
    }

    /// This engine for a caller with different patience; it shares
    /// everything else.
    pub fn with_options(&self, options: CallOptions) -> Engine {
        Engine {
            options,
            ..self.clone()
        }
    }

    pub fn options(&self) -> CallOptions {
        self.options
    }

    /// Providers refusing calls now, and why: a spent quota (until it
    /// resets; lookups that cost nothing are still tried, unless one was
    /// refused for it too), rejected credentials, or an open circuit
    /// breaker.
    pub fn unavailable(&self) -> Vec<(ProviderId, Error)> {
        self.health.unavailable((self.clock)())
    }

    /// Each provider's budget as its last response reported it: what's
    /// left without spending any. Only providers with budgets (OpenAlex)
    /// report one, and only once called.
    pub fn budgets(&self) -> Vec<(ProviderId, Budget)> {
        self.budgets.all()
    }

    /// Runs one provider operation, `what` it asks (the `op` of its
    /// requests' events), with retries, unless the provider is refusing
    /// calls (a `free` one goes on past a spent quota), and remembers how it
    /// went.
    async fn call<T, F, Fut>(
        &self,
        entry: &Entry,
        what: &'static str,
        free: bool,
        mut op: F,
    ) -> Result<Response<T>, Error>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<Response<T>, Error>>,
    {
        let provider = entry.provider.id();
        let pass = self.health.admit(&provider, (self.clock)(), free)?;
        let policy = self.options.apply(&entry.policy);
        let (result, fair) = observe::requesting(&provider, what, |scope| async move {
            let result = with_retries(&policy, self.jitter, || {
                scope.next();
                op()
            })
            .await;
            let late = matches!(result, Err(Error::Timeout));
            (result, !late || scope.kept_waiting())
        })
        .await;
        let now = (self.clock)();
        pass.record(&entry.policy, result.as_ref().err(), fair, now);
        let usage = result.as_ref().ok().and_then(|r| r.usage.as_ref());
        self.budgets
            .note(&provider, usage, result.as_ref().err(), now);
        result
    }

    /// Whether a cached answer may be served as current: stored within
    /// `ttl`, and not by a call past the cache ([`CallOptions::fresh`]).
    pub(crate) fn current<T>(&self, entry: &aspero_store::Entry<T>, ttl: Duration) -> bool {
        self.options.reads_cache() && entry.is_fresh((self.clock)(), ttl)
    }

    /// Providers turned off, never asked.
    pub fn disabled(&self) -> &[ProviderId] {
        &self.disabled
    }

    /// Registered providers, in priority order.
    pub fn providers(&self) -> impl Iterator<Item = &Arc<dyn Provider>> {
        self.entries.iter().map(|e| &e.provider)
    }

    /// The provider asked for works' free copies, if any
    /// ([`EngineBuilder::free_copies`]).
    pub fn free_copy_source(&self) -> Option<&Arc<dyn Provider>> {
        self.free_copies.as_ref().map(|e| &e.provider)
    }
}

impl Candidate {
    /// Its best record with every identifier and notice the merged records
    /// gave.
    pub fn merged_record(&self) -> SourceRecord {
        let mut record = self.record.clone();
        record.ids.clone_from(&self.ids);
        record.work.notices.clone_from(&self.notices);
        record
    }
}

/// Locks `mutex`, poisoned or not: the maps behind the engine's locks stay
/// consistent if a holder panics, and a second panic (in a `Drop`) would abort.
pub(crate) fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Adds `error` to `errors` unless one alike (the same words, which name
/// the provider) is there.
pub(crate) fn push_new(errors: &mut Vec<EngineError>, error: EngineError) {
    let words = error.to_string();
    if !errors.iter().any(|e| e.to_string() == words) {
        errors.push(error);
    }
}

/// Adds `usage` to a per-provider total.
pub fn add_usage(totals: &mut Vec<(ProviderId, Usage)>, provider: &ProviderId, usage: Usage) {
    match totals.iter_mut().find(|(p, _)| p == provider) {
        Some((_, total)) => *total = total.then(usage),
        None => totals.push((provider.clone(), usage)),
    }
}
