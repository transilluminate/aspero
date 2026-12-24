//! The HTTP tape's client (natively only: the tape is a SQLite file).

use std::path::Path;
use std::sync::Arc;

use aspero_core::{Error, HttpClient, HttpRequest, HttpResponse};
use aspero_store::{SqliteTape, StoreError, TapeKey};
use async_trait::async_trait;

use super::{answered, cost, loggable_url, peeking};
use crate::observe::{self, Usd};

/// The tape's file: recorded and replayed (a developer tool, for benchmark
/// and red-team runs; not in `--help`). Empty or `off`: no tape.
pub const TAPE_ENV: &str = "ASPERO_HTTP_TAPE";

/// `replay-only` (a request not on the tape fails, unsent: fully offline,
/// reproducible runs) or `record` (the default: replay what's there, send
/// and record the rest).
pub const TAPE_MODE_ENV: &str = "ASPERO_HTTP_TAPE_MODE";

/// Whether a tape may send what it hasn't recorded.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
pub enum TapeMode {
    /// Replays what's recorded; sends the rest, recording deterministic
    /// answers.
    #[default]
    Record,
    /// Replays only: a request not on the tape fails with
    /// [`Error::Offline`], unsent.
    ReplayOnly,
}

/// Why a tape couldn't be set up.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum TapeError {
    #[error("{TAPE_MODE_ENV}: {0:?} is neither `record` nor `replay-only`")]
    Mode(String),
    #[error("{TAPE_MODE_ENV}=replay-only needs a tape: set {TAPE_ENV}")]
    NoTape,
    #[error("{TAPE_ENV}: {source} ({path})")]
    Open { path: String, source: StoreError },
}

/// An HTTP tape for [`StandardConfig::http_tape`](crate::StandardConfig::http_tape):
/// the file, and whether misses may be sent.
#[derive(Clone)]
#[non_exhaustive]
pub struct HttpTape {
    pub tape: Arc<SqliteTape>,
    pub mode: TapeMode,
}

impl HttpTape {
    pub fn new(tape: Arc<SqliteTape>, mode: TapeMode) -> Self {
        HttpTape { tape, mode }
    }

    /// The tape [`TAPE_ENV`] and [`TAPE_MODE_ENV`] say, if any.
    pub fn from_env() -> Result<Option<Self>, TapeError> {
        let var = |name: &str| std::env::var(name).ok();
        Self::from_vars(var(TAPE_ENV).as_deref(), var(TAPE_MODE_ENV).as_deref())
    }

    /// The tape at `path` (empty or `off`: none) in `mode` (as
    /// [`TAPE_MODE_ENV`] gives it).
    pub fn from_vars(path: Option<&str>, mode: Option<&str>) -> Result<Option<Self>, TapeError> {
        let mode = match mode.map(str::trim).filter(|m| !m.is_empty()) {
            None | Some("record") => TapeMode::Record,
            Some("replay-only") => TapeMode::ReplayOnly,
            Some(other) => return Err(TapeError::Mode(other.to_owned())),
        };
        let Some(path) = path.map(str::trim).filter(|p| !p.is_empty() && *p != "off") else {
            return match mode {
                TapeMode::ReplayOnly => Err(TapeError::NoTape),
                TapeMode::Record => Ok(None),
            };
        };
        let tape = SqliteTape::open(Path::new(path)).map_err(|source| TapeError::Open {
            path: path.to_owned(),
            source,
        })?;
        Ok(Some(HttpTape::new(Arc::new(tape), mode)))
    }
}

/// Replays responses recorded on an [`HttpTape`], and records the rest as
/// they're sent, so each distinct request is paid for once, ever.
///
/// It wraps the paced client, so replays are instant: no pacing slot, no
/// in-flight limit. What's recorded is what's deterministic data: 2xx
/// answers, and 404s (a meaningful "not found"), never a 404 that says a
/// budget is spent, a 429, a 5xx, another error, or a transport failure.
/// Live state is never taped: OpenAlex's `/rate-limit`, whose answer is
/// today's budget.
///
/// A replay costs nothing and says nothing of a budget: its usage headers
/// (`x-ratelimit-*`, as recorded) are dropped and a recorded cost reads 0,
/// so it neither counts towards a spend nor moves a daily cap. It's
/// received when it was recorded. A miss sent counts as usual.
///
/// An engine behind one ([`EngineBuilder::taped`](crate::EngineBuilder::taped))
/// looks identifiers up one per request, so each one's answer replays
/// however batches are made up; it asks a batch `replaying_only` first,
/// so batches recorded whole still replay.
pub struct TapeClient {
    label: String,
    inner: Arc<dyn HttpClient>,
    tape: Arc<SqliteTape>,
    mode: TapeMode,
    secrets: Vec<String>,
}

