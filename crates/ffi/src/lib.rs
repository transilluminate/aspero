//! aspero for apps, through UniFFI: an [`Aspero`] handle whose calls
//! return typed records ([`records`]), with the reasons and failures as
//! data so the app can word and localise them.
//!
//! The app passes everything in ([`Config`]): nothing is read from the
//! environment, so the app keeps keys where it likes (the Keychain). Calls
//! run on the handle's own runtime, so they can be awaited from any
//! executor. To cancel one, pass a [`CallToken`] and cancel it: UniFFI's
//! Swift bindings don't pass a `Task`'s cancellation to Rust, so the app
//! calls `cancel()` from `withTaskCancellationHandler`. Hold one handle for
//! the app's life: calls through it share the cache, pacing and requests
//! in flight.

use std::sync::Arc;

use aspero_engine::{CallId, Engine, SecretString, SqliteCache, StandardConfig, standard};
use tokio::sync::watch;
use tokio::task::JoinHandle;

mod calls;
mod config;
#[cfg(feature = "mcp")]
pub mod mcp;
mod notices;
pub mod records;
mod system_log;

pub use config::{Config, Patience};
pub use system_log::{LogLevel, enable_system_log};

use records::Verification;

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum AsperoError {
    #[error("could not set up: {0}")]
    Setup(String),
    /// Its [`CallToken`] was cancelled.
    #[error("cancelled")]
    Cancelled,
    /// A bug: the call panicked or its task was lost.
    #[error("internal error: {0}")]
    Internal(String),
    /// The cache file couldn't be read or written.
    #[error("cache error: {0}")]
    Cache(String),
}

/// Receives each verification as it finishes, then its best match's
/// notices, asked for together once every claim is verified.
#[uniffi::export(with_foreign)]
pub trait VerifyListener: Send + Sync {
    /// One result; its `index` says which claim.
    fn on_result(&self, result: Verification);
    /// The best match's notices for the claim at `index`, at most once,
    /// after its `on_result` and before `verify_each` returns; only where
    /// any of these changed. `notices` is the work's complete set
    /// (retractions, corrections, concerns, newer versions), and `errors`
    /// every source that failed for the claim, once each, those that
    /// failed asking for notices too: both replace what `on_result` gave.
    /// The verdict, reason and best match never change. Asked for in
    /// chunks while the other claims are verified, and waited for at most
    /// 10 s once all are: a claim still waiting then has what arrived, and
    /// names the sources still out for it as timed out. Cancelled, no more are begun, though one being
    /// made as the call throws may still arrive, as may an `on_result`.
    /// `ids` and `openAccess` replace the best match's too: with the PMID
    /// and PMCID Europe PMC's record gives, asked for the notices, and its
    /// open access where the work had none.
    fn on_notices(
        &self,
        index: u32,
        notices: Vec<records::Notice>,
        ids: Vec<String>,
        open_access: Option<records::OpenAccess>,
        errors: Vec<records::Failure>,
    );
}

/// Follows each claim while it's verified, for showing the work as it
/// goes. Every call for a claim comes before its result. Called on
/// aspero's threads while it works: return quickly.
#[uniffi::export(with_foreign)]
pub trait VerifyProgress: Send + Sync {
    /// What was read of the claim at `index`, once, before any source is
    /// asked about it. Not for an invalid claim.
    fn on_read(&self, index: u32, read: records::Claim);
    /// A source asked, held back, answered or failed for the claim at
    /// `index`.
    fn on_source(&self, index: u32, step: records::SourceStep);
    /// Every candidate so far for the claim at `index`, most confident
    /// first, after each answer that changes them.
    fn on_candidates(&self, index: u32, candidates: Vec<records::Candidate>);
    /// The claim at `index`'s verdict so far, at most once: when every
    /// source searched but those `waiting` (their ids, as
    /// `SourceStep.provider`) has answered and the search goes on, the
    /// `Verification` it would get if they never answered. Its result
    /// still follows, always, the same or not: only that settles it. Not
    /// for a claim settled before its searches end (an identifier's lookup,
    /// a work two sources have seen), nor where one source alone searches.
    fn on_provisional(&self, index: u32, verification: records::Verification, waiting: Vec<String>);
}

