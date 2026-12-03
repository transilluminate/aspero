//! The page check: the first page decides; a last page that differs is
//! reported as `Partial` and changes nothing else.

use super::*;

const DEEP: &str = "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521(7553):";

fn at(pages: &str) -> Assessment {
    assess(&Claim::from_text(format!("{DEEP}{pages}.")), &lecun())
}

#[test]
fn an_abbreviated_end_page_is_the_works() {
    for pages in ["436-44", "436–444", "436-444"] {
        let a = at(pages);
        assert_eq!(a.page.agreement, Agreement::Match, "{pages}");
        assert!(a.confidence >= VERIFIED, "{pages}: {a:?}");
    }
}

#[test]
fn another_last_page_is_partial_and_nothing_else_changes() {
    let right = at("436-44");
    for pages in ["436-50", "436–450"] {
        let a = at(pages);
        assert_eq!(a.page.agreement, Agreement::Partial, "{pages}");
        assert_eq!(a.page.score, right.page.score);
        assert_eq!(a.first_page(), Agreement::Match);
        assert_eq!(
            a.confidence.to_bits(),
            right.confidence.to_bits(),
            "{pages}"
        );
        assert_eq!(
            Assessment {
                page: right.page,
                ..a
            },
            right
        );
    }
    // Given apart, as a structured claim's pages are.
    let claim = Claim {
        title: Some("Deep learning".into()),
        authors: vec!["LeCun Y".into()],
        year: Some(2015),
        volume: Some("521".into()),
        pages: Some("436-450".into()),
        ..Claim::default()
    };
    assert_eq!(assess(&claim, &lecun()).page.agreement, Agreement::Partial);
    // A year after the pages is no more pages.
    let ieee = "Y. LeCun, Y. Bengio and G. Hinton, \"Deep learning,\" Nature, vol. 521, \
                pp. 436-450, 2015.";
    let a = assess(&Claim::from_text(ieee), &lecun());
    assert_eq!(a.page.agreement, Agreement::Partial);
    // Another first page is still a mismatch.
    assert_eq!(at("437-444").page.agreement, Agreement::Mismatch);
}

#[test]
fn online_pages_and_article_numbers_are_set_aside() {
    // A Cell-style record's online pages after its print range.
    let mut cell = hallmarks();
    cell.work.page = Some("646-674.e5".into());
    let text = "Hanahan D, Weinberg RA. Hallmarks of cancer: the next generation. \
                Cell. 2011;144(5):";
    let a = assess(&Claim::from_text(format!("{text}646-74.")), &cell);
    assert_eq!(a.page.agreement, Agreement::Match);
    // An article number, cited as a range of online pages.
    let mut numbered = lecun();
    numbered.work.page = Some("e1117".into());
    let a = assess(
        &Claim::from_text(
            "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521:e1117-e1125.",
        ),
        &numbered,
    );
    assert_eq!(a.page.agreement, Agreement::Match);
}

#[test]
fn pages_after_the_range_read_are_not_compared() {
    // A split range, read up to its comma (holdout-5 #248), and a quiz's
    // or discussion's pages after it.
    for pages in [
        "436-40, 444",
        "436-43; quiz 444",
        "436-43; discussion 443-4",
    ] {
        assert_eq!(at(pages).page.agreement, Agreement::Match, "{pages}");
    }
}

#[test]
fn a_record_without_a_last_page_agrees_on_the_first() {
    let mut first_only = lecun();
    first_only.work.page = Some("436".into());
    let a = assess(&Claim::from_text(format!("{DEEP}436-450.")), &first_only);
    assert_eq!(a.page.agreement, Agreement::Match);
    // Nor does a citation of the first page alone differ.
    assert_eq!(at("436").page.agreement, Agreement::Match);
}
