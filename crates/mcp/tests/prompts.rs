//! The host's prompts end to end (#317), on loopback: listed by scope, got
//! by name with their arguments, checked before the host is asked, and
//! told to every session when they change.

mod common;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use aspero_mcp::http::{
    Activity, Host, HostError, HostOutput, HostPrompt, HostPromptArgument, HostPromptMessage,
    HostTool, HttpConfig, HttpServer, Key, MAX_PROMPT_BYTES, MemoryLedger, PromptRole, StartError,
    sha256_hex,
};
use aspero_mcp::{Caller, Tools};
use async_trait::async_trait;
use common::{source, tools};
use serde_json::{Value, json};

const FULL: &str = "token-full";
const READER: &str = "token-reader";
const READ: &str = "history.read";
const WRITE: &str = "notes.write";

const INVALID_PARAMS: i64 = -32602;
const INTERNAL_ERROR: i64 = -32603;

fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn key(id: &str, token: &str, scopes: &[&str]) -> Key {
    Key {
        id: id.into(),
        name: format!("{id} agent"),
        scopes: scopes.iter().map(|s| (*s).to_owned()).collect(),
        sha256: sha256_hex(token),
        daily_budget_usd: 1.0,
    }
}

fn argument(name: &str, required: bool) -> HostPromptArgument {
    HostPromptArgument {
        name: name.into(),
        description: format!("the {name}"),
        required,
    }
}

fn prompt(name: &str, scope: &str, arguments: Vec<HostPromptArgument>) -> HostPrompt {
    HostPrompt {
        name: name.into(),
        title: format!("Do {name}"),
        description: format!("how to {name}"),
        arguments,
        scope: scope.into(),
    }
}

/// A review workflow any reader may run, and a note-writing one.
fn prompts() -> Vec<HostPrompt> {
    vec![
        prompt(
            "review",
            READ,
            vec![argument("question", true), argument("years", false)],
        ),
        prompt("write_notes", WRITE, Vec::new()),
    ]
}

/// A get as the host was asked it: the name, the arguments, the caller.
type Asked = (String, BTreeMap<String, String>, Caller);

#[derive(Default)]
struct PromptHost {
    prompts: Mutex<Vec<HostPrompt>>,
    asked: Mutex<Vec<Asked>>,
}

impl PromptHost {
    fn new(prompts: Vec<HostPrompt>) -> Arc<Self> {
        Arc::new(PromptHost {
            prompts: Mutex::new(prompts),
            ..PromptHost::default()
        })
    }

    fn asked(&self) -> usize {
        self.asked.lock().unwrap().len()
    }
}

#[async_trait]
impl Host for PromptHost {
    fn tools(&self) -> Vec<HostTool> {
        Vec::new()
    }

    async fn call(&self, name: String, _: String, _: Caller) -> Result<HostOutput, HostError> {
        Err(HostError::NotFound(name))
    }

    fn activity(&self, _: Activity) {}

    fn prompts(&self) -> Vec<HostPrompt> {
        self.prompts.lock().unwrap().clone()
    }

    async fn prompt(
        &self,
        name: String,
        arguments: BTreeMap<String, String>,
        caller: Caller,
    ) -> Result<Vec<HostPromptMessage>, HostError> {
        self.asked
            .lock()
            .unwrap()
            .push((name.clone(), arguments.clone(), caller));
        let say = |role, text: String| HostPromptMessage { role, text };
        match arguments.get("question").map(String::as_str) {
            Some("fail") => Err(HostError::Failed("the library is closed".into())),
            Some("bad") => Err(HostError::InvalidArguments("no such question".into())),
            Some("slow") => {
                tokio::time::sleep(Duration::from_secs(10)).await;
                unreachable!("timed out first")
            }
            Some("long") => Ok(vec![say(
                PromptRole::User,
                "x".repeat(MAX_PROMPT_BYTES + 1),
            )]),
            Some("most") => Ok(vec![
                say(PromptRole::User, "x".repeat(MAX_PROMPT_BYTES - 1)),
                say(PromptRole::Assistant, "y".into()),
            ]),
            Some("none") => Ok(Vec::new()),
            Some(q) => Ok(vec![
                say(PromptRole::User, format!("Review: {q}")),
                say(PromptRole::Assistant, "I'll search first.".into()),
            ]),
            None => Ok(vec![say(PromptRole::User, format!("Run {name}"))]),
        }
    }
}

