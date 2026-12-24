//! `add_notices`: editorial notices in both directions from the provider
//! that reports them (Crossref), onto records another provider supplied.

mod common;

use std::sync::Arc;

use aspero_core::{FieldSet, Notice, NoticeFor, NoticeKind, PartialDate, WorkId};
use common::*;

fn id(s: &str) -> WorkId {
    s.parse().unwrap()
}

#[tokio::test]
async fn originals_and_their_corrections_point_at_each_other() {
    let mut guideline = work("openalex", &["10.1161/cir.1415"], "Guideline", &LECUN, 2026);
    let mut erratum = work(
        "openalex",
        &["10.1161/cir.1462"],
        "Correction to: Guideline",
        &[],
        2026,
    );
    let openalex =
        Arc::new(Scripted::new("openalex").with(vec![guideline.clone(), erratum.clone()]));

    let mut correction = Notice::new(NoticeKind::Correction);
    correction.notice = Some(id("10.1161/cir.1462"));
    guideline.work.notices = vec![correction.clone()];
    erratum.work.notice_for = vec![NoticeFor::new(
        NoticeKind::Correction,
        id("10.1161/cir.1415"),
    )];
    let mut crossref = Scripted::new("crossref").with(vec![guideline, erratum]);
    crossref.caps.notices = true;
    let crossref = Arc::new(crossref);

    let engine = engine(vec![openalex, crossref]);
    let mut report = engine
        .lookup(
            &[id("10.1161/cir.1415"), id("10.1161/cir.1462")],
            FieldSet::DEFAULT,
        )
        .await;
    let source = |i: usize| {
        report.results[i]
            .record
            .as_ref()
            .unwrap()
            .source
            .to_string()
    };
    assert_eq!(
        (source(0), source(1)),
        ("openalex".into(), "openalex".into())
    );

    engine.add_notices(&mut report).await;
    let work = |i: usize| &report.results[i].record.as_ref().unwrap().work;
    // Dated from the notice's own record, which the source didn't give.
    let mut dated = correction.clone();
    dated.date = Some(PartialDate::from_year(2026));
    assert_eq!(work(0).notices, [dated]);
    assert_eq!(work(1).notice_for[0].work, id("10.1161/cir.1415"));

    // Merging again adds nothing.
    engine.add_notices(&mut report).await;
    let work = |i: usize| &report.results[i].record.as_ref().unwrap().work;
    assert_eq!((work(0).notices.len(), work(1).notice_for.len()), (1, 1));
}

#[tokio::test]
async fn a_notice_flagged_as_retracted_names_itself_as_the_notice() {
    // OpenAlex flags the withdrawal notice (Cochrane .pub3) as retracted.
    let mut flagged = work(
        "openalex",
        &["10.1002/x.pub3"],
        "Withdrawn review",
        &[],
        2015,
    );
    flagged.work.notices = vec![Notice::new(NoticeKind::Retraction)];
    let openalex = Arc::new(Scripted::new("openalex").with(vec![flagged]));
    // Crossref knows it is the notice withdrawing .pub2.
    let mut notice = work(
        "crossref",
        &["10.1002/x.pub3"],
        "Withdrawn review",
        &[],
        2015,
    );
    notice.work.notice_for = vec![NoticeFor::new(NoticeKind::Withdrawal, id("10.1002/x.pub2"))];
    let mut crossref = Scripted::new("crossref").with(vec![notice]);
    crossref.caps.notices = true;

    let engine = engine(vec![openalex, Arc::new(crossref)]);
    let mut report = engine
        .lookup(&[id("10.1002/x.pub3")], FieldSet::DEFAULT)
        .await;
    engine.add_notices(&mut report).await;

    let work = &report.results[0].record.as_ref().unwrap().work;
    assert_eq!(work.notices.len(), 1, "flagged, still");
    assert_eq!(work.notices[0].notice, Some(id("10.1002/x.pub3")));
}

