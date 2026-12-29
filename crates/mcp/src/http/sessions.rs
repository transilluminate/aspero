//! The sessions each key has open: who opened them, how many a key may
//! have, and which ends to make room for another.
//!
//! A key at its limit ([`HttpConfig::max_sessions_per_key`]) opening
//! another has the one it has left idle longest ended, if it's been idle
//! for [`HttpConfig::session_min_idle`] with no request in flight: a client
//! that went away without closing its session, usually. One that has called
//! no tool goes before any that has: a client reconnecting may open several
//! and keep one. With none idle that long, the new one is refused (429). The host hears of both
//! ([`Host::session_limit`](super::Host::session_limit)).
//!
//! [`HttpConfig::max_sessions_per_key`]: super::HttpConfig::max_sessions_per_key
//! [`HttpConfig::session_min_idle`]: super::HttpConfig::session_min_idle

use std::collections::HashMap;
use std::convert::Infallible;
use std::pin::Pin;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::{Response, StatusCode};
use http_body_util::{BodyExt, Full};
use hyper::body::{Frame, SizeHint};
use rmcp::transport::streamable_http_server::SessionManager;
use rmcp::transport::streamable_http_server::session::local::LocalSessionManager;

use super::auth::Credential;
use super::{Body, PATH};

/// Who opened a session, so only that key uses it, and when they last did.
struct Owner {
    key_id: String,
    digest: [u8; 32],
    used: Arc<Use>,
    /// Being ended to make room: it takes no more requests, and doesn't
    /// count towards the limit.
    ending: bool,
}

/// A session's requests.
struct Use(Mutex<Used>);

struct Used {
    in_flight: usize,
    /// When the last began or ended.
    last: Instant,
    /// Whether any called a tool.
    called: bool,
}

impl Use {
    fn new() -> Self {
        Use(Mutex::new(Used {
            in_flight: 0,
            last: Instant::now(),
            called: false,
        }))
    }

    /// A request began or ended.
    fn change(&self, in_flight: impl FnOnce(usize) -> usize) {
        let mut used = lock(&self.0);
        used.in_flight = in_flight(used.in_flight);
        used.last = Instant::now();
    }

    fn called(&self) -> bool {
        lock(&self.0).called
    }

    /// How long it's been idle at `now`; `None` with a request in flight.
    fn idle(&self, now: Instant) -> Option<Duration> {
        let used = lock(&self.0);
        (used.in_flight == 0).then(|| now.saturating_duration_since(used.last))
    }
}

/// The session a request is in, put in its HTTP extensions for the handler
/// to say what it did there.
#[derive(Clone)]
pub(crate) struct InSession(Arc<Use>);

impl InSession {
    /// The request calls a tool.
    pub(crate) fn calls_a_tool(&self) {
        lock(&self.0.0).called = true;
    }
}

/// A session's request in flight, until its response has been sent.
pub(super) struct InFlight(Arc<Use>);

impl InFlight {
    fn new(used: &Arc<Use>) -> Self {
        used.change(|in_flight| in_flight + 1);
        InFlight(used.clone())
    }

    pub(super) fn session(&self) -> InSession {
        InSession(self.0.clone())
    }

    /// `body`, the request in flight until it ends: a tool's answer is
    /// streamed once the tool is done.
    pub(super) fn until_sent(self, body: Body) -> Body {
        Sending {
            body,
            _in_flight: self,
        }
        .boxed()
    }
}

impl Drop for InFlight {
    fn drop(&mut self) {
        self.0.change(|in_flight| in_flight - 1);
    }
}

/// A response's body, its request in flight as long as it lives.
struct Sending {
    body: Body,
    _in_flight: InFlight,
}

impl hyper::body::Body for Sending {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        Pin::new(&mut self.body).poll_frame(cx)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// What came of a request naming a session.
pub(super) enum Entry {
    /// The key's own.
    Its(InFlight),
    /// Not on record: the transport says what it is.
    Unknown,
    /// Another key's, or ending: as if there were none.
    Closed,
}

/// How a session just opened fits the key's limit.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Fit {
    Room,
    /// In place of one idle this long, now ending.
    InPlaceOf(Duration),
    /// None idle long enough: the new one is ending instead.
    Refused,
}

pub(super) struct Sessions {
    /// The most a key may have open.
    pub(super) limit: usize,
    /// How long one has been idle, at least, to be ended for another.
    min_idle: Duration,
    manager: Arc<LocalSessionManager>,
    owners: Mutex<HashMap<String, Owner>>,
}

