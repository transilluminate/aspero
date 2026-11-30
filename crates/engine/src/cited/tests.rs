//! Telling which hit is the notice a reference names.

use aspero_core::{
    FieldSet, NoticeFor, NoticeKind, PartialDate, ProviderId, Raw, SourceRecord, Work, WorkId,
};
use jiff::Timestamp;

use super::CitedNotice;
use super::resolve::pick;

fn id(s: &str) -> WorkId {
    s.parse().unwrap()
}

/// The notice Europe PMC's record of `parent` (in `journal`) names by
/// `reference` alone.
fn cited(parent: &str, journal: &str, reference: &str) -> CitedNotice {
    let value = serde_json::json!({
        "pmid": "1", "doi": parent, "title": "A trial",
        "journalInfo": {"journal": {"title": journal, "issn": "0140-6736"}},
        "commentCorrectionList": {"commentCorrection": [
            {"source": "MED", "type": "Erratum in", "reference": reference}]}
    });
    let record = SourceRecord::new(
        ProviderId::from_static("europepmc"),
        vec![id(parent)],
        Work::default(),
        FieldSet::ALL,
        Raw::json(&value),
        Timestamp::UNIX_EPOCH,
    );
    let mut found = aspero_europepmc::cited_notices(&record);
    assert_eq!(found.len(), 1);
    found.remove(0)
}

/// Crossref's record of `doi`, in `journal` at `volume`:`page`, updating
/// `updates`.
fn hit(doi: &str, journal: &str, volume: &str, page: &str, updates: &[&str]) -> SourceRecord {
    let mut work = Work::default();
    work.title = Some("Department of Error".into());
    work.container_title = Some(journal.into());
    work.volume = Some(volume.into());
    work.page = Some(page.into());
    work.issued = PartialDate::new(2011, Some(1), None);
    work.notice_for = updates
        .iter()
        .map(|u| NoticeFor::new(NoticeKind::Correction, id(u)))
        .collect();
    SourceRecord::new(
        ProviderId::from_static("crossref"),
        vec![id(doi)],
        work,
        FieldSet::ALL,
        Raw::json(&serde_json::Value::Null),
        Timestamp::UNIX_EPOCH,
    )
}

const AQUAMAT: &str = "10.1016/s0140-6736(10)61924-1";

/// AQUAMAT (Lancet 2010): "Erratum in: Lancet. 2011 Jan 8;377(9760):126",
/// a page with two notices (Crossref, 2026-11-30).
#[test]
fn of_a_page_of_notices_the_one_updating_the_work() {
    let c = cited(AQUAMAT, "Lancet", "Lancet. 2011 Jan 8;377(9760):126");
    let own = [id(AQUAMAT), id("pmid:21062666")];
    let another = hit(
        "10.1016/s0140-6736(10)62144-7",
        "The Lancet",
        "377",
        "126",
        &["10.1016/s0140-6736(10)60310-8"],
    );
    let ours = hit(
        "10.1016/s0140-6736(11)60019-6",
        "The Lancet",
        "377",
        "126",
        &[AQUAMAT],
    );
    let letter = hit(
        "10.1016/s0140-6736(11)60018-4",
        "The Lancet",
        "377",
        "125-126",
        &[],
    );
    let picked = pick(
        &c,
        &own,
        None,
        Some("Lancet (London, England)"),
        &[&another, &ours, &letter],
    );
    assert_eq!(picked.map(|h| &h.ids[0]), Some(&ours.ids[0]));

    // Neither saying what it updates, both notices: no telling them apart.
    let a = hit("10.1000/a", "The Lancet", "377", "126", &[]);
    let b = hit("10.1000/b", "The Lancet", "377", "126-127", &[]);
    assert!(pick(&c, &own, None, None, &[&a, &b]).is_none());
    // Alone on the page, or beside another work's notice, it is the one.
    assert_eq!(
        pick(&c, &own, None, None, &[&a]).map(|h| &h.ids[0]),
        Some(&a.ids[0])
    );
    assert_eq!(
        pick(&c, &own, None, None, &[&another, &a]).map(|h| &h.ids[0]),
        Some(&a.ids[0])
    );
    // Another work's notice is never this one's.
    assert!(pick(&c, &own, None, None, &[&another]).is_none());
}

