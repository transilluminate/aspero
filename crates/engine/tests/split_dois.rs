//! `verify` of a citation whose DOI a PDF's reader broke: a line break
//! read as a space after a `.`, its first part another work's DOI
//! (real-1 #707, #1095, #1136), or a line-break hyphen kept inside it
//! (real-1 #182). Invented citations of the same shapes.

mod common;

use std::sync::Arc;

use aspero_core::{Claim, SourceRecord};
use aspero_engine::{Reason, Verdict};
use common::*;

const CITED: &str = "Kowalski P, Nowak A. Urban heat islands and street tree cover in \
                     mid-sized cities. Technol Soc. 2021;64:101500.";

/// The work cited.
fn heat() -> SourceRecord {
    let mut r = work(
        "crossref",
        &["10.1016/j.techsoc.2021.101500"],
        "Urban heat islands and street tree cover in mid-sized cities",
        &["Piotr Kowalski", "Anna Nowak"],
        2021,
    );
    r.work.container_title = Some("Technology in Society".into());
    r.work.volume = Some("64".into());
    r.work.page = Some("101500".into());
    r
}

/// A junk record whose DOI is the split DOI's first part.
fn junk() -> SourceRecord {
    work(
        "openalex",
        &["10.1016/j"],
        "Editorial: notes on the year in review and our thanks",
        &["Ann Editorsen"],
        2007,
    )
}

/// Another work, with the DOI a wrong citation gives.
fn other() -> SourceRecord {
    work(
        "crossref",
        &["10.1016/j.techsoc.2021.101501"],
        "Mobile banking adoption among smallholder farmers",
        &["Grace Otieno"],
        2021,
    )
}

#[tokio::test]
async fn a_doi_split_after_a_dot_is_the_reading_that_goes_on() {
    let claim = Claim::from_text(format!("{CITED} doi: 10.1016/j. techsoc.2021.101500"));
    // The joined DOI found by lookup, or only by the citation's text (its
    // lookup failing, as offline).
    for lookups in [vec![junk(), heat()], vec![junk()]] {
        let crossref = Arc::new(
            Scripted::new("crossref")
                .matcher(vec![heat()])
                .with(lookups),
        );
        let v = engine(vec![crossref]).verify(&claim, 5).await;
        assert_eq!(
            v.verdict,
            Verdict::Verified,
            "{:?}: {}",
            v.reason,
            v.reason_text
        );
        let best = &v.report.candidates[v.best_match.unwrap()];
        assert!(
            best.ids
                .contains(&"doi:10.1016/j.techsoc.2021.101500".parse().unwrap())
        );
    }
}

#[tokio::test]
async fn a_split_doi_joined_to_another_work_is_still_wrong() {
    // The reading that goes on names another work: no match, whichever
    // DOI is reported.
    let claim = Claim::from_text(format!("{CITED} doi: 10.1016/j. techsoc.2021.101501"));
    let crossref = Arc::new(Scripted::new("crossref").matcher(vec![heat()]).with(vec![
        junk(),
        heat(),
        other(),
    ]));
    let v = engine(vec![crossref]).verify(&claim, 5).await;
    assert_eq!(
        v.verdict,
        Verdict::Mismatch,
        "{:?}: {}",
        v.reason,
        v.reason_text
    );
    assert!(
        matches!(v.reason, Reason::IdElsewhere { .. }),
        "{:?}",
        v.reason
    );
    // Without the reading's work anywhere, as before.
    let crossref = Arc::new(Scripted::new("crossref").with(vec![junk()]));
    let v = engine(vec![crossref]).verify(&claim, 5).await;
    assert_ne!(v.verdict, Verdict::Verified, "{}", v.reason_text);
}

#[tokio::test]
async fn a_doi_with_a_line_break_hyphen_kept_is_the_work_without_it() {
    // real-1 #182: `CIRCULA-TIONAHA`, the hyphen a line break put in.
    let claim = Claim::from_text(format!("{CITED} DOI: 10.1016/J.TECH-SOC.2021.101500"));
    let crossref = Arc::new(
        Scripted::new("crossref")
            .matcher(vec![heat()])
            .with(vec![heat()]),
    );
    let v = engine(vec![crossref]).verify(&claim, 5).await;
    assert_eq!(
        v.verdict,
        Verdict::Verified,
        "{:?}: {}",
        v.reason,
        v.reason_text
    );
    // A DOI differing otherwise is still another.
    let claim = Claim::from_text(format!("{CITED} DOI: 10.1016/j.tech-soc.2021.101509"));
    let crossref = Arc::new(
        Scripted::new("crossref")
            .matcher(vec![heat()])
            .with(vec![heat()]),
    );
    let v = engine(vec![crossref]).verify(&claim, 5).await;
    assert_eq!(
        v.verdict,
        Verdict::Mismatch,
        "{:?}: {}",
        v.reason,
        v.reason_text
    );
}
