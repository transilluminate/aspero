//! Telling open sessions their lists changed: each initialized session's
//! line back to its client, and the notifications sent on it.

use std::sync::PoisonError;

use rmcp::RoleServer;
use rmcp::service::Peer;

use super::auth::Credential;
use super::{NOTIFY_TIMEOUT, Shared};

/// Which lists changed, for [`Shared::lists_changed`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Changed {
    Tools,
    Prompts,
    Both,
}

/// An open session's client, and the key that opened it.
pub(super) struct Listener {
    pub key_id: String,
    pub digest: [u8; 32],
    pub peer: Peer<RoleServer>,
}

impl Shared {
    /// Keeps a session's client, to tell it when its tools change.
    pub(super) fn listen(&self, key: &Credential, peer: Peer<RoleServer>) {
        let mut listeners = self
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        listeners.retain(|l| !l.peer.is_transport_closed());
        listeners.push(Listener {
            key_id: key.key.id.clone(),
            digest: key.digest,
            peer,
        });
    }

    /// Initialized sessions whose clients are still connected.
    pub(super) fn listening(&self) -> usize {
        let mut listeners = self
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        listeners.retain(|l| !l.peer.is_transport_closed());
        listeners.len()
    }

    /// Sends `notifications/tools/list_changed`, or
    /// `notifications/prompts/list_changed`, or both, as `what` says, on
    /// `runtime`, to the open sessions `which` picks (by key id and hash),
    /// without waiting: a slow or gone client holds up no one, and its
    /// errors are ignored.
    pub(super) fn lists_changed(
        &self,
        runtime: &tokio::runtime::Handle,
        what: Changed,
        which: impl Fn(&str, &[u8; 32]) -> bool,
    ) {
        let mut listeners = self
            .listeners
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        listeners.retain(|l| !l.peer.is_transport_closed());
        for listener in listeners.iter().filter(|l| which(&l.key_id, &l.digest)) {
            let peer = listener.peer.clone();
            runtime.spawn(async move {
                if what != Changed::Prompts {
                    let sent =
                        tokio::time::timeout(NOTIFY_TIMEOUT, peer.notify_tool_list_changed());
                    if let Ok(Err(e)) = sent.await {
                        tracing::debug!(target: "aspero::mcp", error = %e, "could not tell a session its tools changed");
                    }
                }
                if what != Changed::Tools {
                    let sent =
                        tokio::time::timeout(NOTIFY_TIMEOUT, peer.notify_prompt_list_changed());
                    if let Ok(Err(e)) = sent.await {
                        tracing::debug!(target: "aspero::mcp", error = %e, "could not tell a session its prompts changed");
                    }
                }
            });
        }
    }
}
