//! Replies, corrections and commentaries: records *about* a work, which
//! often repeat its title.

use super::Claim;
use super::text::normalise;
use crate::id::starts_with_ci;

/// Words marking a record as *about* another work rather than the work
/// itself: replies, corrections, errata, commentaries.
pub(super) const DERIVATIVE_MARKERS: &[&str] = &[
    "reply",
    "erratum",
    "errata",
    "corrigendum",
    "correction",
    "author correction",
    "publisher correction",
    "comment on",
    "response to",
    "in response",
    "faculty opinions recommendation",
    "retraction of",
    "retraction note",
    "expression of concern",
];

/// Markers that are ordinary words inside a title ("differential response
/// to corticosteroids", "correction of hyponatraemia", "a publisher
/// correction workflow"), so mark a derivative only where it says what it
/// is about: at the start, and "correction" only as "Correction:" or
/// "Correction to" (Nature's and Springer's "Author Correction: …",
/// "Publisher Correction: …").
const LEADING_MARKERS: &[&str] = &[
    "comment on",
    "response to",
    "in response",
    "correction",
    "author correction",
    "publisher correction",
    "retraction note",
];

/// Whether a title marks a derivative record: "…—Reply", "Correction to:
/// …", "Comment on “…”", "Faculty Opinions recommendation of …".
pub fn is_derivative(title: &str) -> bool {
    derivative_kind(title).is_some()
}

/// What a derivative record is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WorkKind {
    Reply,
    Correction,
    Comment,
    Retraction,
    ExpressionOfConcern,
    Recommendation,
}

impl WorkKind {
    /// Every kind, for front ends to test their mappings.
    pub const ALL: &[WorkKind] = &[
        WorkKind::Reply,
        WorkKind::Correction,
        WorkKind::Comment,
        WorkKind::Retraction,
        WorkKind::ExpressionOfConcern,
        WorkKind::Recommendation,
    ];

    /// "reply", "correction", "comment", "retraction", "expression of
    /// concern" or "recommendation".
    pub fn as_str(self) -> &'static str {
        match self {
            WorkKind::Reply => "reply",
            WorkKind::Correction => "correction",
            WorkKind::Comment => "comment",
            WorkKind::Retraction => "retraction",
            WorkKind::ExpressionOfConcern => "expression of concern",
            WorkKind::Recommendation => "recommendation",
        }
    }
}

/// What a derivative record is, by its title, as [`WorkKind::as_str`].
pub fn derivative_kind(title: &str) -> Option<&'static str> {
    derivative_work_kind(title).map(WorkKind::as_str)
}

/// What a derivative record is, by its title.
pub fn derivative_work_kind(title: &str) -> Option<WorkKind> {
    let norm = normalise(title);
    let words = format!(" {norm} ");
    let leading = |m: &str| match m {
        "correction" => {
            norm == "correction"
                || norm.starts_with("correction to ")
                || norm.starts_with("corrections to ")
                || starts_with_ci(title.trim_start(), "correction:")
        }
        _ => words.starts_with(&format!(" {m} ")),
    };
    let marker = DERIVATIVE_MARKERS.iter().find(|m| {
        if LEADING_MARKERS.contains(m) {
            leading(m)
        } else {
            words.contains(&format!(" {m} "))
        }
    });
    let Some(marker) = marker else {
        return names_an_error(title).then_some(WorkKind::Correction);
    };
    Some(match *marker {
        "reply" | "response to" | "in response" => WorkKind::Reply,
        "erratum"
        | "errata"
        | "corrigendum"
        | "correction"
        | "author correction"
        | "publisher correction" => WorkKind::Correction,
        "comment on" => WorkKind::Comment,
        "retraction of" | "retraction note" => WorkKind::Retraction,
        "expression of concern" => WorkKind::ExpressionOfConcern,
        _ => WorkKind::Recommendation,
    })
}

/// Words a correction notice titled for what it corrects uses for the
/// parts of an article: "Error in Table", "Errors in Abstract and
/// Results", "Error in Figure Axis", "Incorrect Data in Table 2",
/// "Incorrect Author Name" (JAMA's notices, which say nothing else).
const ARTICLE_PARTS: &str = "\
    abstract acknowledgment acknowledgments acknowledgement \
    acknowledgements affiliation affiliations and appendix author authors \
    axis byline caption column conclusion conclusions conflict \
    contributions data degree degrees disclosure disclosures discussion \
    eappendix efigure etable fig figure figures funding group in \
    information interest introduction key label legend members methods \
    name names nonauthor of panel points reference references results row \
    section spelling supplement table tables text the title units visual \
    wording";

