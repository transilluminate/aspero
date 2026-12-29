//! A long-lived engine remembers providers that can't answer: a spent
//! quota until it resets, rejected credentials for good, and repeated
//! failures for a cooldown (the circuit breaker).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aspero_core::{
    Capabilities, Error, FieldSet, IdKind, Lookup, Provider, ProviderId, ResiliencePolicy,
    Response, Result, WorkId,
};
use aspero_engine::{Engine, Outcome};
use async_trait::async_trait;
use jiff::Timestamp;

/// Fails with each scripted error in turn, then answers "not found".
struct Failing {
    caps: Capabilities,
    errors: Mutex<VecDeque<Error>>,
    calls: AtomicUsize,
}

impl Failing {
    fn new(errors: Vec<Error>) -> Arc<Self> {
        let mut caps = Capabilities::default();
        caps.lookup_kinds = vec![IdKind::Doi];
        caps.max_batch = 10;
        Arc::new(Failing {
            caps,
            errors: Mutex::new(errors.into()),
            calls: AtomicUsize::new(0),
        })
    }

    fn calls(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Provider for Failing {
    fn id(&self) -> ProviderId {
        ProviderId::from_static("failing")
    }

    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }

    async fn lookup(&self, ids: &[WorkId], _: FieldSet) -> Result<Response<Vec<Lookup>>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if let Some(e) = self.errors.lock().unwrap().pop_front() {
            return Err(e);
        }
        let misses = ids
            .iter()
            .map(|id| Lookup {
                id: id.clone(),
                record: None,
            })
            .collect();
        Ok(Response::new(misses))
    }
}

fn engine(provider: Arc<Failing>) -> Engine {
    let mut policy = ResiliencePolicy::default();
    policy.max_retries = 0;
    policy.breaker_threshold = 2;
    policy.breaker_cooldown = Duration::from_secs(60);
    Engine::builder()
        .provider(provider, policy, 0)
        .clock(|| Timestamp::UNIX_EPOCH)
        .build()
}

async fn outcome(engine: &Engine) -> Outcome {
    let id: WorkId = "doi:10.1234/x".parse().unwrap();
    let report = engine.lookup(&[id], FieldSet::DEFAULT).await;
    report.results[0].attempts[0].outcome.clone()
}

fn server_error() -> Error {
    Error::Server {
        status: 503,
        message: None,
    }
}

#[tokio::test(start_paused = true)]
async fn a_rejected_key_is_not_tried_again() {
    let failing = Failing::new(vec![Error::AuthRejected { message: None }]);
    let engine = engine(failing.clone());
    for _ in 0..3 {
        assert!(matches!(
            outcome(&engine).await,
            Outcome::Failed(Error::AuthRejected { .. })
        ));
    }
    assert_eq!(failing.calls(), 1);
    assert!(matches!(
        engine.unavailable()[..],
        [(_, Error::AuthRejected { .. })]
    ));
}

#[tokio::test(start_paused = true)]
async fn a_spent_quota_is_waited_out_until_it_resets() {
    let resets_at = Timestamp::UNIX_EPOCH + jiff::SignedDuration::from_secs(600);
    let failing = Failing::new(vec![Error::QuotaExhausted {
        resets_at: Some(resets_at),
    }]);
    let engine = engine(failing.clone());
    outcome(&engine).await;
    assert!(matches!(
        outcome(&engine).await,
        Outcome::Failed(Error::QuotaExhausted { .. })
    ));
    assert_eq!(failing.calls(), 1);
    tokio::time::advance(Duration::from_secs(601)).await;
    assert!(matches!(outcome(&engine).await, Outcome::NotFound));
    assert!(engine.unavailable().is_empty());
}

/// A quota spent with no reset time is waited out an hour, and says so.
#[tokio::test(start_paused = true)]
async fn a_spent_quota_of_unknown_reset_says_when_it_is_tried_again() {
    let failing = Failing::new(vec![Error::QuotaExhausted { resets_at: None }]);
    let engine = engine(failing.clone());
    outcome(&engine).await;
    tokio::time::advance(Duration::from_secs(600)).await;
    let hour_on = Timestamp::UNIX_EPOCH + jiff::SignedDuration::from_secs(3000);
    assert!(matches!(
        engine.unavailable()[..],
        [(_, Error::QuotaExhausted { resets_at: Some(t) })] if t == hour_on
    ));
}

#[tokio::test(start_paused = true)]
async fn a_spent_budget_is_remembered_without_asking_again() {
    let resets_at = Timestamp::UNIX_EPOCH + jiff::SignedDuration::from_secs(600);
    let failing = Failing::new(vec![Error::QuotaExhausted {
        resets_at: Some(resets_at),
    }]);
    let engine = engine(failing.clone());
    assert!(engine.budgets().is_empty());
    outcome(&engine).await;
    let [(provider, budget)] = &engine.budgets()[..] else {
        panic!("{:?}", engine.budgets())
    };
    assert_eq!(provider.as_str(), "failing");
    assert_eq!(budget.remaining, Some(0.0));
    assert_eq!(budget.resets_at, Some(resets_at));
}

