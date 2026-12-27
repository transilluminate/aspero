//! The engine's side of the [`HttpClient`] seam: a real client, pacing,
//! and the HTTP tape that benchmarks replay.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use aspero_core::http::{Method, status_error};
use aspero_core::{Error, HttpClient, HttpRequest, HttpResponse};
use aspero_store::{Pacing, Slot};
use async_trait::async_trait;
use jiff::Timestamp;
use tokio::sync::Mutex;

use crate::observe::{self, Usd, Wire};
use crate::rt::{self, Instant};
use crate::{detach, lock};

#[cfg(not(target_arch = "wasm32"))]
mod tape;
#[cfg(not(target_arch = "wasm32"))]
pub use tape::{HttpTape, TAPE_ENV, TAPE_MODE_ENV, TapeClient, TapeError, TapeMode};

/// `HttpClient` over `reqwest`: rustls natively, the browser's `fetch` on
/// wasm32. One per provider, so each gets its own attempt timeout and
/// connection pool.
pub struct ReqwestClient {
    client: reqwest::Client,
    /// The browser's `fetch` has no timeout of its own.
    #[cfg(target_arch = "wasm32")]
    attempt_timeout: Duration,
}

impl ReqwestClient {
    /// `user_agent` is sent natively; a browser forbids setting it (its
    /// own goes), so there a contact address goes only where an API takes
    /// it as a parameter (Crossref's `mailto`).
    pub fn new(user_agent: &str, attempt_timeout: Duration) -> Result<Self, Error> {
        #[cfg(not(target_arch = "wasm32"))]
        let client = reqwest::Client::builder()
            .user_agent(user_agent)
            .timeout(attempt_timeout)
            .build();
        #[cfg(target_arch = "wasm32")]
        let client = {
            let _ = user_agent;
            reqwest::Client::builder().build()
        };
        Ok(ReqwestClient {
            client: client.map_err(Error::network)?,
            #[cfg(target_arch = "wasm32")]
            attempt_timeout,
        })
    }

    fn request(&self, request: HttpRequest) -> reqwest::RequestBuilder {
        let method = match request.method {
            Method::Post => reqwest::Method::POST,
            _ => reqwest::Method::GET,
        };
        let mut builder = self.client.request(method, &request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if let Some(body) = request.body {
            builder = builder.body(body);
        }
        builder
    }
}

/// Sends `builder`'s request and reads the whole answer.
async fn fetch(builder: reqwest::RequestBuilder) -> Result<HttpResponse, Error> {
    let (client, request) = builder.build_split();
    let request = request.map_err(transport_error)?;
    let asked = request.url().host_str().map(str::to_owned);
    let resp = client.execute(request).await.map_err(transport_error)?;
    let answered = resp.url().host_str().map(str::to_owned);
    let status = resp.status().as_u16();
    let headers = resp
        .headers()
        .iter()
        .filter_map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned())))
        .collect();
    let body = resp.bytes().await.map_err(transport_error)?.to_vec();
    let response = HttpResponse::new(status, headers, body, Timestamp::now());
    Ok(match answered {
        Some(host) if Some(&host) != asked.as_ref() => response.redirected_to(host),
        _ => response,
    })
}

#[async_trait]
impl HttpClient for ReqwestClient {
    #[cfg(not(target_arch = "wasm32"))]
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        fetch(self.request(request)).await
    }

    /// The browser's `fetch` isn't `Send`: it runs as a task of the page,
    /// and this waits for its answer, up to the attempt timeout.
    #[cfg(target_arch = "wasm32")]
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        let (answer, answered) = futures::channel::oneshot::channel();
        let builder = self.request(request);
        rt::spawn_local(async move {
            let _ = answer.send(fetch(builder).await);
        });
        match rt::timeout(self.attempt_timeout, answered).await {
            Ok(Ok(result)) => result,
            // The task never drops its sender unsent.
            Ok(Err(_)) => Err(Error::network(std::io::Error::other("fetch dropped"))),
            Err(_) => Err(Error::Timeout),
        }
    }
}

fn transport_error(e: reqwest::Error) -> Error {
    if e.is_timeout() {
        Error::Timeout
    } else {
        Error::network(e)
    }
}