impl TapeClient {
    pub fn new(label: impl Into<String>, inner: Arc<dyn HttpClient>, tape: &HttpTape) -> Self {
        TapeClient {
            label: label.into(),
            inner,
            tape: tape.tape.clone(),
            mode: tape.mode,
            secrets: Vec::new(),
        }
    }

    /// Also keeps `secrets` off the tape (redacted where a response echoes
    /// them): a contact address sent only in the user agent.
    pub fn scrub(mut self, secrets: impl IntoIterator<Item = String>) -> Self {
        self.secrets.extend(secrets);
        self
    }

    async fn untaped(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        match self.mode {
            TapeMode::Record => self.inner.send(request).await,
            TapeMode::ReplayOnly => Err(Error::Offline),
        }
    }
}

#[async_trait]
impl HttpClient for TapeClient {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        // Asked whether a whole batch is on the tape: nothing is sent.
        let peeking = peeking();
        let Some(key) = TapeKey::new(&request).filter(|_| !is_live(&request.url)) else {
            if peeking {
                return Err(Error::Offline);
            }
            return self.untaped(request).await;
        };
        let key = key.with_secrets(self.secrets.iter().cloned());
        let url = loggable_url(key.url());
        match self.tape.get(&key) {
            Ok(Some(recorded)) => {
                let replayed = replayed(recorded);
                let (op, attempt) = observe::request();
                tracing::info!(
                    target: "aspero::net",
                    v = crate::EVENTS_VERSION, provider = %self.label, op = %op, status = replayed.status,
                    error = answered(&replayed).map(tracing::field::display), ms = 0u64,
                    waited_ms = 0u64, attempt, cache = %"replayed",
                    cost_usd = cost(&replayed).map(|c| tracing::field::display(Usd(c))),
                    call = observe::call_id(), "request"
                );
                tracing::debug!(
                    target: "aspero::net",
                    provider = %self.label, op = %op, attempt, url = %url,
                    call = observe::call_id(), "request_url"
                );
                return Ok(replayed);
            }
            Ok(None) => {}
            Err(e) => tracing::warn!(
                target: "aspero::tape",
                provider = %self.label, error = %e, "tape unreadable; sending {url}"
            ),
        }
        if peeking {
            tracing::debug!(
                target: "aspero::tape",
                provider = %self.label, "batch not on tape: {url}"
            );
            return Err(Error::Offline);
        }
        if self.mode == TapeMode::ReplayOnly {
            tracing::warn!(
                target: "aspero::tape",
                provider = %self.label, "not on tape: {url}"
            );
            return Err(Error::Offline);
        }
        let response = self.inner.send(request).await?;
        if recordable(&response)
            && let Err(e) = self.tape.put(&key, &response)
        {
            tracing::warn!(
                target: "aspero::tape",
                provider = %self.label, error = %e, "couldn't record {url}"
            );
        }
        Ok(response)
    }
}

/// Whether `url` asks for live state rather than data: OpenAlex's
/// `/rate-limit`, today's budget.
fn is_live(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.trim_end_matches('/').ends_with("/rate-limit")
}

/// Whether a response is deterministic data, worth replaying: a 2xx, or a
/// 404 that isn't a spent budget (OpenAlex answers the request crossing
/// its budget with an error status, and says so in its body or headers).
/// Past the daily allowance, prepaid credit pays: the budget is spent only
/// when that is too.
pub(super) fn recordable(resp: &HttpResponse) -> bool {
    match resp.status {
        200..=299 => true,
        // Not the provider's own, which a replay couldn't tell.
        404 if resp.redirected_to.is_some() => false,
        404 => {
            let spent = |name: &str| {
                resp.header(name)
                    .and_then(|v| v.trim().parse::<f64>().ok())
                    .map(|r| r <= 0.0)
            };
            let spent = spent("x-ratelimit-remaining-usd") == Some(true)
                && spent("x-ratelimit-prepaid-remaining-usd") != Some(false);
            !spent && !resp.text().contains("not_enough_credits")
        }
        _ => false,
    }
}

/// A recorded response as replayed: without the budget it reported then,
/// and costing nothing now.
fn replayed(recorded: HttpResponse) -> HttpResponse {
    let usage = |name: &str| {
        ["x-ratelimit-", "x-rate-limit-", "ratelimit-"]
            .iter()
            .any(|p| name.starts_with(p))
    };
    let charged = recorded.header("x-ratelimit-cost-usd").is_some();
    let mut headers: Vec<(String, String)> = recorded
        .headers
        .into_iter()
        .filter(|(name, _)| !usage(name))
        .collect();
    if charged {
        headers.push(("x-ratelimit-cost-usd".into(), "0".into()));
    }
    HttpResponse::new(
        recorded.status,
        headers,
        recorded.body,
        recorded.received_at,
    )
}
