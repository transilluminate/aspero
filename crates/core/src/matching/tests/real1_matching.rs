//! real-1: reference lists read from published papers' PDFs. A page's
//! text breaks words and sets accents apart; a record may be another work
//! under the cited one's heading, another numbered document of a series,
//! a group's byline, or a dataset of the cited work's title. Every
//! citation here is invented, in the pattern of a real-1 row.

use super::super::mended::rejoin_broken;
use super::*;

fn verified(a: &Assessment) -> bool {
    a.confidence >= VERIFIED
}

/// real-1 #125, #299, #1240: a word broken at a line's end, its hyphen
/// kept ("Com-parison", "Lin-ear", "Me-diated") or a space left ("cor
/// relation"), is the record's word.
#[test]
fn a_word_broken_at_a_lines_end_is_the_records_word() {
    let title = "Comparison of oral and nasal routes for kinase–mediated drug delivery";
    assert_eq!(
        rejoin_broken(
            "Com-parison of oral and nasal routes for kinase-me- diated drug",
            title
        )
        .as_deref(),
        Some("Comparison of oral and nasal routes for kinase-mediated drug")
    );
    assert_eq!(
        rejoin_broken("genetic cor relation", "Incorporating genetic correlation").as_deref(),
        Some("genetic correlation")
    );
    // A compound the record writes the same way stays two words.
    assert_eq!(
        rejoin_broken("self-report scales", "Self-report scales"),
        None
    );

    let r = placed(
        &["10.1000/route.2019.33"],
        title,
        &["Pita Lam", "Ngozi Okafor"],
        2019,
        ("Journal of Veterinary Pharmacology", "12", "33-40"),
    );
    let claim = Claim::from_text(
        "Lam P, Okafor N. Com-parison of oral and nasal routes for kinase-Me-diated drug \
         de- livery. J Vet Pharmacol. 2019;12:33-40.",
    );
    let a = assess(&claim, &r);
    assert_eq!(a.title.agreement, Agreement::Match, "{a:?}");
    assert!(verified(&a), "{a:?}");
}

/// real-1 #196, #1089: the record breaks a word the reference gives whole
/// ("Non-communicable" for "noncommunicable"), or the reverse.
#[test]
fn a_word_the_record_breaks_is_the_references_whole_word() {
    let r = record(
        &[],
        "Non-communicable disease clinics in rural districts: a survey of staffing",
        &["Kofi Mensah"],
        2014,
    );
    let claim = Claim::from_text(
        "Mensah K. Noncommunicable disease clinics in rural districts: a survey of staffing. \
         Rural Health Rev. 2014;5:40-52.",
    );
    let a = assess(&claim, &r);
    assert_eq!(a.title.agreement, Agreement::Match, "{a:?}");
}

/// holdout-6 #51, wild-4 #359: a symbol's parts set apart by a record's
/// flattened markup ("IP 3", "p p") aren't a word broken at a line's end.
#[test]
fn a_symbols_parts_set_apart_are_not_a_broken_word() {
    assert_eq!(
        rejoin_broken("the IP 3 receptor in p p collisions", "IP3 pp"),
        None
    );
}

/// wild-2 #905: a record's words its markup glued ("beaverCastor") are no
/// word a reference broke.
#[test]
fn words_a_records_markup_glued_are_not_joined_to() {
    assert_eq!(
        rejoin_broken(
            "the beaver Castor fiber",
            "the Eurasian beaverCastor fiberto Scotland"
        ),
        None
    );
}