/// Spaces request *starts* at least `min_interval` apart, across all tasks
/// sharing it, and optionally limits requests in flight. They start in
/// arrival order, so waiting is fair, and a start is claimed only when it's
/// due: a request given up on while it waits leaves its place to the next,
/// rather than a gap.
///
/// With [`shared`](Paced::shared) pacing, starts are claimed in a store
/// that every process using it shares (the cache file), so parallel
/// processes keep to one rate between them; if the store fails, pacing
/// falls back to this process alone.
///
/// A request of a paid call is marked sent once its turn has come, just
/// before it's sent; one whose caller has gone by then isn't sent (see
/// `detach`).
///
/// Emits a `request` event (target `aspero::net`, DESIGN "Diagnostics
/// events") as each request completes, or is dropped once sent: the
/// provider label, what it was for and which attempt, its status, its
/// time and its wait for a slot, and its cost; its URL only at `debug`
/// (`request_url`).
pub struct Paced {
    label: String,
    inner: Arc<dyn HttpClient>,
    slots: Slots,
    shared: Option<Shared>,
    in_flight: Option<InFlight>,
    /// Requests paced apart from the rest ([`lane`](Paced::lane)), and
    /// which: those a provider allows at another rate (Crossref's single
    /// works, beside its lists). Requests in flight are still counted
    /// together.
    lane: Option<(Slots, Matches)>,
}

/// Requests in flight: at most `max`, and fewer while the provider refuses
/// them (429). Crossref counts requests at once, its slow searches and its
/// quick single works together, and refuses fewer than it says it allows
/// when it's busy (seen 2026-12-27: searches alone, 3 at once and 5 seconds
/// each, were refused two times in three, one at a time never). Sent again
/// at the same rate, a request can be refused until its retries are gone.
struct InFlight {
    max: usize,
    permits: tokio::sync::Semaphore,
    load: std::sync::Mutex<Load>,
}

/// What a provider bears just now.
struct Load {
    /// Permits there are, taken or not.
    limit: usize,
    /// Answers since the last refusal or the last permit given back.
    answered: usize,
    /// The last refusal's pause; zero once a request is answered.
    pause: Duration,
}

impl InFlight {
    /// Answers in a row before one more may be in flight again.
    const REGAIN: usize = 5;
    /// The pause after a refusal, doubled by each that follows it.
    const PAUSE: Duration = Duration::from_millis(500);
    const LONGEST_PAUSE: Duration = Duration::from_secs(4);

    fn new(max: usize) -> Self {
        InFlight {
            max,
            permits: tokio::sync::Semaphore::new(max),
            load: std::sync::Mutex::new(Load {
                limit: max,
                answered: 0,
                pause: Duration::ZERO,
            }),
        }
    }

    /// The request holding `permit` was refused: one fewer may be in
    /// flight (never none). How long to start nothing.
    fn refused(&self, permit: tokio::sync::SemaphorePermit<'_>) -> Duration {
        let mut load = lock(&self.load);
        load.answered = 0;
        if load.limit > 1 {
            load.limit -= 1;
            permit.forget();
        }
        load.pause = (load.pause * 2).clamp(Self::PAUSE, Self::LONGEST_PAUSE);
        load.pause
    }

    /// A request was answered.
    fn answered(&self) {
        let mut load = lock(&self.load);
        load.pause = Duration::ZERO;
        if load.limit < self.max {
            load.answered += 1;
            if load.answered >= Self::REGAIN {
                load.answered = 0;
                load.limit += 1;
                self.permits.add_permits(1);
            }
        }
    }
}

/// Whether a request belongs to a lane.
type Matches = fn(&HttpRequest) -> bool;

/// Starts `min_interval` apart, first come first served.
struct Slots {
    /// The pacing store's key: the label, with a suffix for a lane.
    key: String,
    min_interval: Duration,
    /// Held by the request whose turn is next, while it waits.
    turn: Mutex<()>,
    /// Requests waiting, the one holding the turn included.
    queued: AtomicU32,
    /// The earliest the next may start.
    next: std::sync::Mutex<Option<Instant>>,
}

impl Slots {
    fn new(key: String, min_interval: Duration) -> Self {
        Slots {
            key,
            min_interval,
            turn: Mutex::new(()),
            queued: AtomicU32::new(0),
            next: std::sync::Mutex::new(None),
        }
    }

    /// How long until the next may start.
    fn wait(&self) -> Duration {
        lock(&self.next).map_or(Duration::ZERO, |next| {
            next.saturating_duration_since(Instant::now())
        })
    }

    /// Starts none for `pause` from now.
    fn hold(&self, pause: Duration) {
        let mut next = lock(&self.next);
        *next = (*next).max(Instant::now().checked_add(pause));
    }
}

/// A request in [`Slots::queued`], until it starts or is given up on.
struct Queued<'a>(&'a Slots);

impl Drop for Queued<'_> {
    fn drop(&mut self) {
        self.0.queued.fetch_sub(1, Ordering::Relaxed);
    }
}

struct Shared {
    pacing: Arc<dyn Pacing>,
    /// Wall-clock time, which processes share; swappable for tests.
    clock: fn() -> Timestamp,
}

impl Paced {
    pub fn new(
        label: impl Into<String>,
        inner: Arc<dyn HttpClient>,
        min_interval: Duration,
    ) -> Self {
        let label = label.into();
        Paced {
            slots: Slots::new(label.clone(), min_interval),
            label,
            inner,
            shared: None,
            in_flight: None,
            lane: None,
        }
    }