#[tokio::test(start_paused = true)]
async fn repeated_failures_open_the_breaker_until_a_probe_succeeds() {
    let failing = Failing::new(vec![server_error(), server_error(), server_error()]);
    let engine = engine(failing.clone());
    outcome(&engine).await;
    outcome(&engine).await;
    // Open: answered without asking.
    assert!(matches!(
        outcome(&engine).await,
        Outcome::Failed(Error::CircuitOpen { until: Some(_) })
    ));
    assert_eq!(failing.calls(), 2);

    // After the cooldown one probe goes through; it fails, so wait again.
    tokio::time::advance(Duration::from_secs(61)).await;
    outcome(&engine).await;
    assert_eq!(failing.calls(), 3);
    assert!(matches!(
        outcome(&engine).await,
        Outcome::Failed(Error::CircuitOpen { .. })
    ));

    // The next probe succeeds and closes it.
    tokio::time::advance(Duration::from_secs(61)).await;
    assert!(matches!(outcome(&engine).await, Outcome::NotFound));
    assert!(matches!(outcome(&engine).await, Outcome::NotFound));
    assert_eq!(failing.calls(), 5);
}

#[tokio::test(start_paused = true)]
async fn a_huge_cooldown_keeps_the_breaker_open_without_panicking() {
    let failing = Failing::new(vec![server_error(), server_error()]);
    let mut policy = ResiliencePolicy::default();
    policy.max_retries = 0;
    policy.breaker_threshold = 2;
    policy.breaker_cooldown = Duration::MAX;
    let engine = Engine::builder()
        .provider(failing.clone(), policy, 0)
        .clock(|| Timestamp::UNIX_EPOCH)
        .build();
    outcome(&engine).await;
    outcome(&engine).await;
    assert!(matches!(
        outcome(&engine).await,
        Outcome::Failed(Error::CircuitOpen { until: Some(_) })
    ));
    assert_eq!(engine.unavailable().len(), 1);
    assert_eq!(failing.calls(), 2);
}

#[tokio::test(start_paused = true)]
async fn views_share_what_the_engine_remembers() {
    let failing = Failing::new(vec![Error::AuthRejected { message: None }]);
    let engine = engine(failing.clone());
    outcome(&engine).await;
    let interactive = engine.with_options(aspero_engine::CallOptions::interactive());
    outcome(&interactive).await;
    assert_eq!(failing.calls(), 1);
}

thread_local! {
    /// The wall clock's seconds since the epoch, moved by hand.
    static WALL: std::cell::Cell<i64> = const { std::cell::Cell::new(0) };
}

fn wall() -> Timestamp {
    Timestamp::from_second(WALL.with(std::cell::Cell::get)).unwrap()
}

/// The monotonic clock stands still while a Mac sleeps: a budget that
/// resets at midnight is there in the morning, however long the lid was
/// closed.
#[tokio::test(start_paused = true)]
async fn a_reset_that_came_while_asleep_has_come() {
    for resets_at in [Some(Timestamp::from_second(600).unwrap()), None] {
        WALL.with(|w| w.set(0));
        let failing = Failing::new(vec![Error::QuotaExhausted { resets_at }]);
        let mut policy = ResiliencePolicy::default();
        policy.max_retries = 0;
        let engine = Engine::builder()
            .provider(failing.clone(), policy, 0)
            .clock(wall)
            .build();
        outcome(&engine).await;
        outcome(&engine).await;
        assert_eq!(failing.calls(), 1);
        // Asleep: hours pass by the wall clock alone.
        WALL.with(|w| w.set(8 * 3600));
        assert!(engine.unavailable().is_empty());
        assert!(matches!(outcome(&engine).await, Outcome::NotFound));
    }
}

/// A reset passed by the time its answer was read isn't an unknown one,
/// waited out an hour.
#[tokio::test(start_paused = true)]
async fn a_reset_just_passed_is_waited_out_a_moment() {
    let resets_at = Timestamp::UNIX_EPOCH - jiff::SignedDuration::from_millis(20);
    let failing = Failing::new(vec![Error::QuotaExhausted {
        resets_at: Some(resets_at),
    }]);
    let engine = engine(failing.clone());
    outcome(&engine).await;
    tokio::time::advance(Duration::from_secs(2)).await;
    assert!(matches!(outcome(&engine).await, Outcome::NotFound));
}

/// Answers each request `after` it's sent.
struct Late(Duration);

