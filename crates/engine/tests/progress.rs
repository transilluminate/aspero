//! A claim's progress while it's verified (#274): each source as it's
//! asked, held back, answered or failed, and the ranked candidates so
//! far, all before the claim's result.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use aspero_core::{
    Capabilities, Claim, Error, Page, Provider, ProviderId, ResiliencePolicy, Response, Result,
    SearchQuery,
};
use aspero_engine::{
    Candidate, Engine, Progress, SourceState, SourceStep, SqliteCache, Verification,
};
use async_trait::async_trait;
use common::*;
use futures::StreamExt;

/// Everything said, in order, one line each: `i source provider
/// lookup|search state`, `i candidates <first id> …`, and the test's own
/// `i result` lines.
#[derive(Default)]
struct Log(Mutex<Vec<String>>, Mutex<Vec<(usize, u32, String)>>);

impl Log {
    fn push(&self, line: String) {
        self.0.lock().unwrap().push(line);
    }

    fn lines(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }

    /// Claim `i`'s source steps, each with its request number: `state`
    /// alone (`asked`, `waiting`, `answered`, `failed`, `cached`).
    fn requests(&self, i: usize) -> Vec<(u32, String)> {
        let steps = self.1.lock().unwrap();
        steps
            .iter()
            .filter(|(index, _, _)| *index == i)
            .map(|(_, n, state)| (*n, state.clone()))
            .collect()
    }

    /// Checks claim `i`'s steps request by request (#277): numbered from
    /// 1 without a gap, each an `asked`, any `waiting` (or `asked` again),
    /// then `answered`
    /// or `failed` (unless still out at the result), or a cached answer
    /// alone (`cached`); returns how many.
    fn paired(&self, i: usize) -> u32 {
        let steps = self.requests(i);
        let last = steps.iter().map(|(n, _)| *n).max().unwrap_or(0);
        for n in 1..=last {
            let states: Vec<&str> = steps
                .iter()
                .filter(|(m, _)| *m == n)
                .map(|(_, s)| s.as_str())
                .collect();
            let fine = match states.as_slice() {
                ["cached"] => true,
                // Asked again after a wait on another caller's.
                ["asked", middle @ .., "answered" | "failed"] => {
                    middle.iter().all(|s| *s == "waiting" || *s == "asked")
                }
                // Still out when the claim's result came.
                ["asked", rest @ ..] => rest.iter().all(|s| *s == "waiting" || *s == "asked"),
                _ => false,
            };
            assert!(fine, "request {n}: {states:?} in {steps:?}");
        }
        last
    }

    /// The lines about claim `i`, without its index.
    fn of(&self, i: usize) -> Vec<String> {
        let prefix = format!("{i} ");
        self.lines()
            .iter()
            .filter_map(|l| l.strip_prefix(&prefix).map(str::to_owned))
            .collect()
    }
}

impl Progress for Log {
    fn source(&self, index: usize, step: &SourceStep) {
        let kind = if step.lookup { "lookup" } else { "search" };
        let state = match &step.state {
            SourceState::Asked => "asked".to_owned(),
            SourceState::Waiting { seconds } => format!("waiting {seconds:?}"),
            SourceState::Answered { works, cached } => format!("answered {works} cached={cached}"),
            SourceState::Failed(e) => format!("failed {}", e.kind().as_str()),
            _ => "?".to_owned(),
        };
        let bare = match &step.state {
            SourceState::Answered { cached: true, .. } => "cached",
            SourceState::Answered { .. } => "answered",
            SourceState::Failed(_) => "failed",
            SourceState::Waiting { .. } => "waiting",
            _ => "asked",
        };
        let numbered = (index, step.request, bare.to_owned());
        self.1.lock().unwrap().push(numbered);
        self.push(format!("{index} source {} {kind} {state}", step.provider));
    }

    fn candidates(&self, index: usize, candidates: &[Candidate]) {
        let ids: Vec<String> = candidates.iter().map(|c| c.ids[0].to_string()).collect();
        self.push(format!("{index} candidates {}", ids.join(" ")));
    }

    fn provisional(&self, index: usize, v: &Verification, waiting: &[ProviderId]) {
        let waiting: Vec<String> = waiting.iter().map(ToString::to_string).collect();
        self.push(format!(
            "{index} provisional {} waiting {}",
            v.verdict.as_str(),
            waiting.join(" ")
        ));
    }
}

/// Verifies `claims` with progress said to a new log, noting each result
/// in it as it comes.
async fn verify(engine: &Engine, claims: &[Claim]) -> Arc<Log> {
    let log = Arc::new(Log::default());
    let mut batch = engine.verify_batch_with(claims, 5, Some(log.clone()));
    while let Some((i, _)) = batch.next().await {
        log.push(format!("{i} result"));
    }
    log
}

fn nature() -> Claim {
    Claim::from_text(
        "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521:436-444. \
         doi:10.1038/nature14539",
    )
}