    /// Paces the requests `matches` picks `min_interval` apart, on slots
    /// of their own (`<label>:<name>` in a shared store), apart from the
    /// rest: for a provider that allows them at another rate.
    pub fn lane(mut self, name: &str, min_interval: Duration, matches: Matches) -> Self {
        let slots = Slots::new(format!("{}:{name}", self.label), min_interval);
        self.lane = Some((slots, matches));
        self
    }

    /// Keeps at most `n` requests in flight at once (0: no limit), for
    /// providers that refuse concurrent requests rather than fast ones.
    /// Each refusal (429) lowers it by one, to one at the least, and holds
    /// every start back a moment; answers raise it again.
    pub fn max_in_flight(mut self, n: usize) -> Self {
        self.in_flight = (n > 0).then(|| InFlight::new(n));
        self
    }

    /// Paces with every other process using `pacing`.
    pub fn shared(self, pacing: Arc<dyn Pacing>) -> Self {
        self.shared_by_clock(pacing, Timestamp::now)
    }

    fn shared_by_clock(mut self, pacing: Arc<dyn Pacing>, clock: fn() -> Timestamp) -> Self {
        self.shared = Some(Shared { pacing, clock });
        self
    }

    /// Waits until `request` may start, and claims that start (its lane's,
    /// if it has one). Dropped before then, it has claimed nothing.
    async fn start(&self, request: &HttpRequest) {
        let slots = match &self.lane {
            Some((slots, matches)) if matches(request) => slots,
            _ => &self.slots,
        };
        let ahead = slots.queued.fetch_add(1, Ordering::Relaxed);
        let _queued = Queued(slots);
        // Said once, as far as it's known: other processes' may add to it.
        let mut said = slots.wait() + slots.min_interval * ahead;
        crate::progress::waiting(Some(said));
        let _turn = slots.turn.lock().await;
        loop {
            let mut wait = slots.wait();
            let mut claimed = false;
            if wait.is_zero() {
                (claimed, wait) = self.claim(slots);
            }
            if !wait.is_zero() {
                if said.is_zero() {
                    said = wait;
                    crate::progress::waiting(Some(wait));
                }
                rt::sleep(wait).await;
            }
            if claimed {
                return;
            }
        }
    }

    /// Claims the next start, unless it's not due (another process had
    /// the last): whether it did, and how long until then.
    fn claim(&self, slots: &Slots) -> (bool, Duration) {
        let mut wait = Duration::ZERO;
        let mut claimed = true;
        if let Some(shared) = &self.shared {
            let now = (shared.clock)();
            let until = |at: Timestamp| Duration::try_from(at.duration_since(now));
            match shared.pacing.claim_due(&slots.key, slots.min_interval, now) {
                Ok(Slot::Claimed(at)) => wait = until(at).unwrap_or_default(),
                // To the millisecond, as slots are.
                Ok(Slot::Free(at)) => {
                    claimed = false;
                    wait = until(at).unwrap_or_default().max(Duration::from_millis(1));
                }
                Err(e) => {
                    tracing::warn!(
                        target: "aspero::net",
                        provider = %self.label, "pacing_alone"
                    );
                    tracing::debug!(target: "aspero::net", provider = %self.label, error = %e, "pacing_detail");
                }
            }
        }
        let after = if claimed {
            slots.min_interval
        } else {
            Duration::ZERO
        };
        *lock(&slots.next) = Instant::now().checked_add(wait + after);
        (claimed, wait)
    }
}

#[async_trait]
impl HttpClient for Paced {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, Error> {
        let queued = Instant::now();
        observe::on_wire(Wire::Queued);
        let permit = match &self.in_flight {
            Some(limit) => {
                let permit = if let Ok(permit) = limit.permits.try_acquire() {
                    permit
                } else {
                    // Until a request in flight there finishes.
                    crate::progress::waiting(None);
                    limit.permits.acquire().await.expect("never closed")
                };
                Some((limit, permit))
            }
            None => None,
        };
        self.start(&request).await;
        if !crate::detach::may_send() {
            // A paid call whose caller has gone: it's being cancelled, and
            // this is never sent.
            std::future::pending::<()>().await;
        }
        let mut event = RequestEvent {
            provider: &self.label,
            started: Instant::now(),
            waited_ms: observe::ms(queued, Instant::now()),
            url: tracing::enabled!(target: "aspero::net", tracing::Level::DEBUG)
                .then(|| loggable_url(&request.url)),
            done: false,
        };
        observe::on_wire(Wire::Sent(event.started));
        let result = self.inner.send(request).await;
        observe::on_wire(match &result {
            Ok(resp) if resp.status < 500 => Wire::Answered,
            _ => Wire::Failed,
        });
        match &result {
            Ok(resp) => event.emit(Some(resp.status), answered(resp), cost(resp), None),
            Err(e) => event.emit(None, Some(failure(e)), None, None),
        }
        if let (Some((limit, permit)), Ok(resp)) = (permit, &result) {
            if resp.status == 429 {
                let pause = limit.refused(permit);
                self.slots.hold(pause);
                if let Some((slots, _)) = &self.lane {
                    slots.hold(pause);
                }
            } else {
                limit.answered();
            }
        }
        result
    }
}

