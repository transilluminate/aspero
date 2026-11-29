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