#[tokio::test]
async fn each_source_is_said_as_asked_and_answered_before_the_result() {
    let crossref = Arc::new(
        Scripted::new("crossref")
            .matcher(vec![deep_learning()])
            .with(vec![deep_learning()]),
    );
    let engine = engine(vec![crossref]);
    let log = verify(&engine, &[nature()]).await;

    let lines = log.of(0);
    assert_eq!(
        lines.last().map(String::as_str),
        Some("result"),
        "{lines:#?}"
    );
    let at = |line: &str| lines.iter().position(|l| l == line);
    let asked = at("source crossref lookup asked").expect("the DOI's lookup asked");
    let answered = at("source crossref lookup answered 1 cached=false").expect("and answered");
    assert!(asked < answered, "{lines:#?}");
    // Each request numbered, its steps sharing it (#277).
    // Crossref is asked twice, a lookup and a search: two numbers.
    assert!(log.paired(0) >= 2, "{:?}", log.requests(0));
    let ranked = at("candidates doi:10.1038/nature14539").expect("the candidate said");
    assert!(answered < ranked, "{lines:#?}");
    // The same list isn't said twice.
    assert_eq!(
        lines.iter().filter(|l| l.starts_with("candidates")).count(),
        1,
        "{lines:#?}"
    );
}

#[tokio::test]
async fn a_cached_answer_comes_with_no_asked() {
    let crossref = Arc::new(Scripted::new("crossref").with(vec![deep_learning()]));
    let engine = Engine::builder()
        .provider(crossref, ResiliencePolicy::default(), 0)
        .cache(Arc::new(SqliteCache::open_in_memory().unwrap()))
        .build();
    let claim = Claim::from_text("doi:10.1038/nature14539");
    verify(&engine, std::slice::from_ref(&claim)).await;

    let log = verify(&engine, &[claim]).await;
    let again = log.of(0);
    assert_eq!(
        again,
        [
            "source crossref lookup answered 1 cached=true",
            "candidates doi:10.1038/nature14539",
            "result",
        ],
        "{again:#?}"
    );
    // A number of its own (#277).
    assert_eq!(log.requests(0), [(1, "cached".to_owned())]);
}

/// A matcher that fails each search with `error`, after `ok_after`
/// failures answering with no hits.
struct Failing {
    caps: Capabilities,
    error: Error,
    failures: Mutex<u32>,
    ok_after: u32,
}

impl Failing {
    fn new(error: Error, ok_after: u32) -> Self {
        let mut caps = Capabilities::default();
        caps.search = true;
        caps.citation_search = true;
        Failing {
            caps,
            error,
            failures: Mutex::default(),
            ok_after,
        }
    }
}

#[async_trait]
impl Provider for Failing {
    fn id(&self) -> ProviderId {
        ProviderId::from_static("matcher")
    }
    fn capabilities(&self) -> &Capabilities {
        &self.caps
    }
    async fn search(&self, _: &SearchQuery) -> Result<Response<Page>> {
        let mut failures = self.failures.lock().unwrap();
        if *failures < self.ok_after {
            *failures += 1;
            return Err(self.error.clone());
        }
        Ok(Response::new(Page::new(Vec::new(), None, None)))
    }
}

#[tokio::test]
async fn a_failed_source_says_why() {
    let failing = Failing::new(Error::AuthRejected { message: None }, u32::MAX);
    let engine = Engine::builder()
        .provider(Arc::new(failing), ResiliencePolicy::default(), 0)
        .build();
    let log = verify(&engine, &[Claim::from_text("Anything at all, 2020")]).await;

    assert_eq!(
        log.of(0),
        [
            "source matcher search asked",
            "source matcher search failed key_rejected",
            "result"
        ]
    );
    assert_eq!(log.paired(0), 1);
}

#[tokio::test(start_paused = true)]
async fn a_retry_after_a_429_is_said_as_waiting() {
    let after = Duration::from_secs(7);
    let limited = Error::RateLimited {
        retry_after: Some(after),
    };
    let engine = Engine::builder()
        .provider(
            Arc::new(Failing::new(limited, 1)),
            ResiliencePolicy::default(),
            0,
        )
        .build();
    let log = verify(&engine, &[Claim::from_text("Anything at all, 2020")]).await;

    let lines = log.of(0);
    assert_eq!(lines[0], "source matcher search asked", "{lines:#?}");
    let waiting = lines[1]
        .strip_prefix("source matcher search waiting Some(")
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or_else(|| panic!("{lines:#?}"));
    assert!(waiting.parse::<f64>().unwrap() >= 7.0, "{lines:#?}");
    assert_eq!(lines[2], "source matcher search answered 0 cached=false");
    // The wait is the request's, not one of its own (#277).
    assert_eq!(log.paired(0), 1, "{:?}", log.requests(0));
}

