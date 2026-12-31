//! A work's references, a page at a time, and their cache (`edges`,
//! `references`).

use aspero_core::{Cursor, FieldSet, IdKind, WorkId};
use aspero_store::{Direction, Edges};

use super::{Coverage, ReferencesPage};
use crate::observe::op;
use crate::{Engine, EngineError, LookupResult, Outcome, Served};

impl Engine {
    /// A page of the works `id` cites: `limit` from `cursor` (from a
    /// previous page's `next_cursor`), each looked up, in batches of up to
    /// 100. `id` is any identifier aspero looks up; it's resolved to an
    /// OpenAlex work as a search's relations are.
    pub async fn references(
        &self,
        id: &str,
        cursor: Option<&Cursor>,
        limit: u32,
    ) -> Result<ReferencesPage, EngineError> {
        let work = Box::pin(self.references_page(id, cursor, limit));
        let input = || id.to_owned();
        self.observed(op::REFERENCES, 1, input, work, crate::observe::kind_of)
            .await
    }

    async fn references_page(
        &self,
        id: &str,
        cursor: Option<&Cursor>,
        limit: u32,
    ) -> Result<ReferencesPage, EngineError> {
        let entry = self.openalex_entry()?;
        let mut usage = Vec::new();
        let start = match cursor {
            None => 0,
            Some(c) => c.0.parse::<usize>().map_err(|_| {
                EngineError::InvalidQuery(format!("not a references cursor: {:?}", c.0).into())
            })?,
        };

        let given: Option<WorkId> = id.parse().ok();
        let cached = given
            .as_ref()
            .filter(|w| w.kind() == IdKind::OpenAlex)
            .and_then(|w| Some((w.clone(), self.cached_references(w)?)));
        let (work, record, references) = if let Some((work, references)) = cached {
            (work, None, Some(references))
        } else {
            let w = self.openalex_work(id, &mut usage).await?;
            let work: WorkId = WorkId::OpenAlex(w.parse().map_err(|e: aspero_core::IdError| {
                EngineError::Unresolved {
                    id: id.to_owned(),
                    reason: e.to_string(),
                    kind: aspero_core::ErrorKind::Decode,
                    provider: None,
                    error: None,
                }
            })?);
            let (attempt, record) = self
                .lookup_at(
                    entry,
                    std::slice::from_ref(&work),
                    FieldSet::DEFAULT,
                    &mut usage,
                )
                .await
                .pop()
                .expect("one answer per id");
            let Some(record) = record else {
                return Err(match attempt.outcome {
                    Outcome::Failed(e) => EngineError::Unresolved {
                        id: id.to_owned(),
                        reason: format!("the lookup failed: {e}"),
                        kind: e.kind(),
                        provider: Some(attempt.provider),
                        error: Some(Box::new(e)),
                    },
                    _ => EngineError::Unresolved {
                        id: id.to_owned(),
                        reason: "OpenAlex has no record of it".into(),
                        kind: aspero_core::ErrorKind::NotFound,
                        provider: None,
                        error: None,
                    },
                });
            };
            // Not a stale record (served when OpenAlex failed): its
            // references would get a new lease.
            let references = record.references.clone();
            if let Some(cited) = &references
                && attempt.served != Served::Stale
            {
                self.remember_references(&[(&work, cited)]);
            }
            (work, Some(record), references)
        };

        let total = references.as_ref().map(Vec::len);
        let coverage = Coverage::of(references.as_deref());
        let page: Vec<WorkId> = references
            .iter()
            .flatten()
            .skip(start)
            .take(limit.max(1) as usize)
            .cloned()
            .collect();
        let answers = if page.is_empty() {
            Vec::new()
        } else {
            self.lookup_at(entry, &page, FieldSet::DEFAULT, &mut usage)
                .await
        };
        let end = start + page.len();
        let next_cursor = total
            .filter(|t| end < *t && !page.is_empty())
            .map(|_| Cursor(end.to_string()));
        let references = page
            .into_iter()
            .zip(answers)
            .map(|(id, (attempt, record))| LookupResult {
                id,
                record,
                attempts: vec![attempt],
                errors: Vec::new(),
            })
            .collect();
        Ok(ReferencesPage {
            work,
            record,
            coverage,
            total,
            references,
            next_cursor,
            usage,
        })
    }

    /// A work's references cached within their time to live (none, past
    /// the cache).
    pub(super) fn cached_references(&self, work: &WorkId) -> Option<Vec<WorkId>> {
        let entry = self
            .cache
            .as_ref()?
            .get_edges(Direction::References, std::slice::from_ref(work))
            .ok()?
            .pop()??;
        let current = self.current(&entry, self.cache_policy.references);
        if current {
            let provider = aspero_core::ProviderId::from_static(super::OPENALEX);
            crate::observe::served(&provider, op::REFERENCES, crate::observe::FromCache::Hit, 1);
        }
        current.then_some(entry.value.ids)
    }

    pub(super) fn remember_references(&self, links: &[(&WorkId, &[WorkId])]) {
        if let Some(cache) = &self.cache {
            let edges: Vec<Edges> = links
                .iter()
                .map(|(_, ids)| Edges::new(ids.to_vec(), true))
                .collect();
            let rows: Vec<(&WorkId, &Edges)> = links.iter().map(|(w, _)| *w).zip(&edges).collect();
            let _ = cache.put_edges(Direction::References, &rows, (self.clock)());
        }
    }
}