/// 10.1093/jac/dkr450: its erratum (10.1093/jac/dks039) is deposited under
/// the guideline's own title, in its journal at 67:1304.
#[test]
fn journal_volume_and_first_page_must_all_agree() {
    let parent = "10.1093/jac/dkr450";
    let c = cited(
        parent,
        "The Journal of antimicrobial chemotherapy",
        "J Antimicrob Chemother. 2012 May;67(5):1304",
    );
    let own = [id(parent)];
    let jac = "Journal of Antimicrobial Chemotherapy";
    let title = "Guidelines for the diagnosis and antibiotic treatment of endocarditis in adults";
    let mut erratum = hit("10.1093/jac/dks039", jac, "67", "1304-1304", &[]);
    erratum.work.title = Some(title.into());
    assert_eq!(
        pick(&c, &own, Some(title), Some(jac), &[&erratum]).map(|h| &h.ids[0]),
        Some(&erratum.ids[0])
    );
    for (doi, journal, volume, page) in [
        (parent, jac, "67", "1304"), // the work itself
        ("10.1000/x", jac, "68", "1304"),
        ("10.1000/x", jac, "67", "1305"),
        ("10.1000/x", "Journal of Hospital Infection", "67", "1304"),
    ] {
        let h = hit(doi, journal, volume, page, &[]);
        assert!(
            pick(&c, &own, Some(title), Some(jac), &[&h]).is_none(),
            "{doi} {journal} {volume}:{page}"
        );
    }
    // Two years after the reference's: another volume 67.
    let mut late = hit("10.1000/late", jac, "67", "1304", &[]);
    late.work.issued = Some(PartialDate::from_year(2014));
    assert!(pick(&c, &own, Some(title), Some(jac), &[&late]).is_none());
    // The journal as the work's record names it, the reference aside.
    let c = cited(
        parent,
        "The Journal of antimicrobial chemotherapy",
        "Antimicrob. 2012 May;67(5):1304",
    );
    assert!(pick(&c, &own, Some(title), Some(jac), &[&erratum]).is_some());
    assert!(pick(&c, &own, None, None, &[&erratum]).is_none());
}

/// NEJM's corrections share a page, each under the title of the article
/// it corrects (Crossref, 2026-11-30): ALIVE's at 347:955 beside two
/// others; RE-LY's at 363:1877 not among the hits, the others' are.
#[test]
fn of_corrections_sharing_a_page_the_one_titled_as_the_work() {
    let nejm = "New England Journal of Medicine";
    let titled = |doi: &str, title: &str| {
        let mut h = hit(doi, nejm, "347", "955-955", &[]);
        h.work.title = Some(title.into());
        h.work.issued = PartialDate::new(2002, Some(9), Some(19));
        h
    };
    let alive = "10.1056/nejmoa013029";
    let c = cited(
        alive,
        "The New England journal of medicine",
        "N Engl J Med 2002 Sep 19;347(12):955",
    );
    let title =
        "Amiodarone as Compared with Lidocaine for Shock-Resistant Ventricular Fibrillation";
    let ours = titled("10.1056/nejm200209193471226", title);
    let others = [
        titled(
            "10.1056/nejm200209193471228",
            "Scourge: The Once and Future Threat of Smallpox",
        ),
        titled(
            "10.1056/nejm200209193471227",
            "Clinical Trial of Lamivudine in Children",
        ),
    ];
    let hits = [&others[0], &ours, &others[1]];
    let picked = pick(&c, &[id(alive)], Some(title), Some(nejm), &hits);
    assert_eq!(picked.map(|h| &h.ids[0]), Some(&ours.ids[0]));
    // Titled after a notice's words, too.
    let mut marked = ours.clone();
    marked.work.title = Some(format!("Correction: {title}"));
    let picked = pick(
        &c,
        &[id(alive)],
        Some(title),
        Some(nejm),
        &[&others[0], &marked],
    );
    assert_eq!(picked.map(|h| &h.ids[0]), Some(&ours.ids[0]));
    // Only other articles' corrections: none is this one's, even alone.
    assert!(
        pick(
            &c,
            &[id(alive)],
            Some(title),
            Some(nejm),
            &[&others[0], &others[1]]
        )
        .is_none()
    );
    assert!(pick(&c, &[id(alive)], Some(title), Some(nejm), &[&others[0]]).is_none());
}