#[tokio::test]
async fn pubmeds_corrections_come_from_the_index_that_lists_them() {
    // 10.1055/a-2863-8314 (ESGE 2026): OpenAlex answers, Crossref names
    // no notice, PubMed (through Europe PMC) lists the erratum.
    let ids = ["10.1055/a-2863-8314", "pmid:42127996"];
    let guideline = work("openalex", &ids, "ESGE guideline", &LECUN, 2026);
    let openalex = Arc::new(Scripted::new("openalex").with(vec![guideline.clone()]));
    let mut registered = guideline.clone();
    registered.source = aspero_core::ProviderId::from_static("crossref");
    let mut crossref = Scripted::new("crossref").with(vec![registered]);
    crossref.caps.notices = true;
    let mut indexed = work("europepmc", &ids, "ESGE guideline", &LECUN, 2026);
    let mut erratum = Notice::new(NoticeKind::Correction);
    erratum.notice = Some(id("10.1055/a-2881-7411"));
    erratum.date = Some(PartialDate::new(2026, Some(8), None).unwrap());
    erratum.source = Some("europepmc".into());
    indexed.work.notices = vec![erratum.clone()];
    let mut europepmc = Scripted::new("europepmc").with(vec![indexed]);
    europepmc.caps.lookup_kinds = vec![aspero_core::IdKind::Pmid, aspero_core::IdKind::Doi];
    europepmc.caps.corrections = true;
    let europepmc = Arc::new(europepmc);

    let engine = engine(vec![openalex, Arc::new(crossref), europepmc.clone()]);
    let mut report = engine
        .lookup(&[id("10.1055/a-2863-8314")], FieldSet::DEFAULT)
        .await;
    assert_eq!(
        report.results[0].record.as_ref().unwrap().source.as_str(),
        "openalex"
    );
    engine.add_notices(&mut report).await;
    let work = &report.results[0].record.as_ref().unwrap().work;
    assert_eq!(work.notices.len(), 1);
    assert_eq!(work.notices[0].kind, NoticeKind::Correction);
    assert_eq!(work.notices[0].notice, erratum.notice);

    // Merging again lists it once.
    engine.add_notices(&mut report).await;
    let work = &report.results[0].record.as_ref().unwrap().work;
    assert_eq!(work.notices.len(), 1);
}

/// 10.1093/jac/dkr450 (JAC 2012), minimised: PubMed names its erratum by
/// reference alone; Crossref's citation matcher finds it, deposited under
/// the guideline's own title, beside the guideline itself.
#[tokio::test]
async fn an_erratum_named_by_reference_alone_is_found_in_the_registry() {
    // As read now, and undated, as cached before "N Engl J Med 2002 Sep
    // 19;…" (no full stop after the journal) was dated.
    for listed in [PartialDate::new(2012, Some(5), None), None] {
        an_erratum_cited_by_reference(listed).await;
    }
}

async fn an_erratum_cited_by_reference(listed: Option<PartialDate>) {
    let ids = ["10.1093/jac/dkr450", "pmid:22086858"];
    let jac = "Journal of Antimicrobial Chemotherapy";
    let title = "Guidelines for the diagnosis and antibiotic treatment of endocarditis in adults";
    let mut guideline = work("openalex", &ids, title, &LECUN, 2011);
    guideline.work.container_title = Some(jac.into());
    guideline.work.volume = Some("67".into());
    guideline.work.page = Some("269-289".into());
    let openalex = Arc::new(Scripted::new("openalex").with(vec![guideline.clone()]));

    let reference = "J Antimicrob Chemother. 2012 May;67(5):1304";
    let mut indexed = guideline.clone();
    let mut unnamed = Notice::new(NoticeKind::Correction);
    unnamed.date = listed;
    unnamed.source = Some("europepmc".into());
    indexed.work.notices = vec![unnamed];
    indexed.raw = aspero_core::Raw::json(&serde_json::json!({
        "pmid": "22086858", "doi": "10.1093/jac/dkr450",
        "journalInfo": {"journal": {"title": "The Journal of antimicrobial chemotherapy",
            "isoabbreviation": "J Antimicrob Chemother", "issn": "0305-7453", "essn": "1460-2091"}},
        "commentCorrectionList": {"commentCorrection": [
            {"source": "MED", "type": "Erratum in", "reference": reference}]}
    }));
    let mut europepmc = Scripted::new("europepmc").with(vec![indexed]);
    europepmc.caps.lookup_kinds = vec![aspero_core::IdKind::Pmid, aspero_core::IdKind::Doi];
    europepmc.caps.corrections = true;

    let mut erratum = work("crossref", &["10.1093/jac/dks039"], title, &[], 2012);
    erratum.work.issued = PartialDate::new(2012, Some(2), Some(14));
    erratum.work.container_title = Some(jac.into());
    erratum.work.volume = Some("67".into());
    erratum.work.page = Some("1304-1304".into());
    let mut registered = guideline.clone();
    registered.source = aspero_core::ProviderId::from_static("crossref");
    let mut crossref = Scripted::new("crossref")
        .with(vec![registered.clone()])
        .matcher(vec![registered, erratum]);
    crossref.caps.notices = true;
    let crossref = Arc::new(crossref);

    let engine = engine(vec![openalex, crossref.clone(), Arc::new(europepmc)]);
    let mut report = engine
        .lookup(&[id("10.1093/jac/dkr450")], FieldSet::DEFAULT)
        .await;
    engine.add_notices(&mut report).await;
    let work = &report.results[0].record.as_ref().unwrap().work;
    let [notice] = &work.notices[..] else {
        panic!("{:?}", work.notices)
    };
    assert_eq!(notice.notice, Some(id("10.1093/jac/dks039")));
    // Dated by its own record: online in February, in May's issue.
    assert_eq!(notice.date, PartialDate::new(2012, Some(2), Some(14)));
    assert_eq!(notice.deposited, PartialDate::new(2012, Some(5), None));

    // Asked by its reference, in its journal, that year or the one before.
    let sent = crossref.sent();
    let [query] = &sent[..] else {
        panic!("{sent:?}")
    };
    assert_eq!(query.mode, aspero_core::SearchMode::Citation);
    assert_eq!(query.text, reference);
    assert_eq!(
        query.extra.get("filter").map(String::as_str),
        Some("issn:0305-7453,issn:1460-2091")
    );

    // Asked again, it is listed once.
    engine.add_notices(&mut report).await;
    let work = &report.results[0].record.as_ref().unwrap().work;
    assert_eq!(work.notices.len(), 1, "{:?}", work.notices);
}