/// Cancels the calls it's passed. One token may cancel several calls; a
/// call given a token already cancelled ends at once. Cancelled calls stop
/// their requests and throw [`AsperoError::Cancelled`].
///
/// Its [`id`](Self::id) is the id of the engine call it's passed, which
/// that call's diagnostics events carry as `call` (DESIGN "Diagnostics
/// events"). A call verifying more than one claim gives each claim's call
/// an id of its own, with the token's as its `parent`. Several calls given
/// one token share its id.
#[derive(uniffi::Object)]
pub struct CallToken {
    cancelled: watch::Sender<bool>,
    call: CallId,
}

#[uniffi::export]
impl CallToken {
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(CallToken {
            cancelled: watch::Sender::new(false),
            call: CallId::new(),
        })
    }

    /// The id its call's diagnostics events carry as `call`: unique within
    /// the process, from the counter every engine call's id comes from.
    pub fn id(&self) -> u64 {
        self.call.get()
    }

    pub fn cancel(&self) {
        self.cancelled.send_replace(true);
    }

    pub fn is_cancelled(&self) -> bool {
        *self.cancelled.borrow()
    }
}

impl CallToken {
    async fn cancelled(&self) {
        let _ = self.cancelled.subscribe().wait_for(|c| *c).await;
    }
}

#[derive(uniffi::Object)]
pub struct Aspero {
    engine: Engine,
    runtime: OwnRuntime,
    cache: Option<Arc<SqliteCache>>,
    mailto: Option<String>,
}

#[uniffi::export]
impl Aspero {
    #[uniffi::constructor]
    pub fn new(config: Config) -> Result<Arc<Self>, AsperoError> {
        let setup = |e: String| AsperoError::Setup(e);
        let cache_policy = config.cache_policy();
        let max_bytes = match config.cache_max_mb {
            Some(0) => return Err(setup("the cache's size limit must be at least 1 MB".into())),
            mb => mb.map(aspero_engine::megabytes),
        };
        let cache = match &config.cache_dir {
            Some(dir) => {
                let path = std::path::Path::new(dir).join("cache.sqlite");
                let cache = SqliteCache::open(&path).map_err(|e| setup(e.to_string()))?;
                cache
                    .set_max_bytes(max_bytes)
                    .map_err(|e| setup(e.to_string()))?;
                Some(Arc::new(cache))
            }
            None => None,
        };
        let mailto = config.mailto.filter(|m| !m.trim().is_empty());
        let key = config.openalex_key.filter(|k| !k.trim().is_empty());
        let mut standard_config = StandardConfig::all(key.map(SecretString::from));
        if let Some(cap) = config.openalex_daily_cap_usd
            && !(cap.is_finite() && cap >= 0.0)
        {
            return Err(setup(format!(
                "the OpenAlex daily cap must be zero or more US dollars, not {cap}"
            )));
        }
        if let Some(cap) = config.openalex_daily_credit_cap_usd
            && !(cap.is_finite() && cap >= 0.0)
        {
            return Err(setup(format!(
                "the OpenAlex daily credit cap must be zero or more US dollars, not {cap}"
            )));
        }
        standard_config.openalex_daily_cap_usd = config.openalex_daily_cap_usd;
        standard_config.openalex_daily_credit_cap_usd = config.openalex_daily_credit_cap_usd;
        standard_config
            .disable(&config.disabled_sources)
            .map_err(|e| setup(e.to_string()))?;
        standard_config.cache_policy = cache_policy;
        standard_config.mailto.clone_from(&mailto);
        standard_config.pacing = cache.clone().map(|c| c as _);
        standard_config.prepaid_days = cache.clone().map(|c| c as _);
        standard_config.cache = cache.clone().map(|c| c as _);
        let engine = standard(standard_config).map_err(|e| setup(e.to_string()))?;
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("aspero")
            .enable_all()
            .build()
            .map_err(|e| setup(e.to_string()))?;
        Ok(Arc::new(Aspero {
            engine,
            runtime: OwnRuntime(Some(runtime)),
            cache,
            mailto,
        }))
    }
}