impl Sessions {
    pub(super) fn new(
        limit: usize,
        min_idle: Duration,
        manager: Arc<LocalSessionManager>,
    ) -> Sessions {
        Sessions {
            limit,
            min_idle,
            manager,
            owners: Mutex::default(),
        }
    }

    /// A request of `credential`'s key in the session `id`.
    pub(super) fn enter(&self, id: &str, credential: &Credential) -> Entry {
        match lock(&self.owners).get(id) {
            None => Entry::Unknown,
            Some(o)
                if o.ending || o.key_id != credential.key.id || o.digest != credential.digest =>
            {
                Entry::Closed
            }
            Some(o) => Entry::Its(InFlight::new(&o.used)),
        }
    }

    /// Records that `credential`'s key opened the session `id`, and if
    /// that's one too many ends another for it, or it. Only once it's open:
    /// any other request outside a session (`server/discover`) is answered
    /// whatever the key has open, and ends none.
    pub(super) fn opened(&self, id: &str, credential: &Credential) -> Fit {
        let key_id = &credential.key.id;
        let mut owners = lock(&self.owners);
        owners.insert(
            id.to_owned(),
            Owner {
                key_id: key_id.clone(),
                digest: credential.digest,
                used: Arc::new(Use::new()),
                ending: false,
            },
        );
        // Sessions that ended on their own (idle) don't count.
        if let Ok(live) = self.manager.sessions.try_read() {
            owners.retain(|id, _| live.contains_key(id.as_str()));
        }
        if owners.values().filter(|o| o.counts(key_id)).count() <= self.limit {
            return Fit::Room;
        }
        let now = Instant::now();
        let longest = owners
            .iter()
            .filter(|(i, o)| i.as_str() != id && o.counts(key_id))
            .filter_map(|(i, o)| Some((!o.used.called(), o.used.idle(now)?, i.clone())))
            .filter(|(_, idle, _)| *idle >= self.min_idle)
            .max();
        let (fit, ends) = match longest {
            Some((_, idle, ends)) => (Fit::InPlaceOf(idle), ends),
            None => (Fit::Refused, id.to_owned()),
        };
        // Its owner stays on record until it's gone, so no other key takes
        // it over before it closes.
        if let Some(owner) = owners.get_mut(&ends) {
            owner.ending = true;
        }
        drop(owners);
        // On a task of its own: the client asking doesn't wait for it, nor
        // stop it by going away.
        let manager = self.manager.clone();
        tokio::spawn(async move {
            let _ = manager.close_session(&ends.into()).await;
        });
        fit
    }

    /// The client ended the session `id`.
    pub(super) fn closed(&self, id: &str) {
        lock(&self.owners).remove(id);
    }

