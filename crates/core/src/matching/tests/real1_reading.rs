//! real-1: references as a PDF's reader read them, with the reading's
//! slips: names with their initials run in, accents set beside their
//! letters. Invented citations of the same shapes.

use super::*;

fn article(authors: &[&str]) -> SourceRecord {
    let mut r = placed(
        &[],
        "Beyond readiness: motor preparation behind attentional control",
        authors,
        2016,
        ("Neuroscience & Biobehavioral Reviews", "71", "20-45"),
    );
    r.work.work_type = Some(crate::work::WorkType::JournalArticle);
    r
}

/// real-1 #355, #357, #1136: the space between a family name and its
/// initials lost (`Di RossiF, BertocchiM`): the record's authors.
#[test]
fn initials_run_into_a_name_still_name_its_author() {
    let r = article(&["Fabio Di Rossi", "Marco Bertocchi", "Chiara Bozzi"]);
    let claim = Claim::from_text(
        "25. Di RossiF, BertocchiM, BozziC, et al. Beyond readiness: motor preparation behind \
         attentional control. Neurosci Biobehav Rev. 2016;71:20–45.",
    );
    let a = assess(&claim, &r);
    assert_eq!(a.authors.agreement, Agreement::Match, "{a:?}");
    assert!(a.confidence >= VERIFIED, "{a:?}");
    // Others' names, initials run in or not, are still others'.
    let claim = Claim::from_text(
        "25. KowalskiP, NowakA, et al. Beyond readiness: motor preparation behind attentional \
         control. Neurosci Biobehav Rev. 2016;71:20–45.",
    );
    let a = assess(&claim, &r);
    assert_ne!(a.authors.agreement, Agreement::Match, "{a:?}");
}

/// real-1 #1032: a diaeresis set beside its letter, as a spacing
/// character ("Hy¨vonsalo" for Hyvönsalo): one word, the name's.
#[test]
fn an_accent_set_beside_its_letter_is_part_of_the_word() {
    let mut r = placed(
        &[],
        "Spectral bounds for shift operators over analytic symbols",
        &["Olli Hyvönsalo", "Mikael Bergström", "Ilmari Niemi"],
        2014,
        ("Journal of Functional Analysis", "266", "1750-1778"),
    );
    r.work.work_type = Some(crate::work::WorkType::JournalArticle);
    let claim = Claim::from_text(
        "[13] O. Hy¨vonsalo, M. Bergst¨rom, I. Niemi, Spectral bounds for shift operators over \
         analytic symbols, J. Funct. Anal. 266 (2014) 1750-1778.",
    );
    let a = assess(&claim, &r);
    assert_eq!(a.authors.agreement, Agreement::Match, "{a:?}");
    assert!(a.confidence >= VERIFIED, "{a:?}");
    // A spacing accent standing alone is no letter's.
    assert_eq!(text::normalise("a ¨ b"), "a b");
    assert_eq!(text::normalise("Gr¨obner bases"), "grobner bases");
}

/// real-1 #1028: pages numbered like years after their volume ("Org.
/// Lett. 8, 2131 – 2134") are no years cited, beside the year that is.
#[test]
fn pages_numbered_like_years_are_not_cited_years() {
    for (text, years) in [
        (
            "52. Kurt N, Sadik MR. 2005 One-pot reactions in water. Org. Lett. 7, 2131 – 2134.",
            vec![2005],
        ),
        (
            "Kurt N. One-pot reactions. Org Lett. 2005;7:2131-34.",
            vec![2005],
        ),
        // A range of years is still years.
        (
            "Smith J. Trends in rural care. Health Rep. 2019–2020;31:5.",
            vec![2019, 2020],
        ),
    ] {
        assert_eq!(Normalised::new(text).years_beside(None), years, "{text}");
    }
}
