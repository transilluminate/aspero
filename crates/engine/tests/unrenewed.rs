//! Asked past the cache (`CallOptions::fresh`), a source that fails while
//! its old answer stands in is named among the failures: what it says now
//! is unknown. The verdict is as the old answer has it.

mod common;

use std::sync::Arc;

use aspero_core::{Claim, FieldSet, ResiliencePolicy, WorkId};
use aspero_engine::{CallOptions, Engine, EngineError, SqliteCache, Verdict, Verification};
use common::*;
use futures::StreamExt;

fn over(cache: &Arc<SqliteCache>, providers: [Scripted; 2]) -> Engine {
    let [first, second] = providers.map(Arc::new);
    Engine::builder()
        .provider(first, ResiliencePolicy::default(), 0)
        .provider(second, ResiliencePolicy::default(), 1)
        .cache(cache.clone())
        .build()
}

/// OpenAlex, and Crossref, which reports notices.
fn sources() -> [Scripted; 2] {
    let openalex = Scripted::new("openalex")
        .keyword()
        .with(vec![deep_learning()]);
    let mut crossref = Scripted::new("crossref")
        .matcher(vec![deep_learning()])
        .with(vec![deep_learning()]);
    crossref.caps.notices = true;
    [openalex, crossref]
}

fn failed(errors: &[EngineError]) -> Vec<String> {
    let mut names: Vec<String> = errors
        .iter()
        .map(|e| match e {
            EngineError::Provider { provider, .. } => provider.to_string(),
            other => panic!("{other}"),
        })
        .collect();
    names.sort();
    names
}

fn by_doi() -> Claim {
    Claim::from_text("LeCun Y, Bengio Y, Hinton G. Deep learning. 2015. doi:10.1038/nature14539")
}

async fn fresh(engine: &Engine, claim: &Claim) -> Verification {
    let engine = engine.with_options(CallOptions::fresh());
    engine.verify(claim, 5).await
}

#[tokio::test(start_paused = true)]
async fn with_no_source_answering_a_check_says_so() {
    let cache = Arc::new(SqliteCache::open_in_memory().unwrap());
    let claim = by_doi();
    let v = over(&cache, sources()).verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert_eq!(failed(&v.report.failures()), [""; 0]);

    let down = over(&cache, sources().map(Scripted::all_down));
    let v = fresh(&down, &claim).await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert_eq!(failed(&v.report.failures()), ["crossref", "openalex"]);
    assert!(
        v.report.errors.is_empty(),
        "not weighed: {:?}",
        v.report.errors
    );

    // Where the old answer is what was asked for, nothing failed.
    let offline = down.with_options(CallOptions::offline());
    let v = offline.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert_eq!(failed(&v.report.failures()), [""; 0]);
}

/// OpenAlex answers anew, Crossref doesn't: the work is found, its notices
/// are old ones.
#[tokio::test(start_paused = true)]
async fn old_notices_beside_a_new_record_are_said() {
    let cache = Arc::new(SqliteCache::open_in_memory().unwrap());
    let claims = [by_doi()];
    let up = over(&cache, sources());
    let mut first = up.verify_batch(&claims, 5);
    while first.next().await.is_some() {}
    first.late_notices().await;

    let [openalex, crossref] = sources();
    let half = over(&cache, [openalex, crossref.all_down()]);
    let engine = half.with_options(CallOptions::fresh());
    let mut batch = engine.verify_batch(&claims, 5);
    let (_, v) = batch.next().await.unwrap();
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert!(batch.next().await.is_none());
    let late = batch.late_notices().await;
    assert_eq!(failed(&late[0].errors), ["crossref"]);
}

/// A search served from the cache is named too, and doesn't turn a work
/// not found into one that couldn't be checked.
#[tokio::test(start_paused = true)]
async fn an_old_search_is_said_and_not_weighed() {
    let cache = Arc::new(SqliteCache::open_in_memory().unwrap());
    let claim = Claim::from_text("Smith J. A paper that was never written. 2019.");
    let [openalex, _] = sources();
    let nothing = || Scripted::new("crossref").matcher(Vec::new());
    let v = over(&cache, [openalex, nothing()]).verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::NotFound, "{}", v.reason_text);

    let [openalex, _] = sources();
    let down = over(&cache, [openalex.all_down(), nothing().all_down()]);
    let v = fresh(&down, &claim).await;
    assert_eq!(v.verdict, Verdict::NotFound, "{}", v.reason_text);
    assert_eq!(failed(&v.report.failures()), ["crossref", "openalex"]);
}

#[tokio::test(start_paused = true)]
async fn a_lookup_names_the_source_whose_old_record_it_gives() {
    let cache = Arc::new(SqliteCache::open_in_memory().unwrap());
    let ids: [WorkId; 1] = ["10.1038/nature14539".parse().unwrap()];
    over(&cache, sources())
        .lookup(&ids, FieldSet::DEFAULT)
        .await;
    let down = over(&cache, sources().map(Scripted::all_down));
    let report = down
        .with_options(CallOptions::fresh())
        .lookup(&ids, FieldSet::DEFAULT)
        .await;
    assert!(report.results[0].record.is_some());
    assert_eq!(failed(&report.results[0].errors), ["openalex"]);
}