/// Whether a title is a correction notice's naming only what it corrects:
/// "Error in Table", "Errors in Figure 2 and Table 3", "Incorrect Data in
/// Table", or the same before the corrected article's title ("Error in
/// Figure Axis in: Daily Sedation Interruption …"). Only article parts
/// follow, so "Errors in medication history at hospital admission" is an
/// article.
fn names_an_error(title: &str) -> bool {
    let head = normalise(title.split(':').next().unwrap_or(title));
    let words: Vec<&str> = head.split(' ').collect();
    let rest = match words.as_slice() {
        ["error" | "errors", "in", rest @ ..] => rest,
        // At least two words: "Incorrect Data" alone could be anything.
        ["incorrect", rest @ ..] if rest.len() >= 2 => rest,
        _ => return false,
    };
    let part = |w: &&str| ARTICLE_PARTS.split_whitespace().any(|p| p == *w);
    let number = |w: &&str| w.chars().all(|c| c.is_ascii_digit());
    rest.iter().any(|w| part(w) && !CONNECTIVES.contains(w))
        && rest.iter().all(|w| part(w) || number(w))
}

/// [`ARTICLE_PARTS`] that are no part on their own.
const CONNECTIVES: &[&str] = &["and", "in", "of", "the"];

/// What a derivative record is, by its title or, when that doesn't say,
/// its type: a correction typed as one ([`crate::work::Work::type_as_notice`],
/// OpenAlex's `erratum`) titled as its original. Not a `retraction`:
/// OpenAlex types retracted articles so, and IEEE's keep their DOI under
/// a "Notice of Retraction" title, as Elsevier's do under "RETRACTED:".
/// A notice titled as its original with the word after a dash ("Shear and
/// shuffle in twinning in titanium – RETRACTION", Cambridge's) is one.
pub fn record_derivative_kind(work: &crate::work::Work) -> Option<WorkKind> {
    titled_kind(work).or_else(|| match &work.work_type {
        Some(crate::work::WorkType::Other(t)) if t == "erratum" => Some(WorkKind::Correction),
        _ => None,
    })
}

/// [`record_derivative_kind`] by the title alone.
fn titled_kind(work: &crate::work::Work) -> Option<WorkKind> {
    let title = work.title.as_deref()?;
    let trailing = |word: &str| {
        let t = title.trim_end_matches(|c: char| c.is_whitespace() || c == '.');
        t.len() > word.len()
            && t.get(t.len() - word.len()..)
                .is_some_and(|end| end.eq_ignore_ascii_case(word))
            && t[..t.len() - word.len()]
                .trim_end()
                .ends_with(['-', '–', '—', ':'])
    };
    derivative_work_kind(title).or_else(|| trailing("retraction").then_some(WorkKind::Retraction))
}

/// Whether a record is an editorial notice (a correction, retraction or
/// expression of concern) rather than a work, which has no abstract of
/// its own: its title says so, or it names a work it corrects or
/// retracts other than itself (Crossref's `update-to`; a retraction
/// stamped on the article's own DOI leaves it the article). Not by
/// OpenAlex's `erratum` type alone, which it gives some articles and
/// books ("Self-interaction correction to density-functional
/// approximations for many-electron systems", "Corrections: An
/// Introduction"), nor by a reply's or comment's title: those are
/// letters with text of their own.
pub fn is_notice(record: &crate::SourceRecord) -> bool {
    let notice = |k: WorkKind| {
        matches!(
            k,
            WorkKind::Correction | WorkKind::Retraction | WorkKind::ExpressionOfConcern
        )
    };
    titled_kind(&record.work).is_some_and(notice)
        || record
            .work
            .notice_for
            .iter()
            .any(|t| t.kind != crate::work::NoticeKind::NewVersion && !record.ids.contains(&t.work))
}

/// Whether the claim itself cites a derivative, by the same rule as
/// records: its title, or a sentence of its text ("Smith J. Correction to:
/// …"), marks one. Then derivatives are fair matches.
pub fn claim_mentions_derivative(claim: &Claim) -> bool {
    claim_derivative_kind(claim).is_some()
}