    /// The sessions on record whose key (its id and hash) isn't `current`.
    pub(super) fn not_of(&self, current: impl Fn(&str, &[u8; 32]) -> bool) -> Vec<String> {
        lock(&self.owners)
            .iter()
            .filter(|(_, o)| !current(&o.key_id, &o.digest))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// 429, saying why: the key has as many sessions open as it may.
    pub(super) fn too_many(&self) -> Response<Body> {
        let message = format!(
            "this key has {} MCP sessions open, the most it may, and none idle for {} seconds: \
             end one (DELETE {PATH} with its Mcp-Session-Id) or let one go idle first",
            self.limit,
            self.min_idle.as_secs(),
        );
        let mut response = Response::new(Full::new(Bytes::from(message)).boxed());
        *response.status_mut() = StatusCode::TOO_MANY_REQUESTS;
        response.headers_mut().insert(
            http::header::CONTENT_TYPE,
            http::HeaderValue::from_static("text/plain; charset=utf-8"),
        );
        response
    }
}

impl Owner {
    /// Whether it's one of the sessions the key `key_id` has open.
    fn counts(&self, key_id: &str) -> bool {
        !self.ending && self.key_id == key_id
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::super::Key;
    use super::*;

    fn credential(id: &str) -> Credential {
        Credential::new(Key {
            id: id.into(),
            name: id.into(),
            scopes: Vec::new(),
            sha256: super::super::sha256_hex(id),
            daily_budget_usd: 1.0,
        })
        .unwrap()
    }

    fn sessions(limit: usize) -> Sessions {
        let manager = Arc::new(LocalSessionManager::default());
        Sessions::new(limit, Duration::from_secs(30), manager)
    }

    /// A session of `key`'s, opened as a request does.
    async fn open(sessions: &Sessions, key: &Credential) -> (String, Fit) {
        // Its transport isn't used: dropping it leaves the session listed.
        let (id, _transport) = sessions.manager.create_session().await.unwrap();
        let fit = sessions.opened(&id, key);
        (id.to_string(), fit)
    }

    /// The session `id`, last used `secs` ago.
    fn leave_idle(sessions: &Sessions, id: &str, secs: u64) {
        let ago = Instant::now().checked_sub(Duration::from_secs(secs));
        lock(&lock(&sessions.owners)[id].used.0).last = ago.unwrap();
    }

    async fn gone(sessions: &Sessions, id: &str) {
        for _ in 0..200 {
            if !sessions.manager.sessions.read().await.contains_key(id) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("{id} is still open");
    }

    fn enter(sessions: &Sessions, id: &str, key: &Credential) -> InFlight {
        match sessions.enter(id, key) {
            Entry::Its(in_flight) => in_flight,
            _ => panic!("{id} isn't open to it"),
        }
    }

    #[tokio::test]
    async fn the_longest_idle_session_makes_room() {
        let (sessions, key, other) = (sessions(3), credential("k"), credential("other"));
        let mut ids = Vec::new();
        for _ in 0..3 {
            let (id, fit) = open(&sessions, &key).await;
            assert_eq!(fit, Fit::Room);
            ids.push(id);
        }
        // Another key's, idle longer than any, isn't touched.
        let (theirs, _) = open(&sessions, &other).await;
        leave_idle(&sessions, &theirs, 200);
        // All used lately: the new one is refused.
        leave_idle(&sessions, &ids[0], 29);
        let (refused, fit) = open(&sessions, &key).await;
        assert_eq!(fit, Fit::Refused);
        assert!(matches!(sessions.enter(&refused, &key), Entry::Closed));
        gone(&sessions, &refused).await;

        leave_idle(&sessions, &ids[0], 40);
        leave_idle(&sessions, &ids[1], 90);
        let (new, fit) = open(&sessions, &key).await;
        assert!(matches!(fit, Fit::InPlaceOf(idle) if idle.as_secs() == 90));
        gone(&sessions, &ids[1]).await;
        for id in [&ids[0], &ids[2], &new] {
            enter(&sessions, id, &key);
        }
        enter(&sessions, &theirs, &other);
        assert!(matches!(sessions.enter(&theirs, &key), Entry::Closed));
    }

    /// An agent reconnecting opens three and keeps one: its leftovers go
    /// before another agent's session, however long that's been idle.
    #[tokio::test]
    async fn a_session_that_called_no_tool_goes_first() {
        let (sessions, key) = (sessions(2), credential("k"));
        let (working, _) = open(&sessions, &key).await;
        let (leftover, _) = open(&sessions, &key).await;
        enter(&sessions, &working, &key).session().calls_a_tool();
        leave_idle(&sessions, &working, 200);
        leave_idle(&sessions, &leftover, 31);
        let (_, fit) = open(&sessions, &key).await;
        assert!(matches!(fit, Fit::InPlaceOf(idle) if idle.as_secs() == 31));
        // With no leftover idle long enough, the working one does.
        let (_, fit) = open(&sessions, &key).await;
        assert!(matches!(fit, Fit::InPlaceOf(idle) if idle.as_secs() == 200));
        gone(&sessions, &working).await;
    }

    #[tokio::test]
    async fn a_session_with_a_request_in_flight_isnt_idle() {
        let (sessions, key) = (sessions(1), credential("k"));
        let (id, _) = open(&sessions, &key).await;
        let in_flight = enter(&sessions, &id, &key);
        let body = in_flight.until_sent(Full::new(Bytes::from("answer")).boxed());
        leave_idle(&sessions, &id, 90);
        // A tool running long, its answer not yet sent.
        assert_eq!(open(&sessions, &key).await.1, Fit::Refused);
        assert_eq!(body.collect().await.unwrap().to_bytes(), "answer");
        // Idle from when it was sent.
        assert_eq!(open(&sessions, &key).await.1, Fit::Refused);
        leave_idle(&sessions, &id, 31);
        assert!(matches!(open(&sessions, &key).await.1, Fit::InPlaceOf(_)));
    }
}
