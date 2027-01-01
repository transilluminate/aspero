//! Resolve one work for a relation search or a page of references.

use aspero_core::{ErrorKind, FieldSet, IdKind, OpenAlexId, ProviderId, Usage, WorkId};

use super::OPENALEX;
use crate::{Engine, EngineError, Outcome};

impl Engine {
    /// Follow alternate identifiers until we have the OpenAlex work id.
    /// A fallback record can supply an alias, but cannot settle a failed
    /// request to OpenAlex.
    pub(crate) async fn openalex_work(
        &self,
        id: &str,
        usage: &mut Vec<(ProviderId, Usage)>,
    ) -> Result<OpenAlexId, EngineError> {
        let unresolved = |reason: String, kind| EngineError::Unresolved {
            id: id.to_owned(),
            reason,
            kind,
            provider: None,
            error: None,
        };
        let work: WorkId = id
            .parse()
            .map_err(|e: aspero_core::IdError| unresolved(e.to_string(), ErrorKind::InvalidId))?;
        if let WorkId::OpenAlex(w) = work {
            return Ok(w);
        }
        let mut asked = vec![work];
        let mut failure = None;
        loop {
            let next = asked.last().expect("at least the original identifier");
            let report = self
                .lookup(std::slice::from_ref(next), FieldSet::DEFAULT)
                .await;
            for (provider, u) in &report.usage {
                crate::add_usage(usage, provider, *u);
            }
            let result = &report.results[0];
            // A definitive miss can settle a failed lookup of this id,
            // but not a failure looking up a different alias.
            if !result.is_not_found() {
                for attempt in &result.attempts {
                    if let Outcome::Failed(e) = &attempt.outcome
                        && (attempt.provider.as_str() == OPENALEX
                            || (result.record.is_none() && failure.is_none()))
                    {
                        failure = Some(EngineError::Unresolved {
                            id: id.to_owned(),
                            reason: format!("the lookup failed: {e}"),
                            kind: e.kind(),
                            provider: Some(attempt.provider.clone()),
                            error: Some(Box::new(e.clone())),
                        });
                    }
                }
            }
            let Some(record) = &result.record else {
                return Err(failure.unwrap_or_else(|| match result.unsupported() {
                    Some(reason) => unresolved(reason, ErrorKind::Unsupported),
                    None => unresolved("no such work found".into(), ErrorKind::NotFound),
                }));
            };
            if let Some(WorkId::OpenAlex(w)) = super::openalex_id(record) {
                return Ok(*w);
            }
            let other = record
                .ids
                .iter()
                .find(|i| matches!(i.kind(), IdKind::Doi | IdKind::Pmid) && !asked.contains(i));
            let Some(other) = other else {
                return Err(failure.unwrap_or_else(|| {
                    unresolved("OpenAlex has no record of it".into(), ErrorKind::NotFound)
                }));
            };
            asked.push(other.clone());
        }
    }
}