/// A request sent, until its event is emitted: as it completes, or, if
/// it's dropped first, as `cancelled`, saying why: its deadline passed,
/// its call was done with it, or its caller stopped waiting.
struct RequestEvent<'a> {
    provider: &'a str,
    started: Instant,
    waited_ms: u64,
    /// For the `debug` companion, only when that's on.
    url: Option<String>,
    done: bool,
}

impl RequestEvent<'_> {
    /// `status`, the HTTP code, when one came; `error`, why it failed
    /// ([`answered`], [`failure`], `cancelled`); `why` only for a request
    /// dropped in flight ([`observe::why_dropped`]).
    fn emit(
        &mut self,
        status: Option<u16>,
        error: Option<&str>,
        cost: Option<f64>,
        why: Option<&str>,
    ) {
        self.done = true;
        let (op, attempt) = observe::request();
        let ms = observe::ms(self.started, Instant::now());
        tracing::info!(
            target: "aspero::net",
            v = crate::EVENTS_VERSION, provider = %self.provider, op = %op, status,
            error = error.map(tracing::field::display), ms, waited_ms = self.waited_ms,
            attempt, cache = %"miss", cost_usd = cost.map(|c| tracing::field::display(Usd(c))),
            detached = detach::detached().then_some(true), call = observe::call_id(),
            why = why.map(tracing::field::display), "request"
        );
        if let Some(url) = &self.url {
            tracing::debug!(
                target: "aspero::net",
                provider = %self.provider, op = %op, attempt, url = %url,
                call = observe::call_id(), "request_url"
            );
        }
    }
}

impl Drop for RequestEvent<'_> {
    fn drop(&mut self) {
        if !self.done {
            self.emit(None, Some("cancelled"), None, Some(observe::why_dropped()));
        }
    }
}

/// A response's cost, where it says one (OpenAlex's
/// `x-ratelimit-cost-usd`).
fn cost(resp: &HttpResponse) -> Option<f64> {
    resp.header("x-ratelimit-cost-usd")?.trim().parse().ok()
}

/// A response's `error`: none for a success, else the kind core gives a
/// code a provider doesn't map itself ([`status_error`]: `not_found`,
/// `rate_limited`, otherwise `server`). A provider's own reading of it
/// (`key_rejected`, `budget_spent`, a 404 as an empty answer) is on its
/// `retry` and `call`.
fn answered(resp: &HttpResponse) -> Option<&'static str> {
    (!resp.is_success()).then(|| status_error(resp, None).kind().as_str())
}

/// A failed request's `error`: what went wrong, by kind (`timeout`,
/// `dns`, `refused`, `reset`, `connect`, `body`, `network`), or the
/// error's kind when it isn't the network's.
pub(crate) fn failure(e: &Error) -> &'static str {
    let Error::Network(source) = e else {
        return e.kind().as_str();
    };
    let mut cause: Option<&(dyn std::error::Error + 'static)> = Some(source.as_ref());
    // A browser's errors don't say they failed to connect.
    #[cfg_attr(target_arch = "wasm32", allow(unused_mut))]
    let mut connect = false;
    while let Some(err) = cause {
        if let Some(r) = err.downcast_ref::<reqwest::Error>() {
            if r.is_timeout() {
                return "timeout";
            }
            #[cfg(not(target_arch = "wasm32"))]
            {
                connect |= r.is_connect();
            }
            if r.is_body() || r.is_decode() {
                return "body";
            }
        }
        if let Some(io) = err.downcast_ref::<std::io::Error>() {
            match io.kind() {
                std::io::ErrorKind::ConnectionRefused => return "refused",
                std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::ConnectionAborted => {
                    return "reset";
                }
                std::io::ErrorKind::TimedOut => return "timeout",
                _ => {}
            }
        }
        // hyper-util's resolver failure says so only in words.
        if err.to_string().starts_with("dns error") {
            return "dns";
        }
        cause = err.source();
    }
    if connect { "connect" } else { "network" }
}

tokio::task_local! {
    /// Set while the engine asks whether a whole batch is on the tape.
    static REPLAYING_ONLY: ();
}

/// Runs `f` with every [`TapeClient`] replay-only, whatever its mode: what
/// it asks that isn't on the tape fails as [`Error::Offline`], unsent. The
/// engine asks a batch this way under a tape, so a batch recorded whole
/// still replays while one that isn't is asked one ID at a time. Requests
/// that don't go through a tape are sent as usual.
pub(crate) async fn replaying_only<F: Future>(f: F) -> F::Output {
    REPLAYING_ONLY.scope((), f).await
}

