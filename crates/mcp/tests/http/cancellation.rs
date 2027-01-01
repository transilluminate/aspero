//! Cancellation over a real loopback session. The only provider is a replay
//! that blocks its first request until the test releases it.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aspero_core::{HttpClient, HttpRequest, HttpResponse, ResiliencePolicy};
use aspero_engine::Engine;
use aspero_mcp::Tools;
use aspero_mcp::http::{HttpServer, Ledger, MemoryLedger};
use aspero_openalex::{OpenAlex, OpenAlexConfig};
use async_trait::async_trait;
use serde_json::json;
use tokio::sync::Notify;

use super::{Agent, FULL, SOURCES, config, free_port, global_events, is_error, key, today};

#[derive(Default)]
struct Gate {
    first: Notify,
    release: Notify,
    sent: Mutex<Vec<String>>,
}

#[async_trait]
impl HttpClient for Gate {
    async fn send(&self, request: HttpRequest) -> aspero_core::Result<HttpResponse> {
        let first = {
            let mut sent = self.sent.lock().unwrap();
            sent.push(request.url);
            sent.len() == 1
        };
        if first {
            self.first.notify_one();
            self.release.notified().await;
        }
        Ok(aspero_core::testing::response(
            200,
            &[("x-ratelimit-cost-usd", "0.0005")],
            r#"{"meta":{"count":0},"results":[]}"#,
        ))
    }
}

#[derive(Default)]
struct ObservedLedger {
    ledger: MemoryLedger,
    reads: AtomicUsize,
    second: Notify,
    charged: Notify,
}

impl Ledger for ObservedLedger {
    fn spent(&self, key: &str, day: &str) -> Result<f64, String> {
        if self.reads.fetch_add(1, Ordering::SeqCst) == 1 {
            self.second.notify_one();
        }
        self.ledger.spent(key, day)
    }

    fn add(&self, key: &str, day: &str, usd: f64) -> Result<(), String> {
        self.ledger.add(key, day, usd)?;
        self.charged.notify_one();
        Ok(())
    }
}

struct Fixture {
    server: HttpServer,
    gate: Arc<Gate>,
    book: Arc<ObservedLedger>,
}

impl Fixture {
    async fn start(daily: f64, session: f64) -> Self {
        let gate = Arc::new(Gate::default());
        let provider = OpenAlex::new(OpenAlexConfig::default(), gate.clone());
        let engine = Engine::builder()
            .provider(Arc::new(provider), ResiliencePolicy::default(), 0)
            .build();
        let book = Arc::new(ObservedLedger::default());
        let mut config = config(free_port());
        config.keys = vec![key("probe", FULL, &[SOURCES], daily)];
        config.session_budget_usd = session;
        let server = HttpServer::start(Arc::new(Tools::new(engine)), config, None, book.clone())
            .await
            .unwrap();
        Self { server, gate, book }
    }

    fn spent(&self) -> f64 {
        self.book.ledger.spent("probe", &today()).unwrap()
    }
}

async fn cancel(control: &Agent, id: u64) {
    let note = json!({"jsonrpc":"2.0", "method":"notifications/cancelled",
                      "params":{"requestId":id, "reason":"no longer needed"}});
    assert_eq!(control.post(&note).await.status().as_u16(), 202);
}

enum Queued {
    CancelAtKey,
    CancelAtSession,
    Disconnect,
}