impl Aspero {
    /// A handle over `engine`, without a cache: for tests that script the
    /// providers.
    #[cfg(test)]
    pub(crate) fn over(engine: Engine) -> Arc<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        Arc::new(Aspero {
            engine,
            runtime: OwnRuntime(Some(runtime)),
            cache: None,
            mailto: None,
        })
    }

    fn engine(&self, patience: Patience) -> Engine {
        self.engine.with_options(patience.options())
    }

    /// Runs `work` on the handle's runtime until it finishes or `cancel`
    /// is cancelled; dropping the returned future (where the caller's
    /// executor does) also cancels it. The engine calls `work` makes take
    /// `cancel`'s id.
    async fn run<T: Send + 'static>(
        &self,
        work: impl Future<Output = T> + Send + 'static,
        cancel: Option<Arc<CallToken>>,
    ) -> Result<T, AsperoError> {
        if cancel.as_ref().is_some_and(|c| c.is_cancelled()) {
            return Err(AsperoError::Cancelled);
        }
        let call = cancel.as_ref().map(|c| c.call.clone());
        let work = async move {
            match call {
                Some(call) => call.scope(work).await,
                None => work.await,
            }
        };
        let mut task = Abortable(self.runtime.handle().spawn(work));
        let cancelled = async {
            match &cancel {
                Some(token) => token.cancelled().await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            biased;
            () = cancelled => Err(AsperoError::Cancelled),
            done = &mut task.0 => done.map_err(|e| AsperoError::Internal(e.to_string())),
        }
    }
}

/// A handle's runtime, let go without waiting. Dropped the usual way, a
/// runtime waits for its blocking work, which panics on a thread that runs
/// tasks. The last to hold a handle may be such a task, of its own: an
/// agent's call, still running once the app has let go. UniFFI gives a
/// panic there to Swift's `deinit`, which can only end the app. Elsewhere
/// the wait would hold the app's thread for as long as a name lookup takes.
struct OwnRuntime(Option<tokio::runtime::Runtime>);

impl OwnRuntime {
    fn handle(&self) -> &tokio::runtime::Handle {
        self.0
            .as_ref()
            .expect("a handle has its runtime until it's dropped")
            .handle()
    }
}

impl Drop for OwnRuntime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_background();
        }
    }
}

/// Aborts its task when dropped.
struct Abortable<T>(JoinHandle<T>);

impl<T> Drop for Abortable<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[cfg(test)]
mod tests {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::time::{Duration, Instant};

    use super::*;

    /// The app may let go of a handle while a call on it still runs (an
    /// agent's, through the MCP server), leaving the call the last to hold
    /// it: it's then dropped on one of its own workers, where dropping a
    /// Tokio runtime the usual way panics, and a panic in a Swift `deinit`
    /// ends the app.
    #[test]
    fn the_last_handle_may_drop_on_its_own_worker() {
        let aspero = Aspero::over(Engine::builder().build());
        let last = aspero.clone();
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        let (said, heard) = std::sync::mpsc::channel();
        aspero.runtime.handle().spawn(async move {
            let _ = wait.await;
            // As UniFFI frees one.
            let dropped = catch_unwind(AssertUnwindSafe(|| drop(last)));
            let _ = said.send(dropped.is_ok());
        });
        drop(aspero);
        go.send(()).unwrap();
        assert_eq!(heard.recv_timeout(Duration::from_secs(5)), Ok(true));
    }

    /// Letting go of a handle, on the app's main thread as like as not,
    /// doesn't wait for blocking work still out (a slow name lookup).
    #[test]
    fn dropping_a_handle_waits_for_nothing() {
        let aspero = Aspero::over(Engine::builder().build());
        let (started, begun) = std::sync::mpsc::channel();
        aspero.runtime.handle().spawn_blocking(move || {
            let _ = started.send(());
            std::thread::sleep(Duration::from_secs(3));
        });
        begun.recv_timeout(Duration::from_secs(5)).unwrap();
        let before = Instant::now();
        drop(aspero);
        assert!(before.elapsed() < Duration::from_secs(1));
    }
}
