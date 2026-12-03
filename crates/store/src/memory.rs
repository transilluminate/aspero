//! A [`Cache`] in memory, bounded: for a page or a process that keeps no
//! file. It answers as [`SqliteCache`](crate::SqliteCache) does (a record
//! by every identifier it asserts, the newer of a record and a miss, a
//! search by its exact query) and forgets the least recently used answers
//! once their size passes its bound.

use std::collections::HashMap;
use std::sync::{Mutex, PoisonError};

use aspero_core::{Page, ProviderId, SearchQuery, SourceRecord, WorkId};
use jiff::Timestamp;

use crate::cache::{Cache, CachedLookup, Entry};
use crate::{Direction, Edges, Result};

/// What a miss or an identifier's link is counted as: its key and a
/// little more.
const SMALL: usize = 96;

/// Answers kept in memory, up to a bound in bytes (each answer counted as
/// its JSON's length); past it, the least recently used go first.
pub struct MemoryCache {
    bound: usize,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// Records by provider and native id.
    records: HashMap<(ProviderId, String), Slot<SourceRecord>>,
    /// Each identifier a record asserts, to its native id.
    ids: HashMap<(ProviderId, String), String>,
    /// Cached "not found" answers: when stored, and when last used.
    misses: HashMap<(ProviderId, String), (Timestamp, u64)>,
    /// Search pages by provider and query (as JSON).
    searches: HashMap<(ProviderId, String), Slot<Page>>,
    edges: HashMap<(Direction, String), Slot<Edges>>,
    /// The bytes counted.
    size: usize,
    /// A clock of uses, for least recently used.
    tick: u64,
}

/// An answer to forget, by its map and key.
enum Key {
    Record((ProviderId, String)),
    Miss((ProviderId, String)),
    Search((ProviderId, String)),
    Edges((Direction, String)),
}

struct Slot<T> {
    value: T,
    stored_at: Timestamp,
    size: usize,
    used: u64,
}

impl MemoryCache {
    /// A cache of at most `bound` bytes.
    pub fn new(bound: usize) -> Self {
        MemoryCache {
            bound,
            state: Mutex::new(State::default()),
        }
    }

    /// The bytes held now, as counted.
    pub fn size(&self) -> usize {
        self.lock().size
    }