#[tokio::test(start_paused = true)]
async fn a_lookup_another_caller_gave_up_is_asked_again_under_its_number() {
    let crossref = Arc::new(
        Scripted::new("crossref")
            .with(vec![deep_learning()])
            .slow_lookups(Duration::from_secs(1)),
    );
    let engine = engine(vec![crossref]);
    let doi: Vec<aspero_core::WorkId> = vec!["10.1038/nature14539".parse().unwrap()];
    let leader = engine.lookup(&doi, aspero_core::FieldSet::DEFAULT);
    let joiner = async {
        // Join once the leader's request is under way; it gives up first.
        tokio::time::sleep(Duration::from_millis(100)).await;
        verify(&engine, &[Claim::from_text("doi:10.1038/nature14539")]).await
    };
    let (_, log) = tokio::join!(
        tokio::time::timeout(Duration::from_millis(500), leader),
        joiner
    );

    let steps = log.requests(0);
    assert_eq!(log.paired(0), 1, "{steps:?}");
    assert_eq!(
        steps,
        [
            (1, "asked".to_owned()),
            (1, "asked".to_owned()),
            (1, "answered".to_owned())
        ]
    );
}

#[tokio::test]
async fn each_claim_says_its_own_index_and_nothing_after_its_result() {
    let (engine, _, _) = live_like();
    let claims = [
        Claim::from_text("Vaswani 2017 Attention is all you need"),
        nature(),
    ];
    let log = verify(&engine, &claims).await;

    for i in 0..claims.len() {
        let lines = log.of(i);
        assert_eq!(lines.iter().filter(|l| *l == "result").count(), 1);
        assert_eq!(
            lines.last().map(String::as_str),
            Some("result"),
            "{lines:#?}"
        );
        assert!(lines.iter().any(|l| l.starts_with("source ")), "{lines:#?}");
        assert!(
            lines.iter().any(|l| l.starts_with("candidates ")),
            "{lines:#?}"
        );
    }
}

#[tokio::test]
async fn without_progress_nothing_is_said() {
    // verify_batch is verify_batch_with no one listening: the same results.
    let (engine, _, _) = live_like();
    let claims = [nature()];
    let plain: Vec<_> = engine.verify_batch(&claims, 5).collect().await;
    let log = Arc::new(Log::default());
    let followed: Vec<_> = engine
        .verify_batch_with(&claims, 5, Some(log.clone()))
        .collect()
        .await;
    assert_eq!(plain[0].1.verdict, followed[0].1.verdict);
    assert!(!log.lines().is_empty());
}

/// "Deep learning" as Nature printed it, cited without its DOI: found only
/// by searching, verified once a second source sees it.
fn nature_by_text() -> Claim {
    Claim::from_text("LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521:436-444.")
}

/// A keyword source holding "Deep learning", its searches taking `delay`.
fn searcher(id: &'static str, delay: Duration) -> Arc<Scripted> {
    Arc::new(
        Scripted::new(id)
            .keyword()
            .slow(delay)
            .with(vec![deep_learning()]),
    )
}

#[tokio::test(start_paused = true)]
async fn with_one_source_left_the_verdict_so_far_is_said_once_before_the_result() {
    // Seen by one source until the slow one answers: what it would be
    // without that one is said while it's out (here as it ends, verified:
    // the search stops early only on a second source's sighting).
    let slow = engine(vec![
        searcher("openalex", Duration::ZERO),
        Arc::new(Scripted::new("datacite").keyword()),
        searcher("europepmc", Duration::from_secs(6)),
    ]);
    let lines = verify(&slow, &[nature_by_text()]).await.of(0);
    let provisional: Vec<&String> = lines
        .iter()
        .filter(|l| l.starts_with("provisional"))
        .collect();
    assert_eq!(
        provisional,
        ["provisional verified waiting europepmc"],
        "{lines:#?}"
    );
    let at = |p: &str| lines.iter().position(|l| l.starts_with(p)).unwrap();
    // Before the late source answers, which still counts: the result follows.
    assert!(
        at("provisional") < at("source europepmc search answered"),
        "{lines:#?}"
    );
    assert_eq!(lines.last().unwrap(), "result", "{lines:#?}");
}

#[tokio::test(start_paused = true)]
async fn nothing_provisional_once_verified_or_where_one_source_alone_is_searched() {
    // Verified by the second source to see it, the third still out.
    let quick = engine(vec![
        searcher("openalex", Duration::ZERO),
        searcher("datacite", Duration::from_millis(100)),
        searcher("europepmc", Duration::from_secs(6)),
    ]);
    let lines = verify(&quick, &[nature_by_text()]).await.of(0);
    assert!(
        !lines.iter().any(|l| l.starts_with("provisional")),
        "{lines:#?}"
    );
    let alone = engine(vec![searcher("openalex", Duration::from_secs(1))]);
    let lines = verify(&alone, &[nature_by_text()]).await.of(0);
    assert!(
        !lines.iter().any(|l| l.starts_with("provisional")),
        "{lines:#?}"
    );
}
