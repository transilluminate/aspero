//! Where free copies are: filled in from other providers, and kept when
//! candidates merge.

mod common;

use std::sync::Arc;

use aspero_core::{
    Claim, Field, FieldSet, IdKind, OpenAccess, OpenAccessCopy, SourceRecord, WorkId,
};
use common::*;

fn free_pdf(mut record: SourceRecord, source: &str) -> SourceRecord {
    let mut oa = OpenAccess::default();
    oa.is_oa = true;
    oa.pdf_url = Some("https://example.org/free.pdf".into());
    oa.source = Some(source.into());
    record.work.open_access = Some(oa);
    record
}

fn without_open_access(mut s: Scripted) -> Scripted {
    s.caps.fields = FieldSet::ALL.difference(FieldSet::of(&[Field::OpenAccess]));
    s
}

#[tokio::test]
async fn lookups_borrow_open_access_from_providers_that_report_it() {
    let crossref = Arc::new(without_open_access(
        Scripted::new("crossref").with(vec![deep_learning()]),
    ));
    let europepmc =
        Arc::new(Scripted::new("europepmc").with(vec![free_pdf(deep_learning(), "europepmc")]));
    let engine = engine(vec![crossref, europepmc.clone()]);
    let doi: WorkId = "10.1038/nature14539".parse().unwrap();

    let mut report = engine.lookup(&[doi], FieldSet::DEFAULT).await;
    let record = report.results[0].record.as_ref().unwrap();
    assert_eq!(record.source.as_str(), "crossref");
    assert!(record.work.open_access.is_none());

    engine.add_open_access(&mut report).await;
    let record = report.results[0].record.as_ref().unwrap();
    let oa = record.work.open_access.as_ref().unwrap();
    assert_eq!(oa.source.as_deref(), Some("europepmc"), "provenance kept");
    assert_eq!(
        record.source.as_str(),
        "crossref",
        "the record stays Crossref's"
    );
}

#[tokio::test]
async fn merged_candidates_keep_a_free_copy_whichever_record_wins() {
    // The matcher's record wins (it's first and as good); OpenAlex's,
    // merged into it, knows the free copy.
    let crossref = Arc::new(Scripted::new("crossref").matcher(vec![deep_learning()]));
    let openalex = Arc::new(
        Scripted::new("openalex")
            .keyword()
            .with(vec![free_pdf(deep_learning(), "openalex")]),
    );
    let engine = engine(vec![openalex, crossref]);
    let report = engine
        .resolve(
            &Claim::from_text("LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015."),
            5,
        )
        .await;

    let best = &report.candidates[0];
    assert_eq!(best.sightings.len(), 2);
    assert_eq!(best.record.source.as_str(), "crossref");
    let oa = best.record.work.open_access.as_ref().unwrap();
    assert_eq!(oa.source.as_deref(), Some("openalex"));
}

fn id(s: &str) -> WorkId {
    s.parse().unwrap()
}

const DOI: &str = "10.1038/nature14539";

fn open_at(mut record: SourceRecord, source: &str, url: &str, pdf: Option<&str>) -> SourceRecord {
    let mut copy = OpenAccessCopy::default();
    copy.url = Some(url.into());
    copy.pdf_url = pdf.map(Into::into);
    let mut oa = OpenAccess::default();
    oa.is_oa = true;
    oa.url.clone_from(&copy.url);
    oa.pdf_url.clone_from(&copy.pdf_url);
    oa.source = Some(source.into());
    oa.add_copies([copy]);
    record.work.open_access = Some(oa);
    record
}

/// Europe PMC: lists corrections, and is the index of PMIDs.
fn index(works: Vec<SourceRecord>) -> Scripted {
    let mut index = Scripted::new("europepmc").with(works);
    index.caps.lookup_kinds = vec![IdKind::Doi, IdKind::Pmid, IdKind::Pmcid];
    index.caps.final_misses = vec![IdKind::Pmid];
    index.caps.corrections = true;
    index
}

const PMC_PAGE: &str = "https://europepmc.org/articles/PMC1234567";

/// Europe PMC's record of the work, free there, with its PMID and PMCID.
fn indexed() -> SourceRecord {
    let mut record = open_at(deep_learning(), "europepmc", PMC_PAGE, None);
    record.ids = vec![id(DOI), id("pmid:26017442"), id("PMC1234567")];
    record
}

fn crossref() -> Arc<Scripted> {
    Arc::new(without_open_access(
        Scripted::new("crossref").with(vec![deep_learning()]),
    ))
}

fn has_places(ids: &[WorkId]) -> bool {
    ids.contains(&id("pmid:26017442")) && ids.contains(&id("PMC1234567"))
}