async fn queued(case: Queued) {
    let events = global_events();
    let same_session = matches!(case, Queued::CancelAtSession);
    // Each search reserves 0.001. Only one fits the narrower of the
    // two budgets. The actual cost leaves enough for another search.
    let f = if same_session {
        Fixture::start(1.0, 0.0015).await
    } else {
        Fixture::start(0.0015, 1.0).await
    };
    let mut first = Agent::new(f.server.port(), FULL);
    first.initialize().await;
    let mut second = Agent::new(f.server.port(), FULL);
    if same_session {
        second.session.clone_from(&first.session);
    } else {
        second.initialize().await;
    }
    let mut control = Agent::new(f.server.port(), FULL);
    control.session.clone_from(&second.session);
    let id = if same_session { 501 } else { 502 };
    second.id = id - 1;
    let a = tokio::spawn(async move { first.call("search", json!({"text":"first"})).await });
    f.gate.first.notified().await;
    let b = tokio::spawn(async move {
        second
            .request(
                "tools/call",
                json!({"name":"search","arguments":{"text":"queued"}}),
            )
            .await
    });
    f.book.second.notified().await;
    if matches!(case, Queued::Disconnect) {
        // Drop the waiting HTTP client without sending notifications/cancelled.
        b.abort();
        assert!(b.await.unwrap_err().is_cancelled());
        f.gate.release.notify_one();
        assert!(!is_error(&a.await.unwrap()));
        while f.spent() < 0.001 {
            f.book.charged.notified().await;
        }
        assert_eq!(f.spent(), 0.001);
        assert_eq!(f.gate.sent.lock().unwrap().len(), 2);
        f.server.stop().await;
        return;
    }
    cancel(&control, id).await;
    assert_eq!(b.await.unwrap(), (200, None));
    // The stream closes on notification, even if the handler keeps waiting.
    // Require rmcp to finish the handler BEFORE freeing the first reservation.
    let id = id.to_string();
    while !events
        .named("rmcp::service", "dropping response for cancelled request")
        .iter()
        .any(|e| e.field("id") == Some(id.as_str()))
    {
        tokio::task::yield_now().await;
    }
    assert_eq!(f.gate.sent.lock().unwrap().len(), 1);
    assert_eq!(f.spent(), 0.0);
    f.gate.release.notify_one();
    assert!(!is_error(&a.await.unwrap()));
    assert_eq!(f.spent(), 0.0005);
    // No leaked reservation, and no cancelled request ahead of the next one.
    control.id = 600;
    assert!(!is_error(
        &control.call("search", json!({"text":"next"})).await
    ));
    let sent = f.gate.sent.lock().unwrap().clone();
    assert_eq!(sent.len(), 2);
    assert!(sent[0].contains("first") && sent[1].contains("next"));
    assert_eq!(f.spent(), 0.001);
    f.server.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_while_waiting_for_the_key() {
    tokio::time::timeout(Duration::from_secs(10), queued(Queued::CancelAtKey))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_while_waiting_for_the_session() {
    tokio::time::timeout(Duration::from_secs(10), queued(Queued::CancelAtSession))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disconnecting_does_not_cancel_a_queued_call() {
    tokio::time::timeout(Duration::from_secs(10), queued(Queued::Disconnect))
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_after_dispatch_still_charges() {
    tokio::time::timeout(Duration::from_secs(10), async {
        let f = Fixture::start(1.0, 1.0).await;
        let mut agent = Agent::new(f.server.port(), FULL);
        agent.initialize().await;
        let mut control = Agent::new(f.server.port(), FULL);
        control.session.clone_from(&agent.session);
        let id = agent.id + 1;
        let sent = tokio::spawn(async move {
            agent
                .request(
                    "tools/call",
                    json!({"name":"search","arguments":{"text":"first"}}),
                )
                .await
        });
        f.gate.first.notified().await;
        cancel(&control, id).await;
        assert_eq!(sent.await.unwrap(), (200, None));
        // The ping travels through the same session after the notification.
        control.id = 600;
        assert!(control.rpc("ping", json!({})).await.get("result").is_some());
        f.gate.release.notify_one();
        f.book.charged.notified().await;
        assert_eq!(f.spent(), 0.0005);
        let next = control.call("search", json!({"text":"next"})).await;
        assert_eq!(next["structuredContent"]["session"]["spent_usd"], 0.001);
        assert_eq!(f.spent(), 0.001);
        f.server.stop().await;
    })
    .await
    .unwrap();
}