/// What derivative the claim cites, by its title or a sentence of its
/// text ([`claim_mentions_derivative`]).
pub(super) fn claim_derivative_kind(claim: &Claim) -> Option<WorkKind> {
    claim
        .title
        .as_deref()
        .and_then(derivative_work_kind)
        .or_else(|| {
            // A sentence's year and quotes before it aside ("(2020)
            // 'Author Correction: …'").
            claim
                .text
                .as_deref()?
                .split(['.', '?', '!'])
                .map(|s| s.trim_start_matches(|c: char| !c.is_alphabetic()))
                .find_map(derivative_work_kind)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::work::{NoticeFor, NoticeKind};

    #[test]
    fn all_has_every_kind() {
        // Exhaustive: a new kind fails to compile here; list it in ALL too.
        let position = |k: WorkKind| match k {
            WorkKind::Reply => 0,
            WorkKind::Correction => 1,
            WorkKind::Comment => 2,
            WorkKind::Retraction => 3,
            WorkKind::ExpressionOfConcern => 4,
            WorkKind::Recommendation => 5,
        };
        for (i, k) in WorkKind::ALL.iter().enumerate() {
            assert_eq!(position(*k), i);
        }
        assert_eq!(WorkKind::ALL.len(), position(WorkKind::Recommendation) + 1);
    }

    #[test]
    fn a_title_naming_only_an_error_is_a_correction() {
        // JAMA's correction notices.
        for notice in [
            "Error in Table",
            "Errors in Abstract and Results",
            "Errors in Figure 2 and Table 3",
            "Error in Author Affiliations",
            "Incorrect Data in Table 2",
            "Incorrect Author Name",
            "Error in Figure Axis in: Daily Sedation Interruption in Mechanically Ventilated \
             Critically Ill Patients",
            "Incorrect Data in: Benefits and Risks of Tight Glucose Control in Critically Ill Adults",
        ] {
            assert_eq!(
                derivative_work_kind(notice),
                Some(WorkKind::Correction),
                "{notice}"
            );
        }
        // Articles: more than an article's parts follow.
        for article in [
            "Errors in medication history at hospital admission: prevalence and predicting factors",
            "Errors in low flow oxygen delivery systems",
            "Errors in quantitative T1rho imaging and the correction methods.",
            "Error in the estimation of intellectual ability",
            "Incorrect Data",
            "Missing Data: Five Practical Guidelines",
            "Error in",
        ] {
            assert_eq!(derivative_work_kind(article), None, "{article}");
        }
    }

    fn record(title: &str, work_type: Option<&str>) -> crate::SourceRecord {
        let mut work = crate::work::Work::default();
        work.title = Some(title.into());
        work.work_type = work_type.map(|t| crate::work::WorkType::Other(t.into()));
        crate::SourceRecord::new(
            crate::ProviderId::from_static("openalex"),
            vec!["10.1000/own".parse().unwrap()],
            work,
            crate::FieldSet::ALL,
            crate::Raw {
                media_type: "application/json".into(),
                body: "{}".into(),
            },
            jiff::Timestamp::UNIX_EPOCH,
        )
    }

    #[test]
    fn notices_by_title_or_what_they_correct() {
        for notice in [
            "Error in Table",
            "Correction to: Deep learning",
            "Erratum: Giant Electroresistance in Ferroelectric Tunnel Junctions",
            "Retraction note: A study",
            "Expression of Concern: Bombardier et al.",
            "Shear and shuffle in twinning in titanium – RETRACTION",
        ] {
            assert!(is_notice(&record(notice, None)), "{notice}");
        }
        for work in [
            "Correction of hyponatraemia",
            "Deep learning—Reply",
            "Comment on “Deep learning”",
            "RETRACTED: A study",
            "Notice of Retraction: A study",
        ] {
            assert!(!is_notice(&record(work, None)), "{work}");
        }
        // OpenAlex's `erratum` type alone: it gives it some articles.
        let typed = record(
            "Self-interaction correction to density-functional approximations for many-electron \
             systems",
            Some("erratum"),
        );
        assert_eq!(
            record_derivative_kind(&typed.work),
            Some(WorkKind::Correction)
        );
        assert!(!is_notice(&typed));

        // What it corrects: another work, not its own DOI.
        let corrects = |target: &str, kind: NoticeKind| {
            let mut r = record("A study", None);
            r.work.notice_for = vec![NoticeFor::new(kind, target.parse().unwrap())];
            is_notice(&r)
        };
        assert!(corrects("10.1000/original", NoticeKind::Correction));
        assert!(corrects("10.1000/original", NoticeKind::Retraction));
        assert!(!corrects("10.1000/own", NoticeKind::Retraction));
        assert!(!corrects("10.1000/newer", NoticeKind::NewVersion));
    }

    fn text(t: &str) -> Claim {
        Claim {
            text: Some(t.into()),
            ..Claim::default()
        }
    }

    #[test]
    fn claims_mention_derivatives_as_records_do() {
        assert!(claim_mentions_derivative(&text(
            "Smith J. Correction to: Deep learning. Nature. 2016."
        )));
        assert!(claim_mentions_derivative(&text(
            "LeCun Y. Deep learning—Reply. Nature."
        )));
        // Ordinary words in a title, not markers.
        assert!(!claim_mentions_derivative(&text(
            "Smith J. Differential response to corticosteroids. Thorax. 2019."
        )));
        let title = Claim {
            title: Some("Correction of hyponatraemia".into()),
            ..Claim::default()
        };
        assert!(!claim_mentions_derivative(&title));
    }
}