/// Asked for a verified work's notices, Europe PMC's record gives its
/// PMID, PMCID and open access too, at once or after the batch (#340).
#[tokio::test]
async fn a_verified_work_keeps_what_the_index_says_of_it() {
    use futures::StreamExt as _;
    let engine = engine(vec![crossref(), Arc::new(index(vec![indexed()]))]);
    let claim = Claim::from_text(format!("LeCun Y. Deep learning. 2015. doi:{DOI}"));

    let one = engine.verify(&claim, 5).await;
    let claims = [claim];
    let mut batch = engine.verify_batch(&claims, 5);
    let (_, mut late) = batch.next().await.unwrap();
    assert!(batch.next().await.is_none());
    for l in batch.late_notices().await {
        late.take_late_notices(&l);
    }
    assert_eq!(one.verdict, late.verdict);
    for v in [one, late] {
        let best = &v.report.candidates[v.best_match.unwrap()];
        assert!(has_places(&best.ids), "{:?}", best.ids);
        let oa = best.record.work.open_access.as_ref().unwrap();
        assert_eq!(oa.source.as_deref(), Some("europepmc"));
        assert_eq!(best.record.source.as_str(), "crossref");
    }
}

/// An erratum's record in PubMed may give the article's DOI: nothing of it
/// is the article's.
#[tokio::test]
async fn nothing_is_taken_from_another_works_record() {
    let mut erratum = indexed();
    erratum.work.title = Some("Erratum: a different thing entirely".into());
    let mut elsewhere = indexed();
    elsewhere.work.issued = Some(aspero_core::PartialDate::from_year(1999));
    for other in [erratum, elsewhere] {
        let engine = engine(vec![crossref(), Arc::new(index(vec![other]))]);
        let mut report = engine.lookup(&[id(DOI)], FieldSet::DEFAULT).await;
        engine.add_notices(&mut report).await;
        engine.add_open_access(&mut report).await;
        let record = report.results[0].record.as_ref().unwrap();
        assert_eq!(record.ids, deep_learning().ids);
        assert_eq!(record.work.open_access, None);
        let asked = engine.open_access(&[record]).await;
        assert_eq!(asked.works[0].open_access, None);
        assert!(asked.works[0].gained_ids.is_empty());
    }
}

/// A full lookup's open access is the first source's still, though the
/// index was asked before, for notices; with the index's copy beside it.
#[tokio::test]
async fn the_indexs_open_access_doesnt_displace_the_first_sources() {
    const PAGE: &str = "https://www.nature.com/articles/nature14539";
    let openalex = open_at(deep_learning(), "openalex", PAGE, None);
    // Crossref's record is found first; OpenAlex is asked before the index.
    let engine = engine(vec![
        crossref(),
        Arc::new(Scripted::new("openalex").with(vec![openalex])),
        Arc::new(index(vec![indexed()])),
    ]);
    let mut report = engine.lookup(&[id(DOI)], FieldSet::DEFAULT).await;
    engine.add_notices(&mut report).await;
    engine.add_open_access(&mut report).await;
    let record = report.results[0].record.as_ref().unwrap();
    assert!(has_places(&record.ids));
    let oa = record.work.open_access.as_ref().unwrap();
    assert_eq!(oa.source.as_deref(), Some("openalex"));
    let pages: Vec<_> = oa.copies.iter().filter_map(|c| c.url.as_deref()).collect();
    assert_eq!(pages, [PAGE, PMC_PAGE]);
}

/// Works in hand: every source that knows is asked; one closed at the
/// first is free at the second, one with a PDF isn't asked about, and a
/// source that fails is named.
#[tokio::test]
async fn works_in_hand_are_asked_about_at_every_source() {
    let mut closed = OpenAccess::default();
    closed.status = Some("closed".into());
    closed.source = Some("openalex".into());
    let mut at_openalex = deep_learning();
    at_openalex.source = aspero_core::ProviderId::from_static("openalex");
    at_openalex.work.open_access = Some(closed);
    let mut work = deep_learning();
    work.source = aspero_core::ProviderId::from_static("crossref");

    let openalex = || Scripted::new("openalex").with(vec![at_openalex.clone()]);
    let both = engine(vec![Arc::new(openalex()), Arc::new(index(vec![indexed()]))]);
    let report = both.open_access(&[&work]).await;
    let found = &report.works[0];
    let oa = found.open_access.as_ref().unwrap();
    assert!(oa.is_oa);
    assert_eq!(oa.source.as_deref(), Some("europepmc"));
    assert!(has_places(&found.gained_ids) && found.gained_ids.len() == 2);
    assert!(found.errors.is_empty());
    let names = |asked: &[aspero_core::ProviderId]| -> Vec<String> {
        asked.iter().map(ToString::to_string).collect()
    };
    assert_eq!(names(&found.asked), ["openalex", "europepmc"]);
    // Not its own source, which has said.
    let report = both.open_access(&[&at_openalex]).await;
    assert_eq!(names(&report.works[0].asked), ["europepmc"]);

    let with_pdf = free_pdf(work.clone(), "openalex");
    let down = engine(vec![
        Arc::new(openalex()),
        Arc::new(index(Vec::new()).down()),
    ]);
    let report = down.open_access(&[&work, &with_pdf]).await;
    assert_eq!(report.works[0].errors.len(), 1);
    assert_eq!(names(&report.works[0].asked), ["openalex", "europepmc"]);
    assert!(!report.works[0].open_access.as_ref().unwrap().is_oa);
    assert_eq!(report.works[1].open_access, with_pdf.work.open_access);
    assert!(report.works[1].errors.is_empty() && report.works[1].asked.is_empty());
}