async fn start(host: &Arc<PromptHost>) -> Result<HttpServer, StartError> {
    let mut config = HttpConfig::default();
    config.port = free_port();
    config.keys = vec![
        key("full", FULL, &["sources", READ, WRITE]),
        key("reader", READER, &[READ]),
    ];
    config.host_timeout = Duration::from_millis(300);
    let tools: Arc<Tools> = Arc::new(tools(vec![source()]));
    let host = host.clone() as Arc<dyn Host>;
    HttpServer::start(tools, config, Some(host), Arc::new(MemoryLedger::default())).await
}

/// An agent: JSON-RPC over HTTP POSTs, answers read from the SSE stream.
struct Agent {
    http: reqwest::Client,
    url: String,
    token: String,
    session: Option<String>,
    id: u64,
}

impl Agent {
    fn new(port: u16, token: &str) -> Self {
        Agent {
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
            url: format!("http://127.0.0.1:{port}/mcp"),
            token: token.into(),
            session: None,
            id: 0,
        }
    }

    async fn post(&self, body: &Value) -> reqwest::Response {
        let mut request = self
            .http
            .post(&self.url)
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json")
            .bearer_auth(&self.token)
            .body(body.to_string());
        if let Some(session) = &self.session {
            request = request
                .header("mcp-session-id", session)
                .header("mcp-protocol-version", "2025-06-18");
        }
        request.send().await.unwrap()
    }

    async fn rpc(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let body = json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params});
        let response = self.post(&body).await;
        assert_eq!(response.status().as_u16(), 200, "{method}");
        if let Some(session) = response.headers().get("mcp-session-id") {
            self.session = Some(session.to_str().unwrap().into());
        }
        let text = response.text().await.unwrap();
        text.lines()
            .filter_map(|l| l.strip_prefix("data:"))
            .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
            .find(|v| v.get("id").is_some())
            .or_else(|| serde_json::from_str(&text).ok())
            .unwrap_or_else(|| panic!("{method}: {text}"))
    }

    async fn initialize(&mut self) -> Value {
        let answer = self
            .rpc(
                "initialize",
                json!({
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": {"name": "test-agent", "version": "1.0"},
                }),
            )
            .await;
        let note = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert_eq!(self.post(&note).await.status().as_u16(), 202);
        answer["result"].clone()
    }

    async fn prompts(&mut self) -> Vec<String> {
        let answer = self.rpc("prompts/list", json!({})).await;
        answer["result"]["prompts"]
            .as_array()
            .unwrap_or_else(|| panic!("{answer}"))
            .iter()
            .map(|p| p["name"].as_str().unwrap().to_owned())
            .collect()
    }

    /// A get's result, or its error (`code`, `message`).
    async fn get(&mut self, name: &str, arguments: Value) -> Result<Value, (i64, String)> {
        let answer = self
            .rpc("prompts/get", json!({"name": name, "arguments": arguments}))
            .await;
        match answer.get("error") {
            Some(e) => Err((
                e["code"].as_i64().unwrap(),
                e["message"].as_str().unwrap().to_owned(),
            )),
            None => Ok(answer["result"].clone()),
        }
    }

    /// Whether `notifications/prompts/list_changed` comes on the session's
    /// GET stream within `wait`.
    async fn told_within(&self, wait: Duration) -> bool {
        let mut response = self
            .http
            .get(&self.url)
            .header("accept", "text/event-stream")
            .header("mcp-session-id", self.session.as_deref().unwrap())
            .header("mcp-protocol-version", "2025-06-18")
            .bearer_auth(&self.token)
            .send()
            .await
            .unwrap();
        let deadline = tokio::time::Instant::now() + wait;
        let mut seen = String::new();
        loop {
            if seen.contains("notifications/prompts/list_changed") {
                return true;
            }
            match tokio::time::timeout_at(deadline, response.chunk()).await {
                Ok(Ok(Some(bytes))) => seen.push_str(&String::from_utf8_lossy(&bytes)),
                _ => return false,
            }
        }
    }
}

