//! A work found by another work's DOI its record carries is named by that
//! DOI: OpenAlex's record of a reprint, found by the original's DOI.

mod common;

use std::sync::Arc;

use aspero_core::{Claim, PartialDate, Raw, SourceRecord, WorkId, WorkType, canonical};
use aspero_engine::{Extras, InputLookup, Verdict};
use common::*;

// The 2005 Lancet CRASH trial's final results (PMID 15936423), and the CRC
// Press chapter reprinting it in 2026, which OpenAlex merged into one
// record, W2120737609: the chapter's DOI, type and pages, the Lancet's
// date and volume.
const LANCET: &str = "10.1016/s0140-6736(05)66552-x";
const CHAPTER: &str = "10.1201/9781003416197-38";
const TITLE: &str = "Final results of MRC CRASH, a randomised placebo-controlled trial of \
                     intravenous corticosteroid in adults with head injury: outcomes at 6 months";

fn id(s: &str) -> WorkId {
    s.parse().unwrap()
}

fn record(
    source: &'static str,
    ids: &[&str],
    (y, m, d): (i16, u8, Option<u8>),
    kind: WorkType,
    container: &str,
    (volume, page): (Option<&str>, &str),
) -> SourceRecord {
    let mut r = work(source, ids, TITLE, &["Phil J Edwards"], y);
    r.work.issued = PartialDate::new(y, Some(m), d);
    r.work.work_type = Some(kind);
    r.work.container_title = Some(container.into());
    r.work.volume = volume.map(Into::into);
    r.work.page = Some(page.into());
    r
}

/// OpenAlex's W2120737609, minimised: as found by its own DOI, then as
/// found by the Lancet's, which the scripted provider can only find by
/// listing it (the engine adds it to the record OpenAlex answers with).
fn merged() -> Vec<SourceRecord> {
    let mut by_lancet = own_record();
    by_lancet.ids.push(id(LANCET));
    vec![own_record(), by_lancet]
}

fn own_record() -> SourceRecord {
    let mut r = record(
        "openalex",
        &["W2120737609", CHAPTER, "pmid:15936423"],
        (2005, 5, Some(27)),
        WorkType::Chapter,
        "CRC Press eBooks",
        (Some("365"), "201-204"),
    );
    r.raw = Raw::json(&serde_json::json!({
        "id": "https://openalex.org/W2120737609",
        "doi": format!("https://doi.org/{CHAPTER}"),
        "ids": {"doi": format!("https://doi.org/{CHAPTER}")},
        "locations": [
            {"landing_page_url": format!("https://doi.org/{CHAPTER}")},
            {"landing_page_url": format!("https://doi.org/{LANCET}")},
            {"landing_page_url": "https://pubmed.ncbi.nlm.nih.gov/15936423"},
        ],
    }));
    r
}

fn registered_article() -> SourceRecord {
    let mut r = record(
        "crossref",
        &[LANCET],
        (2005, 6, None),
        WorkType::JournalArticle,
        "The Lancet",
        (Some("365"), "1957-1959"),
    );
    r.work.authors.clear();
    r
}

fn registered_chapter() -> SourceRecord {
    record(
        "crossref",
        &[CHAPTER],
        (2026, 7, Some(29)),
        WorkType::Chapter,
        "50 Landmark Papers every Neurosurgeon Should Know",
        (None, "201-204"),
    )
}

fn engine_with(openalex: Vec<SourceRecord>, crossref: Vec<SourceRecord>) -> aspero_engine::Engine {
    let openalex = Scripted::new("openalex").with(openalex);
    let mut crossref = Scripted::new("crossref").with(crossref);
    crossref.caps.notices = true;
    engine(vec![Arc::new(openalex), Arc::new(crossref)])
}

fn looked_up(report: &aspero_engine::InputsReport, i: usize) -> SourceRecord {
    match &report.items[i] {
        InputLookup::Looked(l) => l.result.record.clone().unwrap(),
        InputLookup::Invalid(e) => panic!("{e}"),
    }
}