/// Whether this task is asking only what's on the tape
/// ([`replaying_only`]), so sends nothing.
pub(crate) fn peeking() -> bool {
    REPLAYING_ONLY.try_with(|()| ()).is_ok()
}

/// A URL for logs: path and query only, contact and key parameters
/// redacted (logs get pasted into issues), long queries shortened.
fn loggable_url(url: &str) -> String {
    const MAX: usize = 140;
    let path = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest.find('/').map_or("/", |i| &rest[i..]));
    let redacted: String = match path.split_once('?') {
        None => path.to_owned(),
        Some((p, query)) => {
            let params: Vec<String> = query
                .split('&')
                .map(|kv| match kv.split_once('=') {
                    Some((k, _)) if matches!(k, "mailto" | "api_key" | "key") => format!("{k}=…"),
                    _ => kv.to_owned(),
                })
                .collect();
            format!("{p}?{}", params.join("&"))
        }
    };
    match redacted.char_indices().nth(MAX) {
        Some((cut, _)) => format!("{}…", &redacted[..cut]),
        None => redacted,
    }
}

#[cfg(test)]
mod tests {
    use aspero_store::SqliteTape;

    use super::tape::recordable;
    use super::*;

    struct Echo;

    #[async_trait]
    impl HttpClient for Echo {
        async fn send(&self, _: HttpRequest) -> Result<HttpResponse, Error> {
            Ok(HttpResponse::new(
                200,
                vec![],
                vec![],
                Timestamp::UNIX_EPOCH,
            ))
        }
    }

    #[tokio::test(start_paused = true)]
    async fn paced_requests_start_min_interval_apart() {
        let paced = Arc::new(Paced::new(
            "test",
            Arc::new(Echo),
            Duration::from_millis(250),
        ));
        let start = Instant::now();
        let mut tasks = Vec::new();
        for _ in 0..4 {
            let paced = paced.clone();
            tasks.push(tokio::spawn(async move {
                paced.send(HttpRequest::get("http://x")).await.unwrap();
                start.elapsed().as_millis()
            }));
        }
        let mut starts = Vec::new();
        for t in tasks {
            starts.push(t.await.unwrap());
        }
        starts.sort_unstable();
        assert_eq!(starts, [0, 250, 500, 750]);
    }

    /// Refuses any request beyond `allowed` at once, as Crossref does; each
    /// takes a second.
    struct Refusing {
        allowed: usize,
        running: std::sync::atomic::AtomicUsize,
        refused: std::sync::atomic::AtomicUsize,
    }

    #[async_trait]
    impl HttpClient for Refusing {
        async fn send(&self, _: HttpRequest) -> Result<HttpResponse, Error> {
            use std::sync::atomic::Ordering::SeqCst;
            let status = if self.running.fetch_add(1, SeqCst) >= self.allowed {
                self.refused.fetch_add(1, SeqCst);
                429
            } else {
                tokio::time::sleep(Duration::from_secs(1)).await;
                200
            };
            self.running.fetch_sub(1, SeqCst);
            Ok(HttpResponse::new(
                status,
                vec![],
                vec![],
                Timestamp::UNIX_EPOCH,
            ))
        }
    }

    /// A provider that bears fewer at once than its limit says refuses now
    /// and then, as one more is tried, and not most of what it's sent.
    #[tokio::test(start_paused = true)]
    async fn refusals_lower_how_many_are_in_flight() {
        let inner = Arc::new(Refusing {
            allowed: 1,
            running: 0.into(),
            refused: 0.into(),
        });
        let paced = Arc::new(
            Paced::new("test", inner.clone(), Duration::from_millis(100)).max_in_flight(3),
        );
        let mut tasks = Vec::new();
        for _ in 0..40 {
            let paced = paced.clone();
            tasks.push(tokio::spawn(async move {
                let mut tries = 1;
                while paced
                    .send(HttpRequest::get("http://x"))
                    .await
                    .unwrap()
                    .status
                    == 429
                {
                    tries += 1;
                }
                tries
            }));
        }
        let mut most = 0;
        for t in tasks {
            most = most.max(t.await.unwrap());
        }
        let refused = inner.refused.load(std::sync::atomic::Ordering::SeqCst);
        assert!(refused <= 12, "{refused} refused");
        assert!(most <= 4, "one was refused {most} times");
    }

    /// The limit comes back: refused once, a provider that bears them all
    /// again gets as many at once as before.
    #[test]
    fn answers_raise_the_limit_again() {
        let limit = InFlight::new(3);
        for _ in 0..5 {
            limit.refused(limit.permits.try_acquire().unwrap());
        }
        assert_eq!(limit.permits.available_permits(), 1);
        for _ in 0..30 {
            limit.answered();
        }
        assert_eq!(limit.permits.available_permits(), 3);
    }