#[tokio::test]
async fn prompts_are_declared_and_listed_by_the_keys_scopes() {
    let host = PromptHost::new(prompts());
    let server = start(&host).await.unwrap();
    let mut full = Agent::new(server.port(), FULL);
    let info = full.initialize().await;
    assert_eq!(
        info["capabilities"]["prompts"],
        json!({"listChanged": true})
    );
    let answer = full.rpc("prompts/list", json!({})).await;
    assert_eq!(
        answer["result"]["prompts"][0],
        json!({
            "name": "review",
            "title": "Do review",
            "description": "how to review",
            "arguments": [
                {"name": "question", "description": "the question", "required": true},
                {"name": "years", "description": "the years", "required": false},
            ],
        })
    );
    assert_eq!(full.prompts().await, ["review", "write_notes"]);
    let mut reader = Agent::new(server.port(), READER);
    reader.initialize().await;
    assert_eq!(reader.prompts().await, ["review"]);
    server.stop().await;

    // A host without prompts declares none.
    let host = PromptHost::new(Vec::new());
    let server = start(&host).await.unwrap();
    let mut agent = Agent::new(server.port(), FULL);
    let info = agent.initialize().await;
    assert!(info["capabilities"].get("prompts").is_none(), "{info}");
    assert!(info["capabilities"].get("tools").is_some(), "{info}");
    server.stop().await;
}

#[tokio::test]
async fn a_prompt_comes_with_its_arguments_and_caller() {
    let host = PromptHost::new(prompts());
    let server = start(&host).await.unwrap();
    let mut reader = Agent::new(server.port(), READER);
    reader.initialize().await;
    let result = reader
        .get("review", json!({"question": "Does lactate predict death?"}))
        .await
        .unwrap();
    assert_eq!(result["description"], "how to review");
    assert_eq!(
        result["messages"],
        json!([
            {"role": "user", "content": {"type": "text", "text": "Review: Does lactate predict death?"}},
            {"role": "assistant", "content": {"type": "text", "text": "I'll search first."}},
        ])
    );
    let asked = host.asked.lock().unwrap().clone();
    let (name, arguments, caller) = &asked[0];
    assert_eq!(name, "review");
    assert_eq!(
        arguments,
        &BTreeMap::from([("question".into(), "Does lactate predict death?".into())])
    );
    assert_eq!(caller.key_id.as_deref(), Some("reader"));
    assert_eq!(caller.scopes, [READ]);
    assert_eq!(caller.client.as_deref(), Some("test-agent"));
    server.stop().await;
}

#[tokio::test]
async fn the_name_scope_and_arguments_are_checked_before_the_host_is_asked() {
    let host = PromptHost::new(prompts());
    let server = start(&host).await.unwrap();
    let mut reader = Agent::new(server.port(), READER);
    reader.initialize().await;
    let refused = [
        ("nothing", json!({}), "no prompt named \"nothing\""),
        (
            "write_notes",
            json!({}),
            "this key may not use the prompt write_notes: it needs the scope `notes.write`",
        ),
        ("review", json!({}), "the prompt review needs `question`"),
        (
            "review",
            json!({"question": "q", "topic": "t"}),
            "the prompt review takes no argument `topic`",
        ),
        (
            "review",
            json!({"question": 3}),
            "the prompt review's argument `question` must be a string",
        ),
    ];
    for (name, arguments, said) in refused {
        let (code, message) = reader.get(name, arguments).await.unwrap_err();
        assert_eq!(code, INVALID_PARAMS, "{message}");
        assert!(message.starts_with(said), "{said}: {message}");
    }
    assert_eq!(host.asked(), 0);
    server.stop().await;
}

