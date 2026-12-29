//! The sessions each key has open: who opened them, how many a key may
//! have, and which ends to make room for another.
//!
//! A key at its limit ([`HttpConfig::max_sessions_per_key`]) opening
//! another has the one it has left idle longest ended, if it's been idle
//! for [`HttpConfig::session_min_idle`] with no request in flight: a client
//! that went away without closing its session, usually. With none idle that
//! long, the new one is refused (429). The host hears of both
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

/// A session's requests: how many are in flight, and when the last began
/// or ended.
struct Use(Mutex<(usize, Instant)>);

impl Use {
    fn new() -> Self {
        Use(Mutex::new((0, Instant::now())))
    }

    /// A request began or ended.
    fn change(&self, in_flight: impl FnOnce(usize) -> usize) {
        let mut used = lock(&self.0);
        *used = (in_flight(used.0), Instant::now());
    }

    /// How long it's been idle at `now`; `None` with a request in flight.
    fn idle(&self, now: Instant) -> Option<Duration> {
        let (in_flight, last) = *lock(&self.0);
        (in_flight == 0).then(|| now.saturating_duration_since(last))
    }
}

/// A session's request in flight, until its response has been sent.
pub(super) struct InFlight(Arc<Use>);

impl InFlight {
    fn new(used: &Arc<Use>) -> Self {
        used.change(|in_flight| in_flight + 1);
        InFlight(used.clone())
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

/// A place held for a session a key is opening, until its owner is on
/// record.
pub(super) struct Opening<'a> {
    sessions: &'a Sessions,
    key_id: String,
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        let mut opening = lock(&self.sessions.opening);
        if let Some(n) = opening.get_mut(&self.key_id) {
            *n -= 1;
            if *n == 0 {
                opening.remove(&self.key_id);
            }
        }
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
    /// The one that was idle when it asked no longer is: the new one is
    /// ending instead.
    Refused,
}

pub(super) struct Sessions {
    /// The most a key may have open.
    pub(super) limit: usize,
    /// How long one has been idle, at least, to be ended for another.
    min_idle: Duration,
    manager: Arc<LocalSessionManager>,
    owners: Mutex<HashMap<String, Owner>>,
    /// Sessions each key (by id) is opening: not yet in `owners`. Locked
    /// after `owners`, when both are.
    opening: Mutex<HashMap<String, usize>>,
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
            opening: Mutex::default(),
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

    /// Holds a place for a session the key `key_id` may open, unless it has
    /// as many as it may open or opening, and too few idle to make room.
    pub(super) async fn place(&self, key_id: &str) -> Option<Opening<'_>> {
        let live = self.manager.sessions.read().await;
        let mut owners = lock(&self.owners);
        // Sessions that ended on their own (idle) don't count.
        owners.retain(|id, _| live.contains_key(id.as_str()));
        drop(live);
        let now = Instant::now();
        let open = owners.values().filter(|o| o.counts(key_id)).count();
        let idle = owners
            .values()
            .filter(|o| o.counts(key_id) && o.used.idle(now).is_some_and(|t| t >= self.min_idle))
            .count();
        let mut opening = lock(&self.opening);
        let n = opening.get(key_id).copied().unwrap_or(0);
        // Each beyond the limit needs an idle one to end for it.
        if open + n >= self.limit + idle {
            return None;
        }
        opening.insert(key_id.to_owned(), n + 1);
        Some(Opening {
            sessions: self,
            key_id: key_id.to_owned(),
        })
    }