    /// Each refusal in a row doubles the pause, up to the longest.
    #[test]
    fn refusals_in_a_row_wait_longer() {
        let limit = InFlight::new(1);
        let mut pauses = Vec::new();
        for _ in 0..5 {
            let permit = limit.permits.try_acquire().unwrap();
            pauses.push(limit.refused(permit).as_millis());
        }
        assert_eq!(pauses, [500, 1000, 2000, 4000, 4000]);
        limit.answered();
        let permit = limit.permits.try_acquire().unwrap();
        assert_eq!(limit.refused(permit), InFlight::PAUSE);
    }

    /// Requests a lane picks keep to its rate, on slots of their own: the
    /// rest keep theirs.
    #[tokio::test(start_paused = true)]
    async fn a_lanes_requests_are_paced_apart_from_the_rest() {
        let single = |r: &HttpRequest| r.url.contains("/works/");
        let paced = Arc::new(
            Paced::new("test", Arc::new(Echo), Duration::from_millis(300)).lane(
                "works",
                Duration::from_millis(100),
                single,
            ),
        );
        let start = Instant::now();
        let mut tasks = Vec::new();
        for url in [
            "http://x/works?q",
            "http://x/works/a",
            "http://x/works/b",
            "http://x/works?r",
        ] {
            let paced = paced.clone();
            tasks.push(tokio::spawn(async move {
                paced.send(HttpRequest::get(url)).await.unwrap();
                (url, start.elapsed().as_millis())
            }));
        }
        let mut starts = Vec::new();
        for t in tasks {
            starts.push(t.await.unwrap());
        }
        assert_eq!(
            starts,
            [
                ("http://x/works?q", 0),
                ("http://x/works/a", 0),
                ("http://x/works/b", 100),
                ("http://x/works?r", 300),
            ]
        );
    }

    #[test]
    fn logged_urls_hide_contacts_and_keys() {
        assert_eq!(
            loggable_url("https://api.crossref.org/works?query=x&mailto=me%40example.org&rows=3"),
            "/works?query=x&mailto=…&rows=3"
        );
        assert_eq!(
            loggable_url("https://doi.org/10.1038/nature14539"),
            "/10.1038/nature14539"
        );
    }