#[tokio::test]
async fn the_hosts_errors_slowness_and_size_are_errors_never_cuts() {
    let host = PromptHost::new(prompts());
    let server = start(&host).await.unwrap();
    let mut full = Agent::new(server.port(), FULL);
    full.initialize().await;
    let mut get = async |question: &str| full.get("review", json!({"question": question})).await;
    assert_eq!(
        get("bad").await.unwrap_err(),
        (INVALID_PARAMS, "no such question".into())
    );
    assert_eq!(
        get("fail").await.unwrap_err(),
        (INTERNAL_ERROR, "the library is closed".into())
    );
    let (code, message) = get("slow").await.unwrap_err();
    assert_eq!(code, INTERNAL_ERROR);
    assert_eq!(
        message,
        "the app didn't give the prompt review within 0.3 s"
    );
    let (code, message) = get("long").await.unwrap_err();
    assert_eq!(code, INTERNAL_ERROR);
    assert_eq!(
        message,
        "the app's prompt review is 65537 bytes, over the 65536 allowed: the app must shorten it"
    );
    assert_eq!(
        get("none").await.unwrap_err().1,
        "the app gave the prompt review with no messages"
    );
    // At the limit, whole.
    let most = get("most").await.unwrap();
    let text = most["messages"][0]["content"]["text"].as_str().unwrap();
    assert_eq!(text.len(), MAX_PROMPT_BYTES - 1);
    server.stop().await;
}

/// The limit as the issue agreed it, and the docs say: a change is
/// deliberate.
#[test]
fn a_prompt_may_be_64_kib() {
    assert_eq!(MAX_PROMPT_BYTES, 64 * 1024);
}

#[tokio::test]
async fn prompts_may_not_share_a_name_and_changes_are_told() {
    let mut twice = prompts();
    twice.push(prompt("review", WRITE, Vec::new()));
    let host = PromptHost::new(twice);
    let err = start(&host).await.err().expect("a clash");
    assert_eq!(
        err,
        StartError::PromptNameClash {
            name: "review".into()
        }
    );
    assert_eq!(err.to_string(), "two prompts are named \"review\"");

    // Named like a tool is fine: prompts are a namespace of their own.
    let host = PromptHost::new(vec![prompt("search", READ, Vec::new())]);
    let server = start(&host).await.unwrap();
    let mut reader = Agent::new(server.port(), READER);
    reader.initialize().await;
    assert_eq!(reader.prompts().await, ["search"]);

    host.prompts
        .lock()
        .unwrap()
        .push(prompt("summarise", READ, vec![argument("topic", false)]));
    let told = reader.told_within(Duration::from_secs(5));
    let changed = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        server.host_prompts_changed()
    };
    let (told, changed) = tokio::join!(told, changed);
    changed.unwrap();
    assert!(told);
    assert_eq!(reader.prompts().await, ["search", "summarise"]);
    let got = reader.get("summarise", json!({})).await.unwrap();
    assert_eq!(got["messages"][0]["content"]["text"], "Run summarise");

    // A bad change keeps the prompts there were.
    host.prompts
        .lock()
        .unwrap()
        .push(prompt("blank", READ, vec![argument(" ", false)]));
    match server.host_prompts_changed() {
        Err(StartError::Setup(e)) => {
            assert_eq!(e, "host prompt \"blank\": an argument has no name");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(reader.prompts().await, ["search", "summarise"]);
    server.stop().await;
}

#[tokio::test]
async fn a_scope_change_relists_the_keys_prompts() {
    let host = PromptHost::new(prompts());
    let server = start(&host).await.unwrap();
    let mut reader = Agent::new(server.port(), READER);
    reader.initialize().await;
    assert_eq!(reader.prompts().await, ["review"]);
    let told = reader.told_within(Duration::from_secs(5));
    let changed = async {
        tokio::time::sleep(Duration::from_millis(100)).await;
        server.set_keys(vec![
            key("full", FULL, &["sources", READ, WRITE]),
            key("reader", READER, &[READ, WRITE]),
        ]);
    };
    let (told, ()) = tokio::join!(told, changed);
    assert!(told);
    assert_eq!(reader.prompts().await, ["review", "write_notes"]);
    server.stop().await;
}
