//! Finding abstracts across providers.
//!
//! Abstract coverage differs by provider and publisher: OpenAlex lacks them
//! for some publishers, Crossref has them only when the publisher deposited
//! one. So a work found at one provider without an abstract is looked up at
//! the others (by any identifier they accept). Lookups are batched per
//! provider, cached, and free at OpenAlex (single works) and Crossref.
//! Those that may know any work are asked at once, so the wait is the
//! slowest one's; the other registries (`DataCite`, doi.org one DOI at a
//! time) only for works Crossref hasn't, as a DOI is registered at one. The abstract keeps its provenance: it is never blended into
//! another provider's record.
//!
//! A notice (a correction, retraction or expression of concern) has no
//! abstract. A provider that reads abstracts off publishers' pages
//! (OpenAlex) sometimes holds one for it anyway, often another item's
//! from the same page, so none is taken for a notice from such a provider
//! ([`Engine::abstract_stands`]); a deposited one (Crossref's, Europe
//! PMC's) is the notice's own text and stands.

use aspero_core::matching::is_notice;
use aspero_core::{Field, IdKind, ProviderId, SourceRecord, Usage};

use crate::{Engine, EngineError, Entry, Outcome, add_usage, push_new};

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

        // The registry and the indexes at once, each asked for the whole
        // list; then the other registries, for the works it hasn't.
        let mut registered: Vec<bool> = works
            .iter()
            .map(|r| self.registers_dois(&r.source) && has_one_doi(r))
            .collect();
        let registry = self.registry().map(|e| e.provider.id());
        let with_abstracts = self.entries.iter().filter(|e| {
            let fields = e.provider.capabilities().fields;
            fields.contains(Field::Abstract)
        });
        let (later, first): (Vec<&Entry>, Vec<&Entry>) = with_abstracts.partition(|e| {
            e.provider.capabilities().registers_dois && Some(e.provider.id()) != registry
        });
        let rounds = std::iter::once(first).chain(later.into_iter().map(|e| vec![e]));
        for round in rounds {
            let asks = round.into_iter().map(|entry| {
                let registers = entry.provider.capabilities().registers_dois;
                let missing: Vec<(usize, &SourceRecord)> = works
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(i, _)| found[*i].is_none() && !(registers && registered[*i]))
                    .collect();
                async move {
                    let mut usage = Vec::new();
                    let asked = self.ask_about(entry, missing, &mut usage).await;
                    (entry, asked, usage)
                }
            });
            let answers = futures::future::join_all(asks.collect::<Vec<_>>()).await;
            // In the sources' order, whichever answered first.
            for (entry, asked, spent) in answers {
                for (provider, u) in spent {
                    add_usage(&mut usage, &provider, u);
                }
                let id = entry.provider.id();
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
                    if entry.provider.capabilities().registers_dois && has_one_doi(works[i]) {
                        registered[i] = true;
                    }
                    if found[i].is_some()
                        || self.overruled(&record, works[i])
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
    /// Whether `source`'s records of DOIs are their registry's
    /// ([`Capabilities::registers_dois`](aspero_core::Capabilities::registers_dois)).
    fn registers_dois(&self, source: &ProviderId) -> bool {
        self.entries
            .iter()
            .any(|e| e.provider.id() == *source && e.provider.capabilities().registers_dois)
    }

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

/// Whether a work has one DOI, so one registry: one with an arXiv id
/// beside its journal's DOI has another's record at `DataCite`.
fn has_one_doi(record: &SourceRecord) -> bool {
    let named = |id: &&aspero_core::WorkId| matches!(id.kind(), IdKind::Doi | IdKind::Arxiv);
    record.ids.iter().filter(named).count() <= 1
}

/// Some deposits carry an empty abstract element; treat it as absent.
fn non_blank(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.trim().is_empty())
}
