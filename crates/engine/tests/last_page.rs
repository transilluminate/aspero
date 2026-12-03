//! `verify` of a citation whose first page is the work's and whose last
//! page isn't: verified as before, its page check `Partial`.

mod common;

use std::sync::Arc;

use aspero_core::{Agreement, Claim, SourceRecord};
use aspero_engine::Verdict;
use common::*;

fn deep_learning() -> SourceRecord {
    let mut r = work(
        "crossref",
        &["10.1038/nature14539"],
        "Deep learning",
        &["Yann LeCun", "Yoshua Bengio", "Geoffrey Hinton"],
        2015,
    );
    r.work.container_title = Some("Nature".into());
    r.work.volume = Some("521".into());
    r.work.page = Some("436-444".into());
    r
}

#[tokio::test]
async fn another_last_page_is_reported_not_held_against_it() {
    let verify = |pages: &'static str| async move {
        let crossref = Arc::new(
            Scripted::new("crossref")
                .matcher(vec![deep_learning()])
                .with(vec![deep_learning()]),
        );
        let claim = Claim::from_text(format!(
            "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521(7553):{pages}."
        ));
        engine(vec![crossref]).verify(&claim, 5).await
    };
    let (right, ends_elsewhere) = (verify("436-44").await, verify("436-50").await);
    for v in [&right, &ends_elsewhere] {
        assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    }
    let check =
        |v: &aspero_engine::Verification| v.report.candidates[v.best_match.unwrap()].assessment;
    assert_eq!(check(&right).page.agreement, Agreement::Match);
    assert_eq!(check(&ends_elsewhere).page.agreement, Agreement::Partial);
    assert_eq!(check(&right).confidence, check(&ends_elsewhere).confidence);
    assert_eq!(right.reason_text, ends_elsewhere.reason_text);
    assert_eq!(right.reason, ends_elsewhere.reason);
}