#[async_trait]
impl aspero_core::HttpClient for Late {
    async fn send(&self, _: aspero_core::HttpRequest) -> Result<aspero_core::HttpResponse> {
        tokio::time::sleep(self.0).await;
        let now = Timestamp::UNIX_EPOCH;
        Ok(aspero_core::HttpResponse::new(200, vec![], vec![], now))
    }
}

/// Asks its paced client once a lookup.
struct Queueing(Capabilities, aspero_engine::transport::Paced);

#[async_trait]
impl Provider for Queueing {
    fn id(&self) -> ProviderId {
        ProviderId::from_static("queueing")
    }

    fn capabilities(&self) -> &Capabilities {
        &self.0
    }

    async fn lookup(&self, ids: &[WorkId], _: FieldSet) -> Result<Response<Vec<Lookup>>> {
        use aspero_core::HttpClient;
        self.1
            .send(aspero_core::HttpRequest::get("http://x"))
            .await?;
        let missing = |id: &WorkId| Lookup {
            id: id.clone(),
            record: None,
        };
        Ok(Response::new(ids.iter().map(missing).collect()))
    }
}

/// Six impatient callers at once, one request at a time, each answered
/// `after`: whether the breaker opened.
async fn opened_by_six_at_once(after: Duration) -> bool {
    let mut caps = Capabilities::default();
    caps.lookup_kinds = vec![IdKind::Doi];
    caps.max_batch = 1;
    let http =
        aspero_engine::transport::Paced::new("queueing", Arc::new(Late(after)), Duration::ZERO)
            .max_in_flight(1);
    let engine = Engine::builder()
        .provider(
            Arc::new(Queueing(caps, http)),
            ResiliencePolicy::default(),
            0,
        )
        .build()
        .with_options(aspero_engine::CallOptions::interactive());
    let ids: Vec<WorkId> = (0..6)
        .map(|i| format!("10.1234/{i}").parse().unwrap())
        .collect();
    let lookups = ids
        .iter()
        .map(|id| engine.lookup(std::slice::from_ref(id), FieldSet::DEFAULT));
    futures::future::join_all(lookups).await;
    engine
        .unavailable()
        .iter()
        .any(|(_, e)| matches!(e, Error::CircuitOpen { .. }))
}

/// Time run out waiting behind others here says nothing of the source.
#[tokio::test(start_paused = true)]
async fn waiting_in_a_queue_does_not_open_the_breaker() {
    // One is answered at 7 s; the next is cut a second after it's sent, and
    // the rest unsent.
    assert!(!opened_by_six_at_once(Duration::from_secs(7)).await);
}

/// As [`Failing`], with single lookups free, as OpenAlex's are.
fn single_free(errors: Vec<Error>) -> Arc<Failing> {
    let mut failing = Arc::into_inner(Failing::new(errors)).unwrap();
    failing.caps.max_free_batch = 1;
    Arc::new(failing)
}

async fn three(engine: &Engine) -> Vec<Outcome> {
    let ids = ["10.1234/a", "10.1234/b", "10.1234/c"].map(|s| s.parse::<WorkId>().unwrap());
    let report = engine.lookup(&ids, FieldSet::DEFAULT).await;
    let first = |r: &aspero_engine::LookupResult| r.attempts[0].outcome.clone();
    report.results.iter().map(first).collect()
}

/// A quota spent on a batch stops what's paid; what's free goes on, one at
/// a time (#340).
#[tokio::test(start_paused = true)]
async fn free_lookups_go_on_past_a_spent_quota() {
    let failing = single_free(vec![Error::QuotaExhausted { resets_at: None }]);
    let engine = engine(failing.clone());
    let found = three(&engine).await;
    assert!(
        found.iter().all(|o| matches!(o, Outcome::NotFound)),
        "{found:?}"
    );
    assert_eq!(failing.calls(), 4, "the batch, then each");
    three(&engine).await;
    assert_eq!(failing.calls(), 7, "no batch tried again");
    assert_eq!(engine.unavailable().len(), 1, "paid calls are refused");
}

/// Refused a free lookup too, it's asked nothing more until the reset.
#[tokio::test(start_paused = true)]
async fn a_free_lookup_refused_for_the_quota_stops_them_all() {
    let spent = || Error::QuotaExhausted { resets_at: None };
    let failing = single_free(vec![spent(), spent()]);
    let engine = engine(failing.clone());
    for _ in 0..3 {
        let refused = three(&engine).await;
        assert!(
            refused
                .iter()
                .all(|o| matches!(o, Outcome::Failed(Error::QuotaExhausted { .. }))),
            "{refused:?}"
        );
        outcome(&engine).await;
    }
    assert_eq!(failing.calls(), 2);
    tokio::time::advance(Duration::from_secs(3601)).await;
    three(&engine).await;
    assert_eq!(failing.calls(), 3, "a batch again");
}
