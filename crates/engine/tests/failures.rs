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

/// Two claims by DOI: "Deep learning", which the registry says was
/// retracted, and "Deep learning for AI".
fn two_claims() -> Vec<aspero_core::Claim> {
    vec![
        aspero_core::Claim::from_text("doi:10.1038/nature14539"),
        aspero_core::Claim::from_text("doi:10.1145/3448250"),
    ]
}

fn retracted_in_registry() -> SourceRecord {
    let mut registered = deep_learning();
    let mut retraction = Notice::new(NoticeKind::Retraction);
    retraction.date = Some(PartialDate::from_year(2020));
    registered.work.notices = vec![retraction];
    registered
}

#[tokio::test]
async fn a_batch_asks_for_its_best_matches_notices_together_at_the_end() {
    use futures::StreamExt as _;
    let openalex =
        Arc::new(Scripted::new("openalex").with(vec![deep_learning(), deep_learning_for_ai()]));
    let crossref = registry(vec![retracted_in_registry(), deep_learning_for_ai()], false);
    let engine = engine(vec![openalex, crossref]);
    let claims = two_claims();

    let mut batch = engine.verify_batch(&claims, 5);
    let mut got = Vec::new();
    while let Some(kv) = batch.next().await {
        got.push(kv);
    }
    // As given, before the notices are asked for.
    assert!(got.iter().all(|(_, v)| v.notices.is_empty()), "{got:?}");
    let late = batch.late_notices().await;
    // Only the claim whose notices changed.
    let indexes: Vec<usize> = late.iter().map(|l| l.index).collect();
    assert_eq!(indexes, [0]);
    assert_eq!(late[0].work.work.notices.len(), 1);
    assert!(late[0].errors.is_empty());
    let (_, v) = got.iter_mut().find(|(k, _)| *k == 0).unwrap();
    let (verdict, best) = (v.verdict, v.best_match);
    v.take_late_notices(&late[0]);
    assert_eq!((v.verdict, v.best_match), (verdict, best));
    // The work given is the best match as it is now.
    let now = v.report.candidates[best.unwrap()].merged_record();
    assert_eq!(late[0].work, now);
    assert_eq!(v.notices[0].kind, NoticeKind::Retraction);
    assert!(
        v.reason_text.contains("; notice: RETRACTED"),
        "{}",
        v.reason_text
    );
    // Asked once.
    assert!(batch.late_notices().await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_batchs_failed_ask_for_notices_is_named_for_each_claim() {
    use futures::StreamExt as _;
    let openalex =
        Arc::new(Scripted::new("openalex").with(vec![deep_learning(), deep_learning_for_ai()]));
    let engine = engine(vec![openalex, registry(Vec::new(), true)]);
    let claims = two_claims();

    let mut batch = engine.verify_batch(&claims, 5);
    while batch.next().await.is_some() {}
    let mut late = batch.late_notices().await;
    late.sort_by_key(|l| l.index);
    // No notices, but not for want of asking: each says who failed.
    let named: Vec<(usize, Vec<String>)> = late
        .iter()
        .map(|l| (l.index, providers(&l.errors)))
        .collect();
    assert_eq!(
        named,
        [
            (0, vec!["crossref".to_owned()]),
            (1, vec!["crossref".to_owned()])
        ]
    );
    assert!(late.iter().all(|l| l.work.work.notices.is_empty()));
}

#[tokio::test(start_paused = true)]
async fn a_slow_registry_holds_a_batch_no_longer_than_the_limit() {
    use futures::StreamExt as _;
    let openalex =
        Arc::new(Scripted::new("openalex").with(vec![deep_learning(), deep_learning_for_ai()]));
    let mut crossref = Scripted::new("crossref")
        .with(vec![retracted_in_registry()])
        .slow_lookups(std::time::Duration::from_secs(600));
    crossref.caps.notices = true;
    let engine = engine(vec![openalex, Arc::new(crossref)]);
    let claims = two_claims();

    let mut batch = engine.verify_batch(&claims, 5);
    while batch.next().await.is_some() {}
    let start = tokio::time::Instant::now();
    let mut late = batch.late_notices().await;
    assert_eq!(start.elapsed(), aspero_engine::NOTICES_WAIT);
    late.sort_by_key(|l| l.index);
    // Neither was answered: each names the registry, timed out.
    let named: Vec<(usize, Vec<String>)> = late
        .iter()
        .map(|l| (l.index, providers(&l.errors)))
        .collect();
    assert_eq!(
        named,
        [
            (0, vec!["crossref".to_owned()]),
            (1, vec!["crossref".to_owned()])
        ]
    );
    assert!(
        late[0].errors[0].to_string().contains("timed out"),
        "{late:?}"
    );
}

/// At the limit, a claim has what arrived for it, and names only the
/// source still out for it: another claim's slow request loses it nothing
/// (#342).
#[tokio::test(start_paused = true)]
async fn a_batch_keeps_what_arrived_by_the_limit() {
    use futures::StreamExt as _;
    let openalex =
        Arc::new(Scripted::new("openalex").with(vec![deep_learning(), deep_learning_for_ai()]));
    let mut crossref =
        Scripted::new("crossref").with(vec![retracted_in_registry(), deep_learning_for_ai()]);
    crossref.caps.notices = true;
    // Slow about one work only.
    crossref.slow_about = Some(deep_learning_for_ai().ids[0].clone());
    // The index knows the slow one's PMID.
    let mut indexed = deep_learning_for_ai();
    indexed.ids.push("pmid:34212345".parse().unwrap());
    let mut index = Scripted::new("europepmc").with(vec![indexed]);
    index.caps.corrections = true;
    let engine = engine(vec![openalex, Arc::new(crossref), Arc::new(index)]);
    let claims = two_claims();

    let mut batch = engine.verify_batch(&claims, 5);
    while batch.next().await.is_some() {}
    let start = tokio::time::Instant::now();
    let mut late = batch.late_notices().await;
    assert_eq!(start.elapsed(), aspero_engine::NOTICES_WAIT);
    late.sort_by_key(|l| l.index);
    let [first, second] = late.as_slice() else {
        panic!("{late:?}")
    };
    assert_eq!(first.work.work.notices.len(), 1);
    assert!(first.work.work.notices[0].kind.is_retraction());
    assert!(second.work.ids.contains(&"pmid:34212345".parse().unwrap()));
    assert_eq!(providers(&second.errors), ["crossref"]);
    // The first's registry answered; at most its notice's date was cut off.
    assert!(!providers(&first.errors).contains(&"europepmc".to_owned()));
    assert!(!providers(&first.errors).contains(&"openalex".to_owned()));
}

/// Nothing is said not to exist while a source that might have it failed;
/// but doi.org's "no" for a DOI is final, whoever else failed.
#[tokio::test(start_paused = true)]
async fn an_identifier_is_missing_only_when_no_source_that_might_have_it_failed() {
    use aspero_core::{Claim, IdKind};
    use aspero_engine::{Reason, Verdict};
    let claim = Claim::from_text("doi:10.5555/12345678");
    let quiet = |id| Scripted::new(id);
    let registry = || {
        let mut doi = quiet("doi");
        doi.caps.final_misses = vec![IdKind::Doi];
        doi
    };

    let unsettled = engine(vec![
        Arc::new(quiet("openalex")),
        Arc::new(registry().down()),
    ]);
    let v = unsettled.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Unverifiable, "{}", v.reason_text);
    assert_eq!(v.reason, Reason::ProvidersFailed);
    assert_eq!(providers(&v.report.failures()), ["doi"]);

    let settled = engine(vec![
        Arc::new(quiet("openalex").down()),
        Arc::new(registry()),
    ]);
    let v = settled.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::NotFound, "{}", v.reason_text);
    assert_eq!(v.reason, Reason::IdMissing);
}

/// A work without an abstract because a source is down isn't one nobody
/// has an abstract for (#337).
#[tokio::test(start_paused = true)]
async fn an_abstract_a_failed_source_may_have_is_told_from_none() {
    let lacks = deep_learning();
    for down in [true, false] {
        let mut europepmc = Scripted::new("europepmc").with(vec![deep_learning()]);
        europepmc.down = down;
        let openalex = Arc::new(Scripted::new("openalex").with(vec![lacks.clone()]));
        let engine = engine(vec![openalex, Arc::new(europepmc)]);
        let failed: &[&str] = if down { &["europepmc"] } else { &[] };

        let mut work = lacks.clone();
        work.source = aspero_core::ProviderId::from_static("openalex");
        let report = engine.abstracts(&[&work]).await;
        assert_eq!(report.found, [None]);
        assert_eq!(providers(&report.errors[0]), failed);

        let mut extras = Extras::default();
        extras.abstracts = true;
        let report = engine
            .lookup_inputs(&["10.1038/nature14539".into()], extras)
            .await;
        let InputLookup::Looked(looked) = &report.items[0] else {
            panic!("{report:?}");
        };
        assert_eq!(looked.abstract_text, Some(None));
        assert_eq!(providers(&looked.result.errors), failed);
    }
}
