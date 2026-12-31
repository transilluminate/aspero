//! Why a source can't run a search, as data beside the English.

use aspero_core::{QueryPart, Refusal, RefusalReason};

use super::{SearchField, SearchFilter, SearchRelation, SearchSort, StudyKind};

/// Why a source can't run a search: what `searchSupports` says, and the
/// `Failure.refusal` of an `unsupported` search, or of a `badRequest` for a
/// wildcard inside a word.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SearchRefusal {
    /// The source whose reason this is, as `SearchRequest.source` names
    /// it. None when it's no source's: a query with nothing to search by,
    /// or a value that can't be valid.
    pub source: Option<String>,
    pub reason: SearchRefusalReason,
    /// In English, naming the source: "OpenAlex can't combine title and
    /// author with any".
    pub message: String,
    /// No source was named, and none can: this is the first one's reason.
    /// The message says so too (", and no other source can").
    pub no_other_source: bool,
}

/// What a source can't do; new reasons may be added, and come as `other`
/// until then.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SearchRefusalReason {
    /// Search by this field.
    Field { field: SearchField },
    /// Apply this filter. A study kind and `since` have reasons of their
    /// own.
    Filter { filter: SearchFilter },
    /// Tell works of this kind from others.
    StudyKind { kind: StudyKind },
    /// Follow this relation.
    Relation { relation: SearchRelation },
    /// Join these with any. It may take each alone, or some together.
    CombineAny { parts: Vec<SearchPart> },
    /// Leave these out (none): the one, or several together.
    LeaveOut { parts: Vec<SearchPart> },
    /// Require two of this at once.
    RequireTwo { part: SearchPart },
    /// Search for phrases.
    Phrases,
    /// Search for truncated words (`ventilat*`): in this field at all or,
    /// with `inPhrase`, where the word is part of a phrase (it may take one
    /// that isn't).
    Truncation { field: SearchField, in_phrase: bool },
    /// A wildcard inside a word (`wom?n`, `randomi*ed`), which no source
    /// obeys, so none is named: `word`, as written, is the one at fault.
    /// Each spelling can be given instead, in an any.
    WildcardInside { field: SearchField, word: String },
    /// Find works by this kind of identifier, named by its prefix (`doi`,
    /// `arxiv`, `pmid`, `pmcid`, `openalex`, `isbn`, …). It takes others.
    IdentifierKind { kind: String },
    /// Find works by the date it added them (`since`); `paidPlan` if a paid
    /// plan with it would.
    Since { paid_plan: bool },
    /// Sort this way.
    Sort { sort: SearchSort },
    /// Anything else: the message says.
    Other,
}

/// What part of a query a refusal is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SearchPart {
    Field { field: SearchField },
    Filter { filter: SearchFilter },
    Relation { relation: SearchRelation },
}

impl SearchPart {
    fn from_core(part: QueryPart) -> Option<Self> {
        Some(match part {
            QueryPart::Field(f) => SearchPart::Field {
                field: SearchField::from_core(f.filter())?,
            },
            QueryPart::Filter(f) => SearchPart::Filter {
                filter: SearchFilter::from_core(f)?,
            },
            QueryPart::Relation(r) => SearchPart::Relation {
                relation: SearchRelation::from_core(r)?,
            },
            _ => return None,
        })
    }
}

impl SearchRefusalReason {
    /// `None` for one this API can't name yet.
    fn from_core(reason: RefusalReason) -> Option<Self> {
        let parts = |parts: Vec<QueryPart>| -> Vec<SearchPart> {
            parts
                .into_iter()
                .filter_map(SearchPart::from_core)
                .collect()
        };
        Some(match reason {
            RefusalReason::Field(f) => SearchRefusalReason::Field {
                field: SearchField::from_core(f.filter())?,
            },
            RefusalReason::Filter(f) => SearchRefusalReason::Filter {
                filter: SearchFilter::from_core(f)?,
            },
            RefusalReason::StudyKind(k) => SearchRefusalReason::StudyKind {
                kind: StudyKind::from_core(k)?,
            },
            RefusalReason::Relation(r) => SearchRefusalReason::Relation {
                relation: SearchRelation::from_core(r)?,
            },
            RefusalReason::CombineAny(p) => SearchRefusalReason::CombineAny { parts: parts(p) },
            RefusalReason::LeaveOut(p) => SearchRefusalReason::LeaveOut { parts: parts(p) },
            RefusalReason::RequireTwo(p) => SearchRefusalReason::RequireTwo {
                part: SearchPart::from_core(p)?,
            },
            RefusalReason::Phrases => SearchRefusalReason::Phrases,
            RefusalReason::Truncation { field, in_phrase } => SearchRefusalReason::Truncation {
                field: SearchField::from_core(field.filter())?,
                in_phrase,
            },
            RefusalReason::WildcardInside { field, word } => SearchRefusalReason::WildcardInside {
                field: SearchField::from_core(field.filter())?,
                word,
            },
            RefusalReason::IdentifierKind(kind) => SearchRefusalReason::IdentifierKind {
                kind: kind.prefix().to_owned(),
            },
            RefusalReason::Since { paid_plan } => SearchRefusalReason::Since { paid_plan },
            RefusalReason::Sort(s) => SearchRefusalReason::Sort {
                sort: SearchSort::from_core(s)?,
            },
            _ => return None,
        })
    }
}

impl SearchRefusal {
    pub(crate) fn new(source: Option<String>, refusal: Refusal) -> Self {
        SearchRefusal {
            source,
            reason: SearchRefusalReason::from_core(refusal.reason)
                .unwrap_or(SearchRefusalReason::Other),
            message: refusal.message,
            no_other_source: refusal.no_other_source,
        }
    }
}
