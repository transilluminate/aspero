//! Request slots per provider, shared between processes using one file.

use std::time::Duration;

use jiff::Timestamp;
#[cfg(not(target_arch = "wasm32"))]
use rusqlite::{OptionalExtension, TransactionBehavior, params};

use crate::Result;
#[cfg(not(target_arch = "wasm32"))]
use crate::SqliteCache;

/// Pacing state, kept apart from the versioned schema: rebuilds keep it,
/// since processes still running depend on it.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) const PACING: &str = "
CREATE TABLE IF NOT EXISTS pacing (
    provider   TEXT PRIMARY KEY,
    next_slot  INTEGER NOT NULL    -- unix milliseconds
);
";

/// A claimed slot further ahead than this means the clock went back (or a
/// process misbehaved): start afresh rather than wait.
#[cfg(not(target_arch = "wasm32"))]
const MAX_AHEAD: Duration = Duration::from_secs(300);

/// Request slots shared between processes, so parallel agents (and any
/// other process using the same file) keep to one rate limit per provider.
pub trait Pacing: Send + Sync {
    /// Claims the next start time for a request to `provider`: `now` if
    /// free, else `interval` after the latest slot anyone claimed.
    fn claim_slot(&self, provider: &str, interval: Duration, now: Timestamp) -> Result<Timestamp>;

    /// Claims a start at `now` if one is due, else says when the next is,
    /// claiming nothing: a caller that waits for it and gives up first
    /// leaves it to the others. Unless implemented, it's claimed ahead
    /// ([`claim_slot`](Self::claim_slot)).
    fn claim_due(&self, provider: &str, interval: Duration, now: Timestamp) -> Result<Slot> {
        self.claim_slot(provider, interval, now).map(Slot::Claimed)
    }
}

/// What [`Pacing::claim_due`] answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    /// The caller's: start then.
    Claimed(Timestamp),
    /// Nobody's yet: ask again then.
    Free(Timestamp),
}

#[cfg(not(target_arch = "wasm32"))]
impl Pacing for SqliteCache {
    fn claim_slot(&self, provider: &str, interval: Duration, now: Timestamp) -> Result<Timestamp> {
        match self.claim(provider, interval, now, true)? {
            Slot::Claimed(at) | Slot::Free(at) => Ok(at),
        }
    }

    fn claim_due(&self, provider: &str, interval: Duration, now: Timestamp) -> Result<Slot> {
        self.claim(provider, interval, now, false)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl SqliteCache {
    /// Claims `provider`'s next slot: one that isn't due yet only if
    /// `ahead`.
    fn claim(
        &self,
        provider: &str,
        interval: Duration,
        now: Timestamp,
        ahead: bool,
    ) -> Result<Slot> {
        let mut conn = self.conn();
        // Take the write lock up front, so claims never interleave.
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let now_ms = now.as_millisecond();
        let next: Option<i64> = tx
            .query_row(
                "SELECT next_slot FROM pacing WHERE provider = ?1",
                params![provider],
                |r| r.get(0),
            )
            .optional()?;
        let most = i64::try_from(MAX_AHEAD.as_millis()).unwrap_or(i64::MAX);
        let slot = next
            .filter(|n| *n - now_ms <= most)
            .map_or(now_ms, |n| n.max(now_ms));
        let at = Timestamp::from_millisecond(slot).unwrap_or(now);
        if slot > now_ms && !ahead {
            return Ok(Slot::Free(at));
        }
        tx.execute(
            "INSERT INTO pacing (provider, next_slot) VALUES (?1, ?2)
             ON CONFLICT (provider) DO UPDATE SET next_slot = excluded.next_slot",
            params![
                provider,
                slot.saturating_add(i64::try_from(interval.as_millis()).unwrap_or(i64::MAX))
            ],
        )?;
        tx.commit()?;
        Ok(Slot::Claimed(at))
    }
}
