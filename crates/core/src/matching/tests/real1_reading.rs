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