    /// Forgets everything.
    pub fn clear(&self) {
        *self.lock() = State::default();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn json_len<T: serde::Serialize>(value: &T) -> Result<usize> {
    Ok(serde_json::to_vec(value)?.len())
}

impl State {
    fn use_tick(&mut self) -> u64 {
        self.tick += 1;
        self.tick
    }

    /// Forgets the least recently used answers until at most `bound`
    /// bytes are held.
    fn shrink(&mut self, bound: usize) {
        if self.size <= bound {
            return;
        }
        let mut all: Vec<(u64, Key)> = Vec::new();
        all.extend(
            self.records
                .iter()
                .map(|(k, s)| (s.used, Key::Record(k.clone()))),
        );
        all.extend(self.misses.iter().map(|(k, m)| (m.1, Key::Miss(k.clone()))));
        all.extend(
            self.searches
                .iter()
                .map(|(k, s)| (s.used, Key::Search(k.clone()))),
        );
        all.extend(
            self.edges
                .iter()
                .map(|(k, s)| (s.used, Key::Edges(k.clone()))),
        );
        all.sort_unstable_by_key(|(used, _)| *used);
        for (_, key) in all {
            if self.size <= bound {
                break;
            }
            let freed = match key {
                Key::Record(k) => self.records.remove(&k).map_or(0, |s| s.size),
                Key::Miss(k) => self.misses.remove(&k).map_or(0, |_| SMALL),
                Key::Search(k) => self.searches.remove(&k).map_or(0, |s| s.size),
                Key::Edges(k) => self.edges.remove(&k).map_or(0, |s| s.size),
            };
            self.size = self.size.saturating_sub(freed);
        }
        // Identifiers whose record has gone.
        let records = &self.records;
        let before = self.ids.len();
        self.ids
            .retain(|(p, _), native| records.contains_key(&(p.clone(), native.clone())));
        self.size = self.size.saturating_sub((before - self.ids.len()) * SMALL);
    }
}

impl Cache for MemoryCache {
    fn get_lookups(
        &self,
        provider: &ProviderId,
        ids: &[WorkId],
    ) -> Result<Vec<Option<CachedLookup>>> {
        let mut state = self.lock();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            let key = (provider.clone(), id.to_string());
            let tick = state.use_tick();
            let native = state.ids.get(&key).cloned();
            let found = native.and_then(|native| {
                let slot = state.records.get_mut(&(provider.clone(), native))?;
                slot.used = tick;
                Some((slot.value.clone(), slot.stored_at))
            });
            let missed = state.misses.get_mut(&key).map(|m| {
                m.1 = tick;
                m.0
            });
            // The newer answer wins if both exist.
            out.push(match (found, missed) {
                (Some((_, found_at)), Some(missed_at)) if missed_at > found_at => Some(Entry {
                    value: None,
                    stored_at: missed_at,
                }),
                (Some((record, at)), _) => Some(Entry {
                    value: Some(record),
                    stored_at: at,
                }),
                (None, Some(at)) => Some(Entry {
                    value: None,
                    stored_at: at,
                }),
                (None, None) => None,
            });
        }
        Ok(out)
    }

    fn put_lookups(
        &self,
        provider: &ProviderId,
        answers: &[(&WorkId, Option<&SourceRecord>)],
        at: Timestamp,
    ) -> Result<()> {
        // Sized before the lock is taken.
        let mut sized = Vec::with_capacity(answers.len());
        for (requested, record) in answers {
            let found = match record {
                Some(record) => Some((*record, json_len(record)?)),
                None => None,
            };
            sized.push((*requested, found));
        }
        let mut state = self.lock();
        for (requested, found) in sized {
            let tick = state.use_tick();
            let Some((record, size)) = found else {
                let key = (provider.clone(), requested.to_string());
                if state.misses.insert(key, (at, tick)).is_none() {
                    state.size += SMALL;
                }
                continue;
            };
            // A record without any identifier can't be found again.
            let Some(native) = record.native_id().map(ToString::to_string) else {
                continue;
            };
            let slot = Slot {
                value: record.clone(),
                stored_at: at,
                size,
                used: tick,
            };
            let key = (provider.clone(), native.clone());
            if let Some(old) = state.records.insert(key, slot) {
                state.size -= old.size;
            }
            state.size += size;
            let ids = record
                .ids
                .iter()
                .map(ToString::to_string)
                .chain([requested.to_string()]);
            for work_id in ids {
                let key = (provider.clone(), work_id);
                if state.misses.remove(&key).is_some() {
                    state.size -= SMALL;
                }
                if state.ids.insert(key, native.clone()).is_none() {
                    state.size += SMALL;
                }
            }
        }
        state.shrink(self.bound);
        Ok(())
    }

    fn get_search(
        &self,
        provider: &ProviderId,
        query: &SearchQuery,
    ) -> Result<Option<Entry<Page>>> {
        let key = (provider.clone(), serde_json::to_string(query)?);
        let mut state = self.lock();
        let tick = state.use_tick();
        Ok(state.searches.get_mut(&key).map(|slot| {
            slot.used = tick;
            Entry {
                value: slot.value.clone(),
                stored_at: slot.stored_at,
            }
        }))
    }

    fn put_search(
        &self,
        provider: &ProviderId,
        query: &SearchQuery,
        page: &Page,
        at: Timestamp,
    ) -> Result<()> {
        let key = (provider.clone(), serde_json::to_string(query)?);
        let size = key.1.len() + json_len(page)?;
        let mut state = self.lock();
        let used = state.use_tick();
        let slot = Slot {
            value: page.clone(),
            stored_at: at,
            size,
            used,
        };
        if let Some(old) = state.searches.insert(key, slot) {
            state.size -= old.size;
        }
        state.size += size;
        state.shrink(self.bound);
        Ok(())
    }

    fn get_edges(
        &self,
        direction: Direction,
        works: &[WorkId],
    ) -> Result<Vec<Option<Entry<Edges>>>> {
        let mut state = self.lock();
        let mut out = Vec::with_capacity(works.len());
        for work in works {
            let tick = state.use_tick();
            out.push(
                state
                    .edges
                    .get_mut(&(direction, work.to_string()))
                    .map(|slot| {
                        slot.used = tick;
                        Entry {
                            value: slot.value.clone(),
                            stored_at: slot.stored_at,
                        }
                    }),
            );
        }
        Ok(out)
    }

    fn put_edges(
        &self,
        direction: Direction,
        edges: &[(&WorkId, &Edges)],
        at: Timestamp,
    ) -> Result<()> {
        let mut sized = Vec::with_capacity(edges.len());
        for (work, links) in edges {
            sized.push((work.to_string(), *links, SMALL + json_len(&links.ids)?));
        }
        let mut state = self.lock();
        for (work, links, size) in sized {
            let used = state.use_tick();
            let slot = Slot {
                value: links.clone(),
                stored_at: at,
                size,
                used,
            };
            if let Some(old) = state.edges.insert((direction, work), slot) {
                state.size -= old.size;
            }
            state.size += size;
        }
        state.shrink(self.bound);
        Ok(())
    }
}