    /// Records that `credential`'s key opened the session `id`, in the
    /// place held for it, and ends the key's longest idle one if that's one
    /// too many. Only now, not when the place was held: a request outside a
    /// session that opened none ends none.
    pub(super) fn opened(
        &self,
        id: &str,
        credential: &Credential,
        opening: Option<Opening<'_>>,
    ) -> Fit {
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
        // On record, so no longer opening: counted once.
        drop(opening);
        // Forget sessions that ended on their own (idle).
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
            .filter_map(|(i, o)| Some((o.used.idle(now)?, i.clone())))
            .filter(|(idle, _)| *idle >= self.min_idle)
            .max();
        let (fit, ends) = match longest {
            Some((idle, ends)) => (Fit::InPlaceOf(idle), ends),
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
    async fn open(sessions: &Sessions, key: &Credential) -> Option<(String, Fit)> {
        let opening = sessions.place(&key.key.id).await?;
        // Its transport isn't used: dropping it leaves the session listed.
        let (id, _transport) = sessions.manager.create_session().await.unwrap();
        let fit = sessions.opened(&id, key, Some(opening));
        Some((id.to_string(), fit))
    }

    /// The session `id`, last used `secs` ago.
    fn leave_idle(sessions: &Sessions, id: &str, secs: u64) {
        let ago = Instant::now().checked_sub(Duration::from_secs(secs));
        lock(&lock(&sessions.owners)[id].used.0).1 = ago.unwrap();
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

    #[tokio::test]
    async fn the_longest_idle_session_makes_room() {
        let (sessions, key, other) = (sessions(3), credential("k"), credential("other"));
        let mut ids = Vec::new();
        for _ in 0..3 {
            let (id, fit) = open(&sessions, &key).await.unwrap();
            assert_eq!(fit, Fit::Room);
            ids.push(id);
        }
        // Another key's, idle longer than any, isn't touched.
        let (theirs, _) = open(&sessions, &other).await.unwrap();
        leave_idle(&sessions, &theirs, 200);
        // All used lately: refused, and nothing held.
        leave_idle(&sessions, &ids[0], 29);
        assert!(open(&sessions, &key).await.is_none());
        assert!(lock(&sessions.opening).is_empty());

        leave_idle(&sessions, &ids[0], 40);
        leave_idle(&sessions, &ids[1], 90);
        let (new, fit) = open(&sessions, &key).await.unwrap();
        assert!(matches!(fit, Fit::InPlaceOf(idle) if idle.as_secs() == 90));
        gone(&sessions, &ids[1]).await;
        for id in [&ids[0], &ids[2], &new] {
            assert!(matches!(sessions.enter(id, &key), Entry::Its(_)), "{id}");
        }
        assert!(matches!(sessions.enter(&theirs, &other), Entry::Its(_)));
        assert!(matches!(sessions.enter(&theirs, &key), Entry::Closed));
    }

    #[tokio::test]
    async fn a_session_with_a_request_in_flight_isnt_idle() {
        let (sessions, key) = (sessions(1), credential("k"));
        let (id, _) = open(&sessions, &key).await.unwrap();
        let Entry::Its(in_flight) = sessions.enter(&id, &key) else {
            panic!("its own session");
        };
        let body = in_flight.until_sent(Full::new(Bytes::from("answer")).boxed());
        leave_idle(&sessions, &id, 90);
        // A tool running long, its answer not yet sent.
        assert!(open(&sessions, &key).await.is_none());
        assert_eq!(body.collect().await.unwrap().to_bytes(), "answer");
        // Idle from when it was sent.
        assert!(open(&sessions, &key).await.is_none());
        leave_idle(&sessions, &id, 31);
        assert!(open(&sessions, &key).await.is_some());
    }

    #[tokio::test]
    async fn a_place_not_taken_ends_no_session() {
        let (sessions, key) = (sessions(1), credential("k"));
        let (id, _) = open(&sessions, &key).await.unwrap();
        leave_idle(&sessions, &id, 90);
        // One idle makes room for one, not two at once.
        let opening = sessions.place("k").await.unwrap();
        assert!(sessions.place("k").await.is_none());
        drop(opening);
        assert!(matches!(sessions.enter(&id, &key), Entry::Its(_)));
    }

    #[tokio::test]
    async fn a_session_used_again_while_another_opens_stays() {
        let (sessions, key) = (sessions(1), credential("k"));
        let (id, _) = open(&sessions, &key).await.unwrap();
        leave_idle(&sessions, &id, 90);
        let opening = sessions.place("k").await.unwrap();
        drop(sessions.enter(&id, &key));
        let (new, _transport) = sessions.manager.create_session().await.unwrap();
        assert_eq!(sessions.opened(&new, &key, Some(opening)), Fit::Refused);
        assert!(matches!(sessions.enter(&new, &key), Entry::Closed));
        assert!(matches!(sessions.enter(&id, &key), Entry::Its(_)));
        gone(&sessions, &new).await;
    }
}