/// The hernia guidelines' corrigendum (10.1093/bjsopen/zrae034, PMID 38484113),
/// found by DOI alone: Europe PMC's record says what it corrects. Another
/// record giving the DOI (an erratum's, in PubMed) says nothing of it.
#[tokio::test]
async fn a_notice_found_by_doi_alone_says_what_it_corrects() {
    let doi = "10.1093/bjsopen/zrae034";
    let title = "Corrigendum to: Update of the international HerniaSurge guidelines";
    let mut found = work("crossref", &[doi], title, &[], 2024);
    found.work.volume = Some("8".into());
    found.work.page = Some("zrae034".into());
    let mut crossref = Scripted::new("crossref").with(vec![found.clone()]);
    crossref.caps.notices = true;

    let mut indexed = work("europepmc", &[doi, "pmid:38484113"], title, &[], 2024);
    indexed.work.volume = Some("8".into());
    indexed.work.page = Some("zrae034".into());
    indexed.work.notice_for = vec![NoticeFor::new(
        NoticeKind::Correction,
        id("10.1093/bjsopen/zrad080"),
    )];
    let mut europepmc = Scripted::new("europepmc").with(vec![indexed.clone()]);
    europepmc.caps.lookup_kinds = vec![aspero_core::IdKind::Pmid, aspero_core::IdKind::Doi];
    europepmc.caps.corrections = true;

    let engine = engine(vec![Arc::new(crossref), Arc::new(europepmc)]);
    let mut report = engine.lookup(&[id(doi)], FieldSet::DEFAULT).await;
    assert_eq!(
        report.results[0].record.as_ref().unwrap().source.as_str(),
        "crossref"
    );
    engine.add_notices(&mut report).await;
    let work = &report.results[0].record.as_ref().unwrap().work;
    assert_eq!(work.notice_for.len(), 1);
    assert_eq!(work.notice_for[0].work, id("10.1093/bjsopen/zrad080"));
    assert_eq!(
        work.work_type,
        Some(aspero_core::WorkType::Other("erratum".into()))
    );

    // Another work's record giving the DOI: elsewhere in another volume.
    indexed.work.volume = Some("7".into());
    indexed.work.page = Some("zrad080".into());
    let mut crossref = Scripted::new("crossref").with(vec![found]);
    crossref.caps.notices = true;
    let mut europepmc = Scripted::new("europepmc").with(vec![indexed]);
    europepmc.caps.lookup_kinds = vec![aspero_core::IdKind::Pmid, aspero_core::IdKind::Doi];
    europepmc.caps.corrections = true;
    let engine = self::engine(vec![Arc::new(crossref), Arc::new(europepmc)]);
    let mut report = engine.lookup(&[id(doi)], FieldSet::DEFAULT).await;
    engine.add_notices(&mut report).await;
    let work = &report.results[0].record.as_ref().unwrap().work;
    assert!(work.notice_for.is_empty(), "{:?}", work.notice_for);
}

