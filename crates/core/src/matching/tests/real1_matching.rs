//! real-1: reference lists read from published papers' PDFs. A page's
//! text breaks words and sets accents apart; a record may be another work
//! under the cited one's heading, another numbered document of a series,
//! a group's byline, or a dataset of the cited work's title. Every
//! citation here is invented, in the pattern of a real-1 row.

use super::super::mended::{detached_accents_out, rejoin_broken};
use super::*;
use crate::work::WorkType;

fn verified(a: &Assessment) -> bool {
    a.confidence >= VERIFIED
}

fn rejected(a: &Assessment) -> bool {
    a.confidence < PLAUSIBLE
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

/// real-1 #220, #245, #553, #902: an accent a page sets apart from its
/// letter ("Ramı ´rez", "Gonc¸alo", "Ha ¨ kka ¨", "Andr� e") reads as
/// the letters, so the name is the record's.
#[test]
fn an_accent_set_apart_from_its_letter_is_read_as_the_letters() {
    assert_eq!(
        detached_accents_out("Ramı ´rez-Ruiz A, Ha ¨ kka ¨ , J., Gonc¸alo P, Rodr� ıguez L")
            .as_deref(),
        Some("Ramirez-Ruiz A, Hakka , J., Goncalo P, Rodriguez L")
    );
    // An apostrophe set as an accent, or a quote, isn't one.
    assert_eq!(
        detached_accents_out("women´s health in ``rural'' areas"),
        None
    );

    let r = placed(
        &["10.1000/sport.2015.394"],
        "Training load and fitness change in professional rowers",
        &["Ana Ramírez-Ruiz", "Jukka Häkkä", "Gonçalo Petit"],
        2015,
        ("Journal of Rowing Science", "14", "394-401"),
    );
    let claim = Claim::from_text(
        "Ramı ´rez-Ruiz A, Ha ¨ kka ¨ J, Gonc¸alo P. Training load and fitness change in \
         professional rowers. J Rowing Sci. 2015;14:394-401.",
    );
    let a = assess(&claim, &r);
    assert_eq!(a.authors.agreement, Agreement::Match, "{a:?}");
    assert!(verified(&a), "{a:?}");
}

/// real-1 #425: a family name of two names ("Lindqvist Berga") cited by
/// its last: the article's record, not a repository's copy of it whose
/// byline reads the name whole, ranks first.
#[test]
fn a_family_name_of_two_names_is_cited_by_either() {
    let mut r = placed(
        &["10.1000/journal.pone.0170001"],
        "Screening for reading difficulty with eye movements",
        &[],
        2016,
        ("PLOS ONE", "12", "e0170001"),
    );
    r.work.authors = vec![
        Person::new("Maja", "Lindqvist Berga"),
        Person::new("Gustaf", "Öqvist Seimyr"),
    ];
    let claim = Claim::from_text(
        "Berga, M. L. et al. Screening for reading difficulty with eye movements. PLOS ONE \
         12, e0170001 (2017).",
    );
    let a = assess(&claim, &r);
    assert_eq!(a.authors.agreement, Agreement::Match, "{a:?}");
    assert!(verified(&a), "{a:?}");
}

/// real-1 #1058: a trial's record whose byline is its group alone ("The
/// EXAMPLE–PE Investigators") neither names nor contradicts the writing
/// committee a reference cites: its title and place verify it.
#[test]
fn a_groups_byline_neither_names_nor_contradicts_the_people_cited() {
    let r = placed(
        &["10.1000/nejmoa1100001"],
        "Oral warfarin substitutes for the treatment of symptomatic venous thrombosis",
        &["The EXAMPLE–VT Investigators"],
        2013,
        ("New England Journal of Medicine", "368", "1401-1410"),
    );
    let claim = Claim::from_text(
        "Okoro HR, Lind MH, Varga F, et al. Oral warfarin substitutes for the treatment of \
         symptomatic venous thrombosis. N Engl J Med 2013;368:1401–10.",
    );
    let a = assess(&claim, &r);
    assert_eq!(a.authors.agreement, Agreement::Unknown, "{a:?}");
    assert!(verified(&a), "{a:?}");
}

/// real-1 #439, #83, #190: a record's main title cited with a subtitle of
/// the reference's own, none of the record's words, is another work under
/// one heading (a paper of a series); the one whose subtitle is cited
/// matches.
#[test]
fn a_main_title_with_another_subtitle_is_another_work_of_the_series() {
    let at = ("BMJ", "342", "b375");
    let sibling = placed(
        &["10.1000/bmj.b375"],
        "Fracture care in practice: what, why, and how?",
        &["Rosa Tellez", "Jon Ward"],
        2011,
        at,
    );
    let cited = placed(
        &["10.1000/bmj.b606"],
        "Fracture care in practice: application and impact of splinting rules in clinics",
        &["Rosa Tellez", "Jon Ward"],
        2011,
        ("BMJ", "342", "b606"),
    );
    let claim = Claim::from_text(
        "Tellez R, Ward J: Fracture care in practice: application and impact of splinting rules \
         in clinics. BMJ 2011, 342:2210–2214.",
    );
    let a = assess(&claim, &sibling);
    assert_eq!(a.title.agreement, Agreement::Mismatch, "{a:?}");
    assert!(rejected(&a), "{a:?}");
    let a = assess(&claim, &cited);
    assert_eq!(a.title.agreement, Agreement::Match, "{a:?}");
    assert!(a.confidence >= PLAUSIBLE, "{a:?}");
    // The main title alone cited stays partly the record's.
    let claim = Claim::from_text("Tellez R, Ward J. Fracture care in practice. BMJ 2011;342.");
    assert!(!rejected(&assess(&claim, &sibling)));
}

/// real-1 #334: an RFC cited by its number is not another RFC of the same
/// title (an obsoleted one's successor keeps it).
#[test]
fn another_rfc_of_the_same_title_is_another_document() {
    let rfc = |n: &str, year| {
        let mut r = record(
            &[&format!("10.17487/rfc{n}")],
            "The Example Object Notation Data Interchange Format",
            &[],
            year,
        );
        r.work.work_type = Some(WorkType::Report);
        r
    };
    let claim = Claim::from_text(
        "Doe, T. The Example Object Notation Data Interchange Format. Available online: \
         https://tools.ietf.org/html/rfc9001 (accessed on 2 May 2016).",
    );
    let a = assess(&claim, &rfc("9002", 2016));
    assert_eq!(a.title.agreement, Agreement::Mismatch, "{a:?}");
    assert!(rejected(&a), "{a:?}");
    let a = assess(&claim, &rfc("9001", 2016));
    assert_eq!(a.title.agreement, Agreement::Match, "{a:?}");
}

/// real-1 #320: a dataset's record of a book's title and author (a talk
/// on the book, kept as data) doesn't verify the book; a reference to
/// data does.
#[test]
fn a_datasets_record_does_not_verify_a_book() {
    let mut r = record(
        &["10.1000/e412952005-009"],
        "On The Example Instinct",
        &["Stella A. Pinto"],
        1994,
    );
    r.work.work_type = Some(WorkType::Dataset);
    let a = assess(
        &Claim::from_text("Pinto, S. (1994). The example instinct. Harbour Perennial"),
        &r,
    );
    assert!(!verified(&a) && a.confidence >= PLAUSIBLE, "{a:?}");
    let a = assess(
        &Claim::from_text("Pinto, S. (1994). On the example instinct [Data set]. Harbour."),
        &r,
    );
    assert!(verified(&a), "{a:?}");
}

/// real-1 #950: a book named in an article's title, cited in its journal
/// at a volume and pages, isn't another edition of the article.
#[test]
fn a_book_named_in_an_articles_title_is_not_its_edition() {
    let mut r = record(&[], "The glass orchard", &["Rana Qadir"], 2013);
    r.work.work_type = Some(WorkType::Book);
    let claim = Claim::from_text(
        "Ali, S., & Noor, B. (2022). Light and shade: A stylistic reading of Qadir's The Glass \
         Orchard. Journal of Literary Notes, 21(1), 30-44.",
    );
    assert!(rejected(&assess(&claim, &r)));
}

/// real-1 #954: a chapter cited in its book, APA's way ("In A book of
/// hours … (pp. 3-25)"), isn't a book of the chapter's title published
/// years before.
#[test]
fn a_chapter_cited_in_its_book_is_not_a_book_of_its_title() {
    let mut r = record(
        &["isbn:9780000000002"],
        "Lattice: Introduction",
        &["Gilles Dumont", "Félix Garnier"],
        1976,
    );
    r.work.work_type = Some(WorkType::Book);
    let claim = Claim::from_text(
        "Dumont, G., & Garnier, F. (1987). Introduction: Lattice. In A thousand meadows: \
         Essays on growth (pp. 3-25). Prairie University Press.",
    );
    assert!(rejected(&assess(&claim, &r)));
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

/// real-1 #109: an old arXiv identifier cited without its archive
/// ("arXiv:0612345" for math/0612345) is the record's, written wrong:
/// plausible, the identifier to check.
#[test]
fn an_arxiv_identifier_without_its_archive_is_written_wrong() {
    let r = arxiv_preprint(
        "arXiv:math/0612345",
        "Cluster structures and canonical bases for unipotent groups",
        &["Christa Geller", "Bruno Leduc"],
        2007,
    );
    let claim = Claim::from_text(
        "Christa Geller and Bruno Leduc. Cluster structures and canonical bases for unipotent \
         groups. arXiv:0612345, 2007.",
    );
    let a = assess(&claim, &r);
    assert_eq!(a.ids, Agreement::Partial, "{a:?}");
    assert!(!verified(&a) && a.confidence >= PLAUSIBLE, "{a:?}");
    // Written whole, it's the record's.
    let claim = Claim::from_text(
        "Christa Geller and Bruno Leduc. Cluster structures and canonical bases for unipotent \
         groups. arXiv:math/0612345, 2007.",
    );
    assert!(verified(&assess(&claim, &r)));
}

/// real-1 #113, #177, #257, #482: a journal abbreviated with a joining
/// word last ("Curr Pharm Des"), a Portuguese name's joining word
/// ("Memórias do Instituto …"), a name before a dash and a subtitle
/// describing it ("Pflügers Archiv - European Journal of Physiology"), or
/// a hyphenated word written whole ("Otorhinolaryngol") is the journal.
#[test]
fn journal_abbreviations_real_lists_write_are_the_journal() {
    for (cited, actual) in [
        ("Curr Pharm Des", "Current Pharmaceutical Design"),
        (
            "Mem Inst Oswaldo Cruz",
            "Memórias do Instituto Oswaldo Cruz",
        ),
        (
            "Pflugers Arch",
            "Pflügers Archiv - European Journal of Physiology",
        ),
        (
            "Eur Arch Otorhinolaryngol",
            "European Archives of Oto-Rhino-Laryngology",
        ),
    ] {
        assert!(
            publication::same_journal(cited, actual),
            "{cited} / {actual}"
        );
        assert!(
            !publication::other_journal(cited, actual),
            "{cited} / {actual}"
        );
    }
    // Another journal stays another.
    assert!(!publication::same_journal(
        "Curr Pharm Biotechnol",
        "Current Pharmaceutical Design"
    ));
    assert!(publication::other_journal(
        "Eur Arch Psychiatry",
        "European Archives of Oto-Rhino-Laryngology"
    ));
}

/// holdout-3 #111, wild-2 #548: a journal after a dash ("… negation
/// reflex — Psychosis") or an identifier after a colon ("…: 2406.14737")
/// is no subtitle.
#[test]
fn a_journal_or_an_identifier_after_the_main_title_is_no_subtitle() {
    let r = record(
        &[],
        "Resist the denial habit: lessons from the clinic",
        &["Ann Arnold", "Vera Vakh"],
        2016,
    );
    let claim = Claim::from_text("Arnold and Vakh (2016) — Resist the denial habit — Psychosis.");
    assert_ne!(assess(&claim, &r).title.agreement, Agreement::Mismatch);
    let claim = Claim::from_text("Arnold et al., Resist the denial habit: 2406.14737");
    assert_ne!(assess(&claim, &r).title.agreement, Agreement::Mismatch);
}

/// holdout-4 #1054: an organisation's name isn't a family name of two
/// names, found by any of its words.
#[test]
fn an_organisations_name_is_not_a_family_name_of_two_names() {
    let mut editorial = record(&[], "Teen vaping: a sweet target", &[], 2023);
    editorial.work.authors = vec![Person::new("The", "Lancet Child & Adolescent Health")];
    let claim = Claim::from_text(
        "Quill, F. (2023). Teen vaping and school absence: findings from the child health \
         survey. Adolescent Institute.",
    );
    assert_ne!(
        assess(&claim, &editorial).authors.agreement,
        Agreement::Match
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