    thread_local! {
        static START: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) };
    }

    /// Wall-clock time that follows tokio's paused clock.
    fn paused_clock() -> Timestamp {
        let start = START.with(|s| {
            let start = s.get().unwrap_or_else(Instant::now);
            s.set(Some(start));
            start
        });
        let elapsed = jiff::SignedDuration::try_from(start.elapsed()).unwrap();
        Timestamp::UNIX_EPOCH + elapsed
    }

    #[tokio::test(start_paused = true)]
    async fn processes_sharing_pacing_keep_to_one_rate() {
        paused_clock();
        let store = Arc::new(aspero_store::SqliteCache::open_in_memory().unwrap());
        let process = || {
            Arc::new(
                Paced::new("test", Arc::new(Echo), Duration::from_millis(250))
                    .shared_by_clock(store.clone(), paused_clock),
            )
        };
        let (a, b) = (process(), process());
        let start = Instant::now();
        let mut tasks = Vec::new();
        for paced in [&a, &b, &a, &b] {
            let paced = paced.clone();
            tasks.push(tokio::spawn(async move {
                paced.send(HttpRequest::get("http://x")).await.unwrap();
                start.elapsed().as_millis()
            }));
        }
        let mut starts = Vec::new();
        for t in tasks {
            starts.push(t.await.unwrap());
        }
        starts.sort_unstable();
        assert_eq!(starts, [0, 250, 500, 750]);
    }

    #[tokio::test(start_paused = true)]
    async fn idle_time_is_not_banked() {
        let paced = Paced::new("test", Arc::new(Echo), Duration::from_millis(100));
        paced.send(HttpRequest::get("http://x")).await.unwrap();
        tokio::time::sleep(Duration::from_secs(5)).await;
        let start = Instant::now();
        paced.send(HttpRequest::get("http://x")).await.unwrap();
        paced.send(HttpRequest::get("http://x")).await.unwrap();
        assert_eq!(start.elapsed().as_millis(), 100);
    }

    /// Requests given up on while they wait leave no gap behind them, alone
    /// or across processes: the next goes when the last sent allows.
    #[tokio::test(start_paused = true)]
    async fn a_request_given_up_on_leaves_its_place() {
        paused_clock();
        let store = Arc::new(aspero_store::SqliteCache::open_in_memory().unwrap());
        let paced = || Paced::new("test", Arc::new(Echo), Duration::from_millis(600));
        for (paced, other) in [
            (paced(), paced()),
            (
                paced().shared_by_clock(store.clone(), paused_clock),
                paced().shared_by_clock(store.clone(), paused_clock),
            ),
        ] {
            let start = Instant::now();
            paced.send(HttpRequest::get("http://x")).await.unwrap();
            let waiting = (0..20).map(|_| paced.send(HttpRequest::get("http://x")));
            let given_up = futures::future::join_all(waiting);
            let soon = Duration::from_millis(100);
            assert!(tokio::time::timeout(soon, given_up).await.is_err());
            paced.send(HttpRequest::get("http://x")).await.unwrap();
            assert_eq!(start.elapsed().as_millis(), 600);
            if paced.shared.is_some() {
                other.send(HttpRequest::get("http://x")).await.unwrap();
                assert_eq!(start.elapsed().as_millis(), 1200);
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// Answers every request with `status` (OpenAlex-style usage headers),
    /// counting them.
    struct Counting {
        status: u16,
        sent: std::sync::atomic::AtomicUsize,
    }

    impl Counting {
        fn new(status: u16) -> Arc<Self> {
            Arc::new(Counting {
                status,
                sent: std::sync::atomic::AtomicUsize::new(0),
            })
        }

        fn sent(&self) -> usize {
            self.sent.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[async_trait]
    impl HttpClient for Counting {
        async fn send(&self, _: HttpRequest) -> Result<HttpResponse, Error> {
            self.sent.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(HttpResponse::new(
                self.status,
                vec![
                    ("x-ratelimit-cost-usd".into(), "0.001".into()),
                    ("x-ratelimit-remaining-usd".into(), "0.5".into()),
                    ("x-ratelimit-limit-usd".into(), "1".into()),
                    ("content-type".into(), "application/json".into()),
                ],
                b"{}".to_vec(),
                Timestamp::UNIX_EPOCH,
            ))
        }
    }

    fn taped(inner: &Arc<Counting>, mode: TapeMode) -> (TapeClient, HttpTape) {
        let tape = HttpTape::new(Arc::new(SqliteTape::open_in_memory().unwrap()), mode);
        (TapeClient::new("test", inner.clone(), &tape), tape)
    }

    fn get(url: &str) -> HttpRequest {
        HttpRequest::get(url).header("accept", "application/json")
    }

    #[tokio::test]
    async fn a_replay_costs_nothing_and_reports_no_budget() {
        let inner = Counting::new(200);
        let (client, _) = taped(&inner, TapeMode::Record);
        let sent = client
            .send(get("https://api.openalex.org/works?search=x"))
            .await
            .unwrap();
        assert_eq!(
            sent.header("x-ratelimit-cost-usd"),
            Some("0.001"),
            "a miss counts"
        );
        let again = client
            .send(get("https://api.openalex.org/works?search=x"))
            .await
            .unwrap();
        assert_eq!(inner.sent(), 1, "replayed");
        assert_eq!(again.body, sent.body);
        assert_eq!(
            again.received_at, sent.received_at,
            "received when recorded"
        );
        assert_eq!(again.header("x-ratelimit-cost-usd"), Some("0"));
        assert_eq!(again.header("x-ratelimit-remaining-usd"), None);
        assert_eq!(again.header("x-ratelimit-limit-usd"), None);
        assert_eq!(again.header("content-type"), Some("application/json"));
    }

    #[tokio::test]
    async fn only_deterministic_answers_are_recorded() {
        for (status, kept) in [
            (200, true),
            (404, true),
            (400, false),
            (429, false),
            (500, false),
            (503, false),
        ] {
            let inner = Counting::new(status);
            let (client, tape) = taped(&inner, TapeMode::Record);
            for _ in 0..2 {
                let resp = client
                    .send(get("https://api.crossref.org/works/10.1/x"))
                    .await;
                assert_eq!(resp.unwrap().status, status);
            }
            assert_eq!(tape.tape.entries().unwrap(), u64::from(kept), "{status}");
            assert_eq!(inner.sent(), if kept { 1 } else { 2 }, "{status}");
        }

        // A 404 crossing OpenAlex's budget is a spent budget, not "not found".
        let spent = HttpResponse::new(
            404,
            vec![("x-ratelimit-remaining-usd".into(), "0".into())],
            Vec::new(),
            Timestamp::UNIX_EPOCH,
        );
        assert!(!recordable(&spent));
        let credits = HttpResponse::new(
            404,
            vec![],
            b"not_enough_credits".to_vec(),
            Timestamp::UNIX_EPOCH,
        );
        assert!(!recordable(&credits));
        // Past the daily allowance, on prepaid credit, a 404 is "not
        // found": the round-3 red team's misses went unrecorded so.
        let prepaid = HttpResponse::new(
            404,
            vec![
                ("x-ratelimit-remaining-usd".into(), "0".into()),
                ("x-ratelimit-prepaid-remaining-usd".into(), "8.8513".into()),
            ],
            Vec::new(),
            Timestamp::UNIX_EPOCH,
        );
        assert!(recordable(&prepaid));
        let both_spent = HttpResponse::new(
            404,
            vec![
                ("x-ratelimit-remaining-usd".into(), "0".into()),
                ("x-ratelimit-prepaid-remaining-usd".into(), "0".into()),
            ],
            Vec::new(),
            Timestamp::UNIX_EPOCH,
        );
        assert!(!recordable(&both_spent));
    }

    #[tokio::test]
    async fn transport_failures_are_not_recorded() {
        struct Down;
        #[async_trait]
        impl HttpClient for Down {
            async fn send(&self, _: HttpRequest) -> Result<HttpResponse, Error> {
                Err(Error::Timeout)
            }
        }
        let tape = HttpTape::new(
            Arc::new(SqliteTape::open_in_memory().unwrap()),
            TapeMode::Record,
        );
        let client = TapeClient::new("test", Arc::new(Down), &tape);
        assert!(matches!(
            client.send(get("https://doi.org/10.1/x")).await,
            Err(Error::Timeout)
        ));
        assert_eq!(tape.tape.entries().unwrap(), 0);
    }

    #[tokio::test]
    async fn replay_only_fails_a_miss_unsent() {
        let inner = Counting::new(200);
        let (client, tape) = taped(&inner, TapeMode::Record);
        client.send(get("https://doi.org/10.1/x")).await.unwrap();
        let replaying = TapeClient::new(
            "test",
            inner.clone(),
            &HttpTape::new(tape.tape, TapeMode::ReplayOnly),
        );
        assert_eq!(
            replaying
                .send(get("https://doi.org/10.1/x"))
                .await
                .unwrap()
                .status,
            200
        );
        let miss = replaying.send(get("https://doi.org/10.1/y")).await;
        assert!(matches!(miss, Err(Error::Offline)), "{miss:?}");
        assert_eq!(inner.sent(), 1);
    }

    #[tokio::test]
    async fn asked_replay_only_a_recording_tape_sends_nothing() {
        let inner = Counting::new(200);
        let (client, _) = taped(&inner, TapeMode::Record);
        client.send(get("https://doi.org/10.1/x")).await.unwrap();
        let (hit, miss, live) = replaying_only(async {
            (
                client.send(get("https://doi.org/10.1/x")).await,
                client.send(get("https://doi.org/10.1/y")).await,
                client
                    .send(get("https://api.openalex.org/rate-limit"))
                    .await,
            )
        })
        .await;
        assert_eq!(hit.unwrap().status, 200);
        assert!(matches!(miss, Err(Error::Offline)), "{miss:?}");
        assert!(matches!(live, Err(Error::Offline)), "{live:?}");
        assert_eq!(inner.sent(), 1);
        // Outside it, a miss is sent and recorded as usual.
        client.send(get("https://doi.org/10.1/y")).await.unwrap();
        assert_eq!(inner.sent(), 2);
    }

    #[tokio::test]
    async fn live_budget_asks_are_never_taped() {
        let inner = Counting::new(200);
        let (client, tape) = taped(&inner, TapeMode::Record);
        for _ in 0..2 {
            client
                .send(get("https://api.openalex.org/rate-limit"))
                .await
                .unwrap();
        }
        assert_eq!(inner.sent(), 2);
        assert_eq!(tape.tape.entries().unwrap(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn replays_skip_pacing() {
        let inner = Counting::new(200);
        let tape = HttpTape::new(
            Arc::new(SqliteTape::open_in_memory().unwrap()),
            TapeMode::Record,
        );
        let paced = Arc::new(Paced::new("test", inner.clone(), Duration::from_secs(1)));
        let client = TapeClient::new("test", paced, &tape);
        client.send(get("https://doi.org/10.1/x")).await.unwrap();
        let start = Instant::now();
        for _ in 0..5 {
            client.send(get("https://doi.org/10.1/x")).await.unwrap();
        }
        assert_eq!(start.elapsed().as_millis(), 0);
        assert_eq!(inner.sent(), 1);
    }

    #[test]
    fn tape_settings_read_from_the_environment() {
        assert!(HttpTape::from_vars(None, None).unwrap().is_none());
        assert!(
            HttpTape::from_vars(Some(" off "), Some("record"))
                .unwrap()
                .is_none()
        );
        assert!(matches!(
            HttpTape::from_vars(None, Some("replay-only")),
            Err(TapeError::NoTape)
        ));
        assert!(matches!(
            HttpTape::from_vars(None, Some("replay")),
            Err(TapeError::Mode(_))
        ));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t/tape.sqlite");
        let tape = HttpTape::from_vars(path.to_str(), Some("replay-only"))
            .unwrap()
            .unwrap();
        assert_eq!(tape.mode, TapeMode::ReplayOnly);
        assert!(path.exists());
    }
}
