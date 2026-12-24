//! Every source that fails during a call is named: verify's lookups when
//! another source found the work, the asks for its notices; lookup's
//! extras; identify's lookups. And verify asks for the verdict's work's
//! notices as a full lookup does.

mod common;

use std::sync::Arc;

use aspero_core::{Notice, NoticeKind, PartialDate, SourceRecord};
use aspero_engine::{EngineError, Extras, InputLookup};
use common::*;

/// The registry (it reports notices), down or answering with `works`.
fn registry(works: Vec<SourceRecord>, down: bool) -> Arc<Scripted> {
    let mut crossref = Scripted::new("crossref").with(works);
    crossref.caps.notices = true;
    if down {
        crossref = crossref.down();
    }
    Arc::new(crossref)
}

fn providers(errors: &[EngineError]) -> Vec<String> {
    errors
        .iter()
        .map(|e| match e {
            EngineError::Provider { provider, .. } => provider.to_string(),
            other => other.to_string(),
        })
        .collect()
}

fn claim() -> aspero_core::Claim {
    aspero_core::Claim::from_text(
        "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521:436-444. \
         doi:10.1038/nature14539",
    )
}

#[tokio::test]
async fn verify_takes_the_registrys_notices_for_its_verdicts_work() {
    let openalex = Arc::new(Scripted::new("openalex").with(vec![deep_learning()]));
    let mut registered = deep_learning();
    registered.source = aspero_core::ProviderId::from_static("crossref");
    let mut retraction = Notice::new(NoticeKind::Retraction);
    retraction.date = Some(PartialDate::from_year(2020));
    registered.work.notices = vec![retraction];
    let engine = engine(vec![openalex, registry(vec![registered], false)]);

    let v = engine.verify(&claim(), 5).await;
    assert_eq!(v.verdict.as_str(), "verified", "{v:?}");
    let kinds: Vec<&NoticeKind> = v.notices.iter().map(|n| &n.kind).collect();
    assert_eq!(kinds, [&NoticeKind::Retraction], "{v:?}");
    assert!(v.report.failures().is_empty());
}

#[tokio::test(start_paused = true)]
async fn verify_names_a_registry_down_when_asked_for_notices() {
    let openalex = Arc::new(Scripted::new("openalex").with(vec![deep_learning()]));
    let engine = engine(vec![openalex, registry(Vec::new(), true)]);

    let v = engine.verify(&claim(), 5).await;
    // Found and verified all the same: the failure is only of notices.
    assert_eq!(v.verdict.as_str(), "verified", "{v:?}");
    assert!(v.report.errors.is_empty(), "{:?}", v.report.errors);
    assert_eq!(providers(&v.report.failures()), ["crossref"]);
}

#[tokio::test(start_paused = true)]
async fn verify_names_a_lookup_that_failed_where_another_found_the_work() {
    let down = Arc::new(Scripted::new("openalex").down());
    let found = Arc::new(Scripted::new("datacite").with(vec![deep_learning()]));
    let engine = engine(vec![down, found]);

    let v = engine.verify(&claim(), 5).await;
    assert_eq!(v.verdict.as_str(), "verified", "{v:?}");
    // Once, however often it was asked.
    assert_eq!(providers(&v.report.failures()), ["openalex"]);
}

#[tokio::test(start_paused = true)]
async fn a_full_lookup_names_a_registry_down() {
    let openalex = Arc::new(Scripted::new("openalex").with(vec![deep_learning()]));
    let engine = engine(vec![openalex, registry(Vec::new(), true)]);

    let report = engine
        .lookup_inputs(&["10.1038/nature14539".into()], Extras::full())
        .await;
    let InputLookup::Looked(looked) = &report.items[0] else {
        panic!("{report:?}");
    };
    assert!(looked.result.record.is_some());
    assert_eq!(providers(&looked.result.errors), ["crossref"]);

    // Without `full`, nothing more is asked, so nothing failed.
    let lean = engine
        .lookup_inputs(&["10.1038/nature14539".into()], Extras::default())
        .await;
    let InputLookup::Looked(looked) = &lean.items[0] else {
        panic!("{lean:?}");
    };
    assert!(
        looked.result.errors.is_empty(),
        "{:?}",
        looked.result.errors
    );
}

#[tokio::test(start_paused = true)]
async fn identify_names_the_sources_that_failed_when_nothing_is_identified() {
    let down = Arc::new(Scripted::new("openalex").down());
    let engine = engine(vec![down]);
    let page = "Deep learning\nYann LeCun, Yoshua Bengio & Geoffrey Hinton\n\
                Nature 521, 436-444 (2015). doi:10.1038/nature14539\n";

    let report = engine.identify(page, None, None).await;
    assert!(report.identified.is_none());
    assert_eq!(providers(&report.errors), ["openalex"]);
}
