//! Finding abstracts across providers.
//!
//! Abstract coverage differs by provider and publisher: OpenAlex lacks them
//! for some publishers, Crossref has them only when the publisher deposited
//! one. So a work found at one provider without an abstract is looked up at
//! the others (by any identifier they accept) until one has it. Lookups are
//! batched per provider, cached, and free at OpenAlex (single works) and
//! Crossref. The abstract keeps its provenance: it is never blended into
//! another provider's record.
//!
//! A notice (a correction, retraction or expression of concern) has no
//! abstract. A provider that reads abstracts off publishers' pages
//! (OpenAlex) sometimes holds one for it anyway, often another item's
//! from the same page, so none is taken for a notice from such a provider
//! ([`Engine::abstract_stands`]); a deposited one (Crossref's, Europe
//! PMC's) is the notice's own text and stands.

use aspero_core::matching::is_notice;
use aspero_core::{Field, ProviderId, SourceRecord, Usage};

use crate::{Engine, EngineError, Outcome, push_new};

/// An abstract and the provider it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Abstract {
    pub text: String,
    pub source: ProviderId,
}

#[derive(Debug, Clone, Default)]
pub struct AbstractsReport {
    /// One per work, in order; `None` where no provider has an abstract,
    /// or none that answered: see `errors`.
    pub found: Vec<Option<Abstract>>,
    /// One list per work, in order: for a work without an abstract, the
    /// providers that failed when asked. One of them may have it, so it's
    /// worth asking again; with none, nobody has it. Of a call past the
    /// cache, also those whose old answer stood in for a new one.
    pub errors: Vec<Vec<EngineError>>,
    pub usage: Vec<(ProviderId, Usage)>,
}

impl Engine {
    /// The abstract for each work: its own record's if present, otherwise
    /// the first other provider's (by priority) that has one, but not, for
    /// a record of the DOI's registry, from a record it overrules (another
    /// work's, #183). Works are
    /// identified by their records' identifiers; pass a record with merged
    /// identifiers to widen the search.
    pub async fn abstracts(&self, works: &[&SourceRecord]) -> AbstractsReport {
        let mut found: Vec<Option<Abstract>> = works
            .iter()
            .map(|r| {
                // One filled in before is still another's.
                let source = (r.work.abstract_source.as_deref())
                    .and_then(ProviderId::parse)
                    .unwrap_or_else(|| r.source.clone());
                non_blank(r.work.abstract_text.clone())
                    .filter(|_| self.abstract_stands(&source, r))
                    .map(|text| Abstract { text, source })
            })
            .collect();
        let mut usage = Vec::new();
        let mut errors: Vec<Vec<EngineError>> = vec![Vec::new(); works.len()];

        for entry in &self.entries {
            if !entry
                .provider
                .capabilities()
                .fields
                .contains(Field::Abstract)
            {
                continue;
            }
            let missing = works
                .iter()
                .copied()
                .enumerate()
                .filter(|(i, _)| found[*i].is_none());
            let id = entry.provider.id();
            let asked = self.ask_about(entry, missing, &mut usage).await;
            let failed = asked
                .failed
                .into_iter()
                .filter_map(|(i, a)| match a.outcome {
                    Outcome::Failed(error) => Some((i, a.provider, error)),
                    _ => None,
                });
            for (i, provider, error) in failed.chain(asked.unrenewed) {
                push_new(&mut errors[i], EngineError::Provider { provider, error });
            }
            for (i, record) in asked.found {
                if self.overruled(&record, works[i])
                    || !self.abstract_stands(&id, works[i])
                    || !self.abstract_stands(&id, &record)
                {
                    continue;
                }
                if let Some(text) = non_blank(record.work.abstract_text) {
                    found[i] = Some(Abstract {
                        text,
                        source: id.clone(),
                    });
                }
            }
        }
        for (errors, found) in errors.iter_mut().zip(&found) {
            if found.is_some() {
                errors.clear();
            }
        }
        AbstractsReport {
            found,
            errors,
            usage,
        }
    }
}

impl Engine {
    /// Whether an abstract from `source` can stand for `record`: not when
    /// the record is a notice and `source` reads abstracts off pages.
    pub(crate) fn abstract_stands(&self, source: &ProviderId, record: &SourceRecord) -> bool {
        let from_pages = self
            .entries
            .iter()
            .any(|e| e.provider.id() == *source && e.provider.capabilities().page_abstracts);
        !(from_pages && is_notice(record))
    }

    /// Clears the abstracts of records that can't stand by
    /// [`abstract_stands`](Self::abstract_stands), as they came from the
    /// provider or the cache, so a cached notice's is dropped too.
    pub(crate) fn drop_notice_abstracts<'a>(
        &self,
        records: impl IntoIterator<Item = &'a mut SourceRecord>,
    ) {
        for record in records {
            if record.work.abstract_text.is_some() && !self.abstract_stands(&record.source, record)
            {
                record.work.abstract_text = None;
            }
        }
    }
}

/// Some deposits carry an empty abstract element; treat it as absent.
fn non_blank(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.trim().is_empty())
}