/// SNAP's trial, minimised: PubMed links a notice Crossref says corrects
/// another work; that link goes. One the trial's own, one naming neither,
/// and one naming the statement the work itself revises (as Genet Med's
/// focused revision and its correction both name the 2011 original) stay.
#[tokio::test]
async fn a_pubmed_link_the_registry_contradicts_is_dropped() {
    let trial = "10.1016/s0140-6736(13)62062-0";
    let ids = [trial, "pmid:24290406"];
    let mut record = work("openalex", &ids, "Acetylcysteine trial", &LECUN, 2014);
    record.work.notice_for = vec![NoticeFor::new(NoticeKind::NewVersion, id("10.1000/orig"))];
    let openalex = Arc::new(Scripted::new("openalex").with(vec![record.clone()]));

    let linked = |doi: &str| {
        let mut n = Notice::new(NoticeKind::Correction);
        n.notice = Some(id(doi));
        n.source = Some("europepmc".into());
        n
    };
    let mut indexed = record.clone();
    indexed.work.notice_for.clear();
    indexed.work.notices = [
        "10.1000/other",
        "10.1000/ours",
        "10.1000/silent",
        "10.1000/revised",
    ]
    .map(linked)
    .to_vec();
    let mut europepmc = Scripted::new("europepmc").with(vec![indexed]);
    europepmc.caps.lookup_kinds = vec![aspero_core::IdKind::Pmid, aspero_core::IdKind::Doi];
    europepmc.caps.corrections = true;

    let notice = |doi: &str, updates: Option<&str>| {
        let mut n = work("crossref", &[doi], "Department of Error", &[], 2016);
        n.work.notice_for = updates
            .map(|u| NoticeFor::new(NoticeKind::Correction, id(u)))
            .into_iter()
            .collect();
        n
    };
    let mut registered = record.clone();
    registered.work.notice_for.clear();
    let mut crossref = Scripted::new("crossref").with(vec![
        registered,
        notice("10.1000/other", Some("10.1016/s0140-6736(16)00001-1")),
        notice("10.1000/ours", Some(trial)),
        notice("10.1000/silent", None),
        notice("10.1000/revised", Some("10.1000/orig")),
    ]);
    crossref.caps.notices = true;

    let engine = engine(vec![openalex, Arc::new(crossref), Arc::new(europepmc)]);
    let mut report = engine.lookup(&[id(trial)], FieldSet::DEFAULT).await;
    engine.add_notices(&mut report).await;
    let work = &report.results[0].record.as_ref().unwrap().work;
    let kept: Vec<String> = work
        .notices
        .iter()
        .filter_map(|n| n.notice.as_ref().map(ToString::to_string))
        .collect();
    assert_eq!(
        kept,
        [
            "doi:10.1000/ours",
            "doi:10.1000/silent",
            "doi:10.1000/revised"
        ]
    );
}

/// A work retracted in place names itself as its notice: the retraction
/// is dated as the source says, not by the work's own publication.
#[tokio::test]
async fn a_work_retracted_in_place_keeps_its_retractions_date() {
    let mut retracted = work("openalex", &["10.1016/j.rasd.x"], "Autism", &LECUN, 2014);
    let mut retraction = Notice::new(NoticeKind::Retraction);
    retraction.notice = Some(id("10.1016/j.rasd.x"));
    retraction.date = Some(PartialDate::from_year(2023));
    retracted.work.notices = vec![retraction.clone()];
    let openalex = Arc::new(Scripted::new("openalex").with(vec![retracted]));
    let mut crossref = Scripted::new("crossref").with(vec![work(
        "crossref",
        &["10.1016/j.rasd.x"],
        "Autism",
        &LECUN,
        2014,
    )]);
    crossref.caps.notices = true;
    let engine = engine(vec![openalex, Arc::new(crossref)]);

    let mut report = engine
        .lookup(&[id("10.1016/j.rasd.x")], FieldSet::DEFAULT)
        .await;
    engine.add_notices(&mut report).await;
    let work = &report.results[0].record.as_ref().unwrap().work;
    assert_eq!(work.notices, [retraction]);
}
