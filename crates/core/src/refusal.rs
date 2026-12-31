//! Why a source can't run a search: a [`Refusal`], its reason as data
//! beside the English. A caller can word the reason itself, or act on it
//! (offer another source, say which part of the search to change).

use std::fmt;

use crate::id::IdKind;
use crate::provider::{Filter, Sort};
use crate::query::{FilterValue, QueryNode, Relation, TermField};
use crate::work::StudyKind;

/// Why a source, or any, can't run a search, for a reader and as data.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Refusal {
    pub reason: RefusalReason,
    /// In English, naming the source: "OpenAlex can't combine title and
    /// author with any".
    pub message: String,
    /// No source asked for could, and this is the first one's reason. The
    /// message says so too.
    pub no_other_source: bool,
}

/// What a source can't do ([`Refusal`]).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RefusalReason {
    /// Search by this field.
    Field(TermField),
    /// Apply this filter at all. [`Filter::StudyKind`] and
    /// [`Filter::Since`] have reasons of their own.
    Filter(Filter),
    /// Tell works of this kind from others.
    StudyKind(StudyKind),
    /// Follow this relation.
    Relation(Relation),
    /// Join these with any. It may take each alone, or some together.
    CombineAny(Vec<QueryPart>),
    /// Leave these out (none): the one, or several together.
    LeaveOut(Vec<QueryPart>),
    /// Require two of this at once.
    RequireTwo(QueryPart),
    /// Search for phrases.
    Phrases,
    /// Search for truncated words (`ventilat*`): in this field at all or,
    /// if `in_phrase`, where the word is part of a phrase (it may take one
    /// that isn't).
    Truncation { field: TermField, in_phrase: bool },
    /// No source's fault: `word`, as written, has a wildcard inside it
    /// (`wom?n`, `randomi*ed`), which none obeys. Each spelling can be
    /// given instead, in an any.
    WildcardInside { field: TermField, word: String },
    /// Find works by this kind of identifier. It takes others.
    IdentifierKind(IdKind),
    /// Find works by the date it added them.
    Since {
        /// A paid plan with the source would.
        paid_plan: bool,
    },
    /// Sort this way.
    Sort(Sort),
    /// Anything else: the message says.
    Other,
}

/// What a leaf of a query tree searches by, without its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum QueryPart {
    Field(TermField),
    Filter(Filter),
    Relation(Relation),
}

impl Refusal {
    pub fn new(reason: RefusalReason, message: impl Into<String>) -> Self {
        Refusal {
            reason,
            message: message.into(),
            no_other_source: false,
        }
    }

    /// "`source` can't search by abstract".
    pub fn field(source: &str, field: TermField) -> Self {
        Self::new(
            RefusalReason::Field(field),
            format!("{source} can't search by {}", field.name()),
        )
    }

    /// A leaf (or group) `source` has no way to say: "`source` can't
    /// filter by language" for a filter, else "… can't search by …".
    pub fn node(source: &str, node: &QueryNode) -> Self {
        let verb = match node {
            QueryNode::Filter(_) => "filter",
            _ => "search",
        };
        let reason = match node {
            QueryNode::Term(t) => RefusalReason::Field(t.field),
            QueryNode::Filter(FilterValue::StudyKind(kind)) => RefusalReason::StudyKind(*kind),
            QueryNode::Filter(f) => RefusalReason::Filter(f.filter()),
            QueryNode::Relation(r) => RefusalReason::Relation(r.relation),
            _ => RefusalReason::Other,
        };
        Self::new(
            reason,
            format!("{source} can't {verb} by {}", node.leaf_name()),
        )
    }

    /// A word with a wildcard inside it, refused whatever the source.
    pub(crate) fn wildcard_inside(field: TermField, word: &str) -> Self {
        Self::new(
            RefusalReason::WildcardInside {
                field,
                word: word.to_owned(),
            },
            format!(
                "the {} {word:?}: a wildcard works only as a * ending a word (\"ventilat*\"); \
                 for one inside a word, give each spelling, in an any",
                field.name()
            ),
        )
    }

    /// The first source's refusal, when no other can either.
    #[must_use]
    pub fn and_no_other_source(mut self) -> Self {
        if !self.no_other_source {
            self.message.push_str(", and no other source can");
            self.no_other_source = true;
        }
        self
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// A reason in words alone ([`RefusalReason::Other`]).
impl From<String> for Refusal {
    fn from(message: String) -> Self {
        Self::new(RefusalReason::Other, message)
    }
}

impl QueryNode {
    /// What its leaves search by, each once, in order.
    pub fn parts(&self) -> Vec<QueryPart> {
        let mut parts = Vec::new();
        for leaf in self.leaves() {
            let part = match leaf {
                QueryNode::Term(t) => QueryPart::Field(t.field),
                QueryNode::Filter(f) => QueryPart::Filter(f.filter()),
                QueryNode::Relation(r) => QueryPart::Relation(r.relation),
                _ => continue,
            };
            if !parts.contains(&part) {
                parts.push(part);
            }
        }
        parts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nodes_parts_are_named_once_in_order() {
        let tree = QueryNode::Any(vec![
            QueryNode::term(TermField::Title, "a"),
            QueryNode::All(vec![
                QueryNode::term(TermField::Author, "b"),
                QueryNode::term(TermField::Title, "c"),
            ]),
            QueryNode::filter(FilterValue::HasAbstract),
        ]);
        assert_eq!(
            tree.parts(),
            [
                QueryPart::Field(TermField::Title),
                QueryPart::Field(TermField::Author),
                QueryPart::Filter(Filter::HasAbstract),
            ]
        );
    }

    #[test]
    fn no_other_source_is_said_once() {
        let refusal = Refusal::field("Src", TermField::Abstract)
            .and_no_other_source()
            .and_no_other_source();
        assert_eq!(
            refusal.message,
            "Src can't search by abstract, and no other source can"
        );
        assert_eq!(refusal.reason, RefusalReason::Field(TermField::Abstract));
    }
}
