//! A notice (a correction, retraction or expression of concern) has no
//! abstract: none is taken for one from a provider that reads abstracts off
//! publishers' pages (OpenAlex), whose text for one is often another item's
//! from the same page. A deposited one (Crossref's) is the notice's own and
//! stands; an article keeps its abstract, whatever its title's words.

mod common;

use std::sync::Arc;

use aspero_core::{
    FieldSet, NoticeFor, NoticeKind, ProviderId, ResiliencePolicy, SearchQuery, SourceRecord,
    WorkId,
};
use aspero_engine::{Cache, Engine, SqliteCache};
use common::*;
use jiff::Timestamp;

fn id(s: &str) -> WorkId {
    s.parse().unwrap()
}

/// A letter's text, as OpenAlex holds it for the correction printed beside
/// it (10.1001/jama.2020.20143, "Error in Table").
const LETTER: &str = "in a higher number of cognitive events. However, a recent meta-analysis…";
const NOTICE: &str = "In the Original Investigation, there was an error in Table 2.";
const ARTICLE: &str = "Hyponatraemia corrected too fast risks osmotic demyelination…";

fn erratum() -> SourceRecord {
    with_abstract(
        work(
            "openalex",
            &["10.1001/jama.2020.20143"],
            "Error in Table",
            &[],
            2020,
        ),
        LETTER,
    )
}

/// An article whose title starts with a notice's word.
fn article() -> SourceRecord {
    with_abstract(
        work(
            "openalex",
            &["10.1000/hyponatraemia"],
            "Correction of hyponatraemia",
            &["Sterns"],
            2015,
        ),
        ARTICLE,
    )
}

fn openalex(works: Vec<SourceRecord>) -> Arc<Scripted> {
    let mut openalex = Scripted::new("openalex").keyword().with(works);
    openalex.caps.page_abstracts = true;
    Arc::new(openalex)
}

async fn abstracts(engine: &Engine, records: &[&SourceRecord]) -> Vec<Option<(String, String)>> {
    let report = engine.abstracts(records).await;
    report
        .found
        .into_iter()
        .map(|a| a.map(|a| (a.source.to_string(), a.text)))
        .collect()
}

#[tokio::test]
async fn a_notices_page_text_is_no_abstract_but_its_deposited_one_is() {
    let crossref = Arc::new(Scripted::new("crossref").with(vec![with_abstract(
        work(
            "crossref",
            &["10.1001/jama.2020.20143"],
            "Error in Table",
            &[],
            2020,
        ),
        NOTICE,
    )]));
    let engine = engine(vec![openalex(vec![erratum(), article()]), crossref]);
    let report = engine
        .lookup(
            &[id("10.1001/jama.2020.20143"), id("10.1000/hyponatraemia")],
            FieldSet::DEFAULT,
        )
        .await;
    let records: Vec<&SourceRecord> = report
        .results
        .iter()
        .map(|r| r.record.as_ref().unwrap())
        .collect();
    assert_eq!(records[0].source.as_str(), "openalex");
    assert_eq!(
        records[0].work.abstract_text, None,
        "the record carries none"
    );
    assert_eq!(records[1].work.abstract_text.as_deref(), Some(ARTICLE));

    assert_eq!(
        abstracts(&engine, &records).await,
        [
            Some(("crossref".into(), NOTICE.into())),
            Some(("openalex".into(), ARTICLE.into())),
        ]
    );
}

#[tokio::test]
async fn no_provider_reading_pages_gives_a_notice_one() {
    // Crossref's record is the one asked about, and has none; OpenAlex's
    // text is refused, as it would be on its own record. The work is a
    // notice by what Crossref says it corrects, not by its title.
    let mut notice = work(
        "crossref",
        &["10.1000/notice"],
        "Reproducibility of rasterstereography",
        &[],
        2010,
    );
    notice.work.notice_for = vec![NoticeFor::new(
        NoticeKind::Correction,
        id("10.1000/original"),
    )];
    let page = with_abstract(
        work(
            "openalex",
            &["10.1000/notice"],
            "Reproducibility of rasterstereography",
            &[],
            2010,
        ),
        LETTER,
    );
    let engine = engine(vec![
        openalex(vec![page]),
        Arc::new(Scripted::new("crossref").with(vec![notice.clone()])),
    ]);
    assert_eq!(abstracts(&engine, &[&notice]).await, [None]);

    // Stamped on its own DOI, a retraction leaves the record the article,
    // with its abstract.
    let mut retracted = with_abstract(
        work("openalex", &["10.1000/retracted"], "A study", &[], 2010),
        ARTICLE,
    );
    retracted.work.notice_for = vec![NoticeFor::new(
        NoticeKind::Retraction,
        id("10.1000/retracted"),
    )];
    assert_eq!(
        abstracts(&engine, &[&retracted]).await,
        [Some(("openalex".into(), ARTICLE.into()))]
    );
}

#[tokio::test]
async fn a_cached_notice_serves_no_abstract() {
    // Cached by an earlier version, with the page's text.
    let cache = Arc::new(SqliteCache::open_in_memory().unwrap());
    let key = id("10.1001/jama.2020.20143");
    cache
        .put_lookups(
            &ProviderId::from_static("openalex"),
            &[(&key, Some(&erratum()))],
            Timestamp::now(),
        )
        .unwrap();
    let mut provider = Scripted::new("openalex");
    provider.caps.page_abstracts = true;
    let engine = Engine::builder()
        .provider(Arc::new(provider), ResiliencePolicy::default(), 0)
        .cache(cache)
        .build();
    let report = engine.lookup(&[key], FieldSet::DEFAULT).await;
    let record = report.results[0].record.as_ref().unwrap();
    assert_eq!(record.work.title.as_deref(), Some("Error in Table"));
    assert_eq!(record.work.abstract_text, None);
}

#[tokio::test]
async fn a_notice_found_by_search_has_no_abstract() {
    let engine = engine(vec![openalex(vec![erratum(), article()])]);
    for (query, text) in [
        ("Error in Table", None),
        ("Correction of hyponatraemia", Some(ARTICLE)),
    ] {
        let report = engine
            .search(Some("openalex"), &SearchQuery::new(query))
            .await
            .unwrap();
        let hit = &report.page.hits[0].record.work;
        assert_eq!(hit.abstract_text.as_deref(), text, "{query}");
    }
}