#[tokio::test]
async fn a_reprints_record_found_by_the_articles_doi_yields_to_the_articles() {
    let engine = engine_with(merged(), vec![registered_article(), registered_chapter()]);
    for extras in [Extras::default(), Extras::full()] {
        let report = engine
            .lookup_inputs(&[LANCET.to_owned(), CHAPTER.to_owned()], extras)
            .await;
        // By the Lancet's DOI: Crossref's record of it, a journal article,
        // with OpenAlex's id, named by the DOI asked.
        let article = looked_up(&report, 0);
        assert_eq!(article.source.as_str(), "crossref", "{extras:?}");
        assert_eq!(article.work.work_type, Some(WorkType::JournalArticle));
        assert_eq!(article.work.container_title.as_deref(), Some("The Lancet"));
        assert_eq!(article.work.page.as_deref(), Some("1957-1959"));
        assert_eq!(article.ids, [id(LANCET), id("openalex:W2120737609")]);
        assert_eq!(canonical(&article.ids), Some(&id(LANCET)));
        // By the chapter's DOI, the record's own: OpenAlex's, as before.
        let chapter = looked_up(&report, 1);
        assert_eq!(chapter.source.as_str(), "openalex", "{extras:?}");
        assert_eq!(canonical(&chapter.ids), Some(&id(CHAPTER)));
    }
}

#[tokio::test]
async fn without_the_registrys_records_the_doi_asked_still_names_the_work() {
    // Crossref down, or without a record of either DOI: OpenAlex's record
    // is served, named by the DOI asked.
    let engine = engine_with(merged(), vec![]);
    let report = engine
        .lookup_inputs(&[LANCET.to_owned()], Extras::default())
        .await;
    let served = looked_up(&report, 0);
    assert_eq!(served.source.as_str(), "openalex");
    assert_eq!(canonical(&served.ids), Some(&id(LANCET)));
    assert!(served.ids.contains(&id(CHAPTER)));
}

#[tokio::test]
async fn one_articles_two_registrations_keep_the_aggregators_record() {
    // A JSTOR DOI beside the publisher's (W2312542315): Crossref's records
    // of the two agree, so OpenAlex's record stands, named by the DOI
    // asked.
    let (jstor, wiley) = ("10.2307/2408204", "10.1111/j.1558-5646.1981.tb04919.x");
    let article = |source, ids: &[&str], page: &str| {
        let mut r = work(source, ids, "Mitochondrial DNA", &["Brown"], 1981);
        r.work.volume = Some("35".into());
        r.work.page = Some(page.into());
        r
    };
    let mut aggregated = article("openalex", &["W2312542315", wiley, jstor], "581-594");
    aggregated.raw = Raw::json(&serde_json::json!({
        "doi": format!("https://doi.org/{wiley}"),
        "locations": [{"landing_page_url": format!("https://doi.org/{wiley}")}],
    }));
    let engine = engine_with(
        vec![aggregated],
        vec![
            article("crossref", &[jstor], "581"),
            article("crossref", &[wiley], "581-594"),
        ],
    );
    let report = engine
        .lookup_inputs(&[jstor.to_owned()], Extras::default())
        .await;
    let served = looked_up(&report, 0);
    assert_eq!(served.source.as_str(), "openalex");
    assert_eq!(canonical(&served.ids), Some(&id(jstor)));
    // Both registrations stay among the ids: an embedder matches stored
    // works on any of them, so the other key still finds this one.
    assert!(served.ids.contains(&id(wiley)), "{:?}", served.ids);
}

#[tokio::test]
async fn a_verify_by_the_articles_doi_names_the_best_match_by_it() {
    let engine = engine_with(merged(), vec![registered_article(), registered_chapter()]);
    let claim = Claim::from_text(format!(
        "Edwards P, et al. {TITLE}. Lancet. 2005;365:1957-9. doi:{LANCET}"
    ));
    let v = engine.verify(&claim, 5).await;
    let best = &v.report.candidates[v.best_match.unwrap()];
    assert_ne!(v.verdict, Verdict::NotFound, "{}", v.reason_text);
    assert_eq!(canonical(&best.ids), Some(&id(LANCET)), "{:?}", best.ids);
    // Cited by the chapter's DOI, the chapter's names it.
    let claim = Claim::from_text(format!(
        "Edwards P. {TITLE}. In: 50 Landmark Papers. CRC Press; 2026:201-4. doi:{CHAPTER}"
    ));
    let v = engine.verify(&claim, 5).await;
    let best = &v.report.candidates[v.best_match.unwrap()];
    assert_eq!(canonical(&best.ids), Some(&id(CHAPTER)), "{:?}", best.ids);
}
