//! `resolve` and `verify` against scripted providers that replay the
//! situations seen live (DESIGN "Provider notes and gotchas"): lookalike
//! re-deposits, citation matchers that lack DataCite DOIs, invented and
//! misattached DOIs.

mod common;

use std::sync::Arc;

use aspero_core::{
    Agreement, Capabilities, Claim, Error, IdKind, Page, Provider, ProviderId, ResiliencePolicy,
    Response, Result, SearchMode, SearchQuery, WorkId,
};
use aspero_engine::{CitedField, Engine, Reason, Verdict, Via, WorkKind};
use async_trait::async_trait;
use common::*;
use futures::StreamExt;

#[tokio::test]
async fn a_lookalike_from_the_matcher_leads_to_the_real_paper() {
    let (engine, openalex, _) = live_like();
    let v = engine
        .verify(
            &Claim::from_text("Vaswani 2017 Attention is all you need"),
            5,
        )
        .await;

    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    let best = &v.report.candidates[v.best_match.unwrap()];
    assert!(best.ids.contains(&"arXiv:1706.03762".parse().unwrap()));
    // The title the reference cites, located via the matcher's (lookalike)
    // hit, became the OpenAlex query.
    assert_eq!(
        openalex.queries(),
        [(SearchMode::Keywords, "attention is all you need".to_owned())]
    );
    let lookalike = v
        .report
        .candidates
        .iter()
        .find(|c| c.record.work.issued.unwrap().year() == 2025)
        .unwrap();
    assert_eq!(lookalike.assessment.year.agreement, Agreement::Mismatch);
}

#[tokio::test]
async fn verify_skips_paid_searches_once_the_claimed_doi_verifies() {
    let openalex = Arc::new(
        Scripted::new("openalex")
            .keyword()
            .with(vec![deep_learning()]),
    );
    let crossref = Arc::new(
        Scripted::new("crossref")
            .matcher(vec![deep_learning()])
            .with(vec![deep_learning()]),
    );
    let engine = engine(vec![openalex.clone(), crossref]);
    let claim = Claim::from_text(
        "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521:436-444. doi:10.1038/nature14539",
    );

    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert!(openalex.queries().is_empty(), "no OpenAlex search needed");

    // resolve, by contrast, gathers everything.
    engine.resolve(&claim, 5).await;
    assert_eq!(openalex.queries().len(), 1);
}

#[tokio::test]
async fn one_matchers_exact_hit_does_not_stop_the_search_for_the_original() {
    // A journal's digest of the paper: same title and lead authors, later.
    let dated = |mut r: aspero_core::SourceRecord, month| {
        r.work.issued = aspero_core::PartialDate::new(2015, Some(month), None);
        r
    };
    let digest = dated(
        work(
            "crossref",
            &["10.9999/digest"],
            "Deep learning",
            &LECUN,
            2015,
        ),
        9,
    );
    let openalex = Arc::new(
        Scripted::new("openalex")
            .keyword()
            .with(vec![dated(deep_learning(), 5)]),
    );
    let crossref = Arc::new(Scripted::new("crossref").matcher(vec![digest]));
    let engine = engine(vec![openalex.clone(), crossref]);
    let claim = Claim::from_text("LeCun Y, Bengio Y, Hinton G. Deep learning. 2015.");

    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert_eq!(openalex.queries().len(), 1);
    let best = &v.report.candidates[v.best_match.unwrap()];
    assert!(best.ids.contains(&"10.1038/nature14539".parse().unwrap()));
}

#[tokio::test]
async fn an_invented_doi_is_a_mismatch_pointing_at_the_real_work() {
    let (engine, _, _) = live_like();
    let claim = Claim::from_text(
        "LeCun, Bengio, Hinton. Deep learning. Nature 2015. doi:10.1038/nature99999",
    );
    let crossref_matches_real = Arc::new(Scripted::new("crossref").matcher(vec![deep_learning()]));
    let engine2 = self::engine(vec![crossref_matches_real]);

    let v = engine2.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Mismatch, "{}", v.reason_text);
    assert!(
        v.reason_text.contains("does not exist"),
        "{}",
        v.reason_text
    );
    assert!(
        v.reason_text.contains("10.1038/nature14539"),
        "{}",
        v.reason_text
    );
    assert_eq!(v.reason, Reason::IdMissingElsewhere);

    // With no matching work anywhere, it's simply not found.
    let nothing =
        Claim::from_text("Smith J. A paper that was never written. 2019. doi:10.9999/nope");
    let v = engine.verify(&nothing, 5).await;
    assert_eq!(v.verdict, Verdict::NotFound, "{}", v.reason_text);
    assert_eq!(v.reason, Reason::IdMissing);
}

#[tokio::test(start_paused = true)]
async fn a_verifying_lookup_does_not_wait_for_slow_matchers() {
    let openalex = Arc::new(Scripted::new("openalex").with(vec![deep_learning()]));
    let crossref = Arc::new(
        Scripted::new("crossref")
            .matcher(vec![deep_learning()])
            .slow(std::time::Duration::from_secs(60)),
    );
    let engine = engine(vec![openalex, crossref]);
    let claim = Claim::from_text(
        "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521:436-444. doi:10.1038/nature14539",
    );

    let start = tokio::time::Instant::now();
    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert!(start.elapsed() < std::time::Duration::from_secs(60));

    // Without an identifier to settle it, the matcher is waited for.
    let start = tokio::time::Instant::now();
    let text =
        Claim::from_text("LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521:436-444.");
    engine.verify(&text, 5).await;
    assert!(start.elapsed() >= std::time::Duration::from_secs(60));
}

#[tokio::test(start_paused = true)]
async fn a_match_two_providers_agree_on_does_not_wait_for_slow_searches() {
    let minute = std::time::Duration::from_secs(60);
    let openalex = Arc::new(
        Scripted::new("openalex")
            .keyword()
            .with(vec![deep_learning(), deep_learning_for_ai()]),
    );
    let crossref = Arc::new(Scripted::new("crossref").matcher(vec![deep_learning()]));
    let europepmc = Arc::new(
        Scripted::new("europepmc")
            .keyword()
            .with(vec![deep_learning()])
            .slow(minute),
    );
    let engine = engine(vec![openalex, crossref, europepmc]);

    let start = tokio::time::Instant::now();
    let text =
        Claim::from_text("LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015;521:436-444.");
    let v = engine.verify(&text, 5).await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert!(start.elapsed() < minute);

    // A DOI naming another work is settled the same way.
    let start = tokio::time::Instant::now();
    let claim = Claim::from_text(
        "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015. doi:10.1145/3448250",
    );
    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Mismatch, "{}", v.reason_text);
    assert!(
        matches!(v.reason, Reason::IdElsewhere { .. }),
        "{:?}",
        v.reason
    );
    assert!(start.elapsed() < minute);
}

#[tokio::test]
async fn a_doi_broken_at_a_hyphen_is_tried_without_it() {
    let (engine, _, _) = live_like();
    let mut claim = Claim::from_text(
        "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015. doi:10.1038/nat-ure14539",
    );
    claim.alternatives = vec![aspero_core::Alternative::new(
        "10.1038/nat-ure14539".parse().unwrap(),
        "10.1038/nature14539".parse().unwrap(),
    )];

    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert!(
        v.reason_text.starts_with("doi:10.1038/nature14539"),
        "{}",
        v.reason_text
    );
}

#[tokio::test]
async fn an_alternative_is_ignored_when_the_printed_doi_exists() {
    let crossref = Arc::new(
        Scripted::new("crossref")
            .matcher(vec![deep_learning()])
            .with(vec![deep_learning(), deep_learning_for_ai()]),
    );
    let engine = engine(vec![crossref]);
    // The printed DOI is real (the 2021 CACM article); the alternative
    // happens to be the cited paper's, but the printed one was meant.
    let mut claim = Claim::from_text(
        "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015. doi:10.1145/3448250",
    );
    claim.alternatives = vec![aspero_core::Alternative::new(
        "10.1145/3448250".parse().unwrap(),
        "10.1038/nature14539".parse().unwrap(),
    )];

    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Mismatch, "{}", v.reason_text);
    assert!(
        matches!(v.reason, Reason::IdElsewhere { .. }),
        "{:?}",
        v.reason
    );
    assert!(
        v.reason_text.starts_with("doi:10.1145/3448250 is"),
        "{}",
        v.reason_text
    );
}

#[tokio::test]
async fn a_real_doi_attached_to_the_wrong_citation_is_a_mismatch() {
    let crossref = Arc::new(
        Scripted::new("crossref")
            .matcher(vec![deep_learning()])
            .with(vec![deep_learning(), deep_learning_for_ai()]),
    );
    let engine = engine(vec![crossref]);
    // The DOI is real but belongs to the 2021 CACM article.
    let claim = Claim::from_text(
        "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015. doi:10.1145/3448250",
    );

    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Mismatch, "{}", v.reason_text);
    assert!(
        v.reason_text.contains("Deep learning for AI"),
        "{}",
        v.reason_text
    );
    let Reason::IdElsewhere { cited } = v.reason else {
        panic!("{:?}", v.reason)
    };
    assert_eq!(
        v.report.candidates[cited].record.work.title.as_deref(),
        Some("Deep learning for AI")
    );
    let best = &v.report.candidates[v.best_match.unwrap()];
    assert_eq!(
        best.record.ids,
        ["10.1038/nature14539".parse::<WorkId>().unwrap()]
    );
}

#[tokio::test]
async fn the_right_paper_with_the_wrong_year_is_a_mismatch_not_a_miss() {
    let (engine, _, _) = live_like();
    let claim = Claim::from_text("Vaswani A, Shazeer N. Attention is all you need. NeurIPS 2019.");

    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Mismatch, "{}", v.reason_text);
    assert!(v.reason_text.contains("year (2017)"), "{}", v.reason_text);
    let year = v
        .reason
        .differs()
        .iter()
        .find(|d| d.field == CitedField::Year);
    assert_eq!(year.unwrap().actual.as_deref(), Some("2017"));
    let best = &v.report.candidates[v.best_match.unwrap()];
    assert!(best.ids.contains(&"arXiv:1706.03762".parse().unwrap()));
}

#[tokio::test]
async fn the_cited_doi_with_the_wrong_year_partly_matches() {
    let (engine, _, _) = live_like();
    let claim = Claim::from_text(
        "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2011. doi:10.1038/nature14539",
    );

    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Plausible, "{}", v.reason_text);
    let Reason::IdPartlyMatches { differs } = &v.reason else {
        panic!("{:?}", v.reason)
    };
    assert_eq!(differs.len(), 1, "{differs:?}");
    assert_eq!(differs[0].field, CitedField::Year);
    assert_eq!(differs[0].actual.as_deref(), Some("2015"));
}

#[tokio::test]
async fn identifier_only_claims_check_existence_without_searching() {
    let (engine, openalex, crossref) = live_like();
    let mut claim = Claim::default();
    claim.ids = vec!["10.1038/nature14539".parse().unwrap()];

    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert!(v.reason_text.contains("exists"));
    assert_eq!(v.reason, Reason::IdExists);
    assert!(openalex.queries().is_empty() && crossref.queries().is_empty());
}

#[tokio::test]
async fn a_sciencedirect_page_verifies_as_its_doi() {
    const DOI: &str = "10.1016/j.solcom.2026.100158";
    const TITLE: &str = "Feasibility of combined solar cookers and dryers";
    let by_doi = |source| work(source, &[DOI, "W4400000000"], TITLE, &["Abebe"], 2026);
    let openalex = Arc::new(
        Scripted::new("openalex")
            .keyword()
            .with(vec![by_doi("openalex")]),
    );
    let mut crossref = Scripted::new("crossref").with(vec![work(
        "crossref",
        &[DOI, "pii:S2772940026000032"],
        TITLE,
        &["Abebe"],
        2026,
    )]);
    crossref.caps.lookup_kinds.push(IdKind::Pii);
    let engine = engine(vec![openalex.clone(), Arc::new(crossref)]);
    let url = "https://www.sciencedirect.com/science/article/pii/S2772940026000032";

    // Pasted alone: an existence check, ending at the DOI's record.
    let v = engine.verify(&Claim::from_input(url), 5).await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert_eq!(v.reason, Reason::IdExists);
    let best = &v.report.candidates[v.best_match.unwrap()];
    assert_eq!(best.record.source.as_str(), "openalex");
    assert!(best.ids.contains(&DOI.parse().unwrap()));
    assert!(best.ids.contains(&"pii:S2772940026000032".parse().unwrap()));

    // In a reference, the claimed PII is the work's.
    let v = engine
        .verify(&Claim::from_text(format!("Abebe. {TITLE}. 2026. {url}")), 5)
        .await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    let best = &v.report.candidates[v.best_match.unwrap()];
    assert_eq!(best.assessment.ids, Agreement::Match);

    let lookup = engine
        .lookup(&[url.parse().unwrap()], aspero_core::FieldSet::DEFAULT)
        .await;
    assert_eq!(
        lookup.results[0].record.as_ref().unwrap().source.as_str(),
        "openalex"
    );
}

#[tokio::test]
async fn an_identifier_with_a_wrong_year_is_plausible() {
    let (engine, _, _) = live_like();
    let mut claim = Claim::default();
    claim.ids = vec!["10.1038/nature14539".parse().unwrap()];
    claim.year = Some(1999);

    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Plausible, "{}", v.reason_text);
    let Reason::IdPartlyMatches { differs } = &v.reason else {
        panic!("{:?}", v.reason);
    };
    assert_eq!(differs.len(), 1);
    assert_eq!(differs[0].field, CitedField::Year);
    assert_eq!(differs[0].cited.as_deref(), Some("1999"));

    claim.year = Some(2015);
    let v = engine.verify(&claim, 5).await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    assert_eq!(v.reason, Reason::IdExists);
}

#[tokio::test]
async fn records_sharing_an_identifier_merge_into_one_candidate() {
    let openalex = Arc::new(
        Scripted::new("openalex")
            .keyword()
            .with(vec![deep_learning()]),
    );
    let crossref = Arc::new(Scripted::new("crossref").matcher(vec![deep_learning()]));
    let engine = engine(vec![openalex, crossref]);

    let report = engine
        .resolve(&Claim::from_text("Deep learning, LeCun 2015"), 5)
        .await;

    assert_eq!(report.candidates.len(), 1);
    let vias: Vec<Via> = report.candidates[0]
        .sightings
        .iter()
        .map(|s| s.via)
        .collect();
    assert_eq!(vias, [Via::CitationMatch, Via::TitleSearch]);
}

#[tokio::test]
async fn a_record_linking_two_candidates_merges_them() {
    // The citation match finds the DOI's record, then a search the
    // PMID's, then one with both.
    let doi = work(
        "crossref",
        &["10.1038/nature14539"],
        "Deep learning",
        &["LeCun"],
        2015,
    );
    let pmid = work(
        "openalex",
        &["pmid:26017442"],
        "Deep learning",
        &["LeCun"],
        2015,
    );
    let both = work(
        "openalex",
        &["10.1038/nature14539", "pmid:26017442"],
        "Deep learning",
        &["LeCun"],
        2015,
    );
    let openalex = Arc::new(Scripted::new("openalex").keyword().with(vec![pmid, both]));
    let crossref = Arc::new(Scripted::new("crossref").matcher(vec![doi]));
    let engine = engine(vec![openalex, crossref]);

    let report = engine
        .resolve(&Claim::from_text("Deep learning, LeCun 2015"), 5)
        .await;

    assert_eq!(report.candidates.len(), 1, "{:#?}", report.candidates);
    let c = &report.candidates[0];
    assert_eq!(c.ids.len(), 2);
    assert_eq!(c.sightings.len(), 3);
}

#[tokio::test]
async fn a_panic_on_one_claim_leaves_the_rest_of_the_batch() {
    struct Buggy(Capabilities);
    #[async_trait]
    impl Provider for Buggy {
        fn id(&self) -> ProviderId {
            ProviderId::from_static("buggy")
        }
        fn capabilities(&self) -> &Capabilities {
            &self.0
        }
        async fn search(&self, q: &SearchQuery) -> Result<Response<Page>> {
            assert!(!format!("{q:?}").contains("Boom"), "a bug, on {q:?}");
            Err(Error::AuthRejected { message: None })
        }
    }
    let mut caps = Capabilities::default();
    caps.search = true;
    caps.citation_search = true;
    let engine = Engine::builder()
        .provider(Arc::new(Buggy(caps)), ResiliencePolicy::default(), 0)
        .build();

    let claims = [
        Claim::from_text("Boom goes the matcher, 2020"),
        Claim::from_text("Anything at all, 2020"),
    ];
    let mut got: Vec<_> = engine.verify_batch(&claims, 5).collect().await;
    got.sort_by_key(|(i, _)| *i);
    assert_eq!(got.len(), 2);
    let (crashed, fine) = (&got[0].1, &got[1].1);
    assert_eq!(crashed.verdict, Verdict::Unverifiable);
    assert_eq!(crashed.reason, Reason::InternalError);
    assert!(
        crashed.reason_text.contains("a bug"),
        "{}",
        crashed.reason_text
    );
    assert_eq!(fine.reason, Reason::ProvidersFailed, "{}", fine.reason_text);
}

#[tokio::test]
async fn provider_failures_make_an_empty_result_unverifiable() {
    struct Down(Capabilities);
    #[async_trait]
    impl Provider for Down {
        fn id(&self) -> ProviderId {
            ProviderId::from_static("down")
        }
        fn capabilities(&self) -> &Capabilities {
            &self.0
        }
        async fn search(&self, _: &SearchQuery) -> Result<Response<Page>> {
            Err(Error::AuthRejected { message: None })
        }
    }
    let mut caps = Capabilities::default();
    caps.search = true;
    caps.citation_search = true;
    let engine = Engine::builder()
        .provider(Arc::new(Down(caps)), ResiliencePolicy::default(), 0)
        .build();

    let v = engine
        .verify(&Claim::from_text("Anything at all, 2020"), 5)
        .await;
    assert_eq!(v.verdict, Verdict::Unverifiable, "{}", v.reason_text);
    assert_eq!(v.reason, Reason::ProvidersFailed);
    assert_eq!(v.report.errors.len(), 1);
    assert_eq!(
        v.report.errors[0].kind(),
        aspero_core::ErrorKind::KeyRejected
    );
}

#[tokio::test]
async fn abstracts_are_filled_from_other_providers_with_provenance() {
    // OpenAlex (first) knows the work without an abstract; Crossref has one.
    let openalex =
        Arc::new(Scripted::new("openalex").with(vec![deep_learning(), attention_real()]));
    let crossref = Arc::new(Scripted::new("crossref").with(vec![
        with_abstract(
            deep_learning(),
            "Deep learning allows computational models…",
        ),
        with_abstract(attention_lookalike(), "unrelated"),
    ]));
    let engine = engine(vec![openalex, crossref]);

    let has_own = with_abstract(
        attention_real(),
        "The dominant sequence transduction models…",
    );
    let mut lacks = deep_learning();
    lacks.source = ProviderId::from_static("openalex");
    let nowhere = work("openalex", &["10.1000/no-abstract"], "Obscure", &[], 1999);

    let report = engine.abstracts(&[&lacks, &has_own, &nowhere]).await;
    let found: Vec<Option<(String, String)>> = report
        .found
        .iter()
        .map(|a| {
            a.as_ref()
                .map(|a| (a.source.to_string(), a.text.chars().take(13).collect()))
        })
        .collect();
    assert_eq!(
        found,
        [
            Some(("crossref".into(), "Deep learning".into())),
            Some(("openalex".into(), "The dominant ".into())),
            None,
        ]
    );
}

#[tokio::test]
async fn a_reference_without_a_title_is_found_by_where_it_appeared() {
    // #23: a running header, nothing but journal, volume, year and pages.
    let mut laan = work(
        "openalex",
        &["doi:10.1016/j.injury.2015.11.045"],
        "Chest wall thickness and decompression failure",
        &["Laan"],
        2016,
    );
    laan.work.container_title = Some("Injury".into());
    laan.work.volume = Some("47".into());
    laan.work.page = Some("797-804".into());
    let openalex = Arc::new(Scripted::new("openalex").placer().with(vec![laan]));
    let engine = engine(vec![openalex.clone()]);
    let v = engine
        .verify(
            &Claim::from_text("Injury, Int. J. Care Injured 47 (2016) 797\u{2013}804"),
            5,
        )
        .await;
    assert_eq!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    let found = &v.report.candidates[v.best_match.unwrap()];
    assert!(found.sightings.iter().any(|s| s.via == Via::PlaceSearch));
    let placed: Vec<_> = openalex
        .sent()
        .into_iter()
        .filter(|q| q.place.is_some())
        .collect();
    let [q] = &placed[..] else {
        panic!("{placed:?}")
    };
    let place = q.place.as_ref().unwrap();
    assert_eq!(
        (place.volume.as_str(), place.first_page.as_str()),
        ("47", "797")
    );
    let years = q.years.unwrap();
    assert_eq!((years.from, years.to), (Some(2015), Some(2017)));
}

#[tokio::test]
async fn extreme_years_do_not_overflow() {
    let mut ancient = work("openalex", &["doi:10.1234/old"], "Old", &["Laan"], -1);
    ancient.work.container_title = Some("Injury".into());
    ancient.work.volume = Some("47".into());
    ancient.work.page = Some("797-804".into());
    let openalex = Arc::new(Scripted::new("openalex").placer().with(vec![ancient]));
    let engine = engine(vec![openalex.clone()]);
    let mut claim = Claim::from_text("Injury, Int. J. Care Injured 47 (2016) 797\u{2013}804");
    claim.year = Some(i16::MAX);
    let v = engine.verify(&claim, 5).await;
    assert_ne!(v.verdict, Verdict::Verified, "{}", v.reason_text);
    let years = openalex.sent().iter().find_map(|q| q.years).unwrap();
    assert_eq!((years.from, years.to), (Some(i16::MAX - 1), Some(i16::MAX)));
}

#[tokio::test]
async fn agreeing_without_corroboration_is_unconfirmed() {
    // A title and year that agree, with nothing to corroborate them.
    let paper = work(
        "crossref",
        &["10.1234/x"],
        "Fibrinolysis for patients with intermediate-risk pulmonary embolism",
        &[],
        2014,
    );
    let crossref = Arc::new(Scripted::new("crossref").matcher(vec![paper]));
    let v = engine(vec![crossref])
        .verify(
            &Claim::from_text(
                "Fibrinolysis for patients with intermediate-risk pulmonary embolism. 2014",
            ),
            5,
        )
        .await;
    assert_eq!(v.verdict, Verdict::Plausible, "{}", v.reason_text);
    assert_eq!(v.reason, Reason::Unconfirmed);
    assert_eq!(v.reason.as_str(), "unconfirmed");
}

#[tokio::test]
async fn a_reply_with_the_cited_title_is_named_as_one() {
    let reply = work(
        "crossref",
        &["10.1038/nature14539-reply"],
        "Deep learning\u{2014}Reply",
        &LECUN,
        2015,
    );
    let crossref = Arc::new(Scripted::new("crossref").matcher(vec![reply]));
    let v = engine(vec![crossref])
        .verify(
            &Claim::from_text("LeCun Y, Bengio Y, Hinton G. Deep learning. 2015"),
            5,
        )
        .await;
    let kind = v
        .reason
        .differs()
        .iter()
        .find(|d| d.field == CitedField::Kind);
    assert_eq!(
        kind.and_then(|d| d.actual.as_deref()),
        Some("reply"),
        "{:?}: {}",
        v.reason,
        v.reason_text
    );
    assert_eq!(kind.and_then(|d| d.kind), Some(WorkKind::Reply));
}

#[tokio::test]
async fn reasons_that_list_differences_always_list_one() {
    // Every pairing of a claim shape with a candidate: whatever the verdict,
    // a reason with differences names at least one.
    let candidates = [
        deep_learning(),
        work(
            "crossref",
            &["10.1234/c"],
            "Correction: Deep learning",
            &LECUN,
            2015,
        ),
        work(
            "crossref",
            &["10.1234/r"],
            "Deep learning—Reply",
            &LECUN,
            2016,
        ),
        work("crossref", &["10.1234/n"], "Deep learning", &[], 2015),
        work("crossref", &["10.1234/s"], "Aspero", &[], 2012),
    ];
    let claims = [
        "Deep learning",
        "Deep learning. 2015",
        "Deep learning. 2016",
        "Deep learning. 2019",
        "LeCun Y. Deep learning. 2015",
        "LeCun Y. Deep learning. 2017",
        "Smith J. Deep learning. 2015",
        "Smith J. Deep learning. Nature 2015;521:436",
        "LeCun Y. Nature 2015;521:436",
        "Deep learning. doi:10.1038/nature14539",
        "Deep learning. 2019. doi:10.1038/nature14539",
        "Smith J. Shallow thoughts. 2015. doi:10.1038/nature14539",
        "aspero 2012",
    ];
    for candidate in &candidates {
        for text in claims {
            let crossref = Arc::new(
                Scripted::new("crossref")
                    .matcher(vec![candidate.clone()])
                    .with(vec![deep_learning(), candidate.clone()]),
            );
            let v = engine(vec![crossref])
                .verify(&Claim::from_text(text), 5)
                .await;
            let listing = matches!(
                v.reason,
                Reason::PartlyMatches { .. }
                    | Reason::Closest { .. }
                    | Reason::IdPartlyMatches { .. }
            );
            assert!(
                !listing || !v.reason.differs().is_empty(),
                "{text:?} against {:?}: {:?}",
                candidate.work.title,
                v.reason
            );
        }
    }
}

#[tokio::test]
async fn a_doi_cut_short_at_a_line_break_is_the_work_whose_doi_it_starts() {
    // #39: the cited DOI stops where the PDF wrapped it; the work found by
    // the citation's text has it in full.
    let full = work(
        "crossref",
        &["10.1097/hjh.0b013e3282f35c67"],
        "Reduced incidence of new-onset atrial fibrillation with angiotensin II receptor blockade",
        &["Schmieder"],
        2008,
    );
    let crossref = Arc::new(
        Scripted::new("crossref")
            .matcher(vec![full.clone()])
            .with(vec![full]),
    );
    let v = engine(vec![crossref])
        .verify(
            &Claim::from_text(
                "Schmieder RE, et al. Reduced incidence of new-onset atrial fibrillation with \
                 angiotensin II receptor blockade. J Hypertens 2008. https://doi.org/10.1097/HJH.0b013e",
            ),
            5,
        )
        .await;
    assert_eq!(
        v.verdict,
        Verdict::Verified,
        "{:?}: {}",
        v.reason,
        v.reason_text
    );
    let best = &v.report.candidates[v.best_match.unwrap()];
    assert!(
        best.ids
            .contains(&"doi:10.1097/hjh.0b013e3282f35c67".parse().unwrap())
    );
}

#[tokio::test]
async fn the_claim_as_read_and_cited_values_come_back() {
    // #46: a cited-vs-found table needs what was read from free text.
    let crossref = Arc::new(Scripted::new("crossref").matcher(vec![deep_learning()]));
    let v = engine(vec![crossref])
        .verify(
            &Claim::from_text(
                "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature 2019;521:436-44.",
            ),
            5,
        )
        .await;
    assert_eq!(v.read.year, Some(2019));
    assert_eq!(
        (v.read.volume.as_deref(), v.read.page.as_deref()),
        (Some("521"), Some("436"))
    );
    // #169: the title and authors as written, where the work's title is.
    assert_eq!(v.read.title.as_deref(), Some("Deep learning"));
    assert_eq!(v.read.authors, ["LeCun Y", "Bengio Y", "Hinton G"]);
    // The pages as written beside the first page (0.38).
    assert_eq!(v.read.pages.as_deref(), Some("436-44"));
    let year = v
        .reason
        .differs()
        .iter()
        .find(|d| d.field == CitedField::Year);
    assert_eq!(
        year.map(|d| (d.cited.as_deref(), d.actual.as_deref())),
        Some((Some("2019"), Some("2015"))),
        "{:?}",
        v.reason
    );
}

#[tokio::test]
async fn a_reference_naming_another_journal_is_plausible_and_says_which() {
    // #80: Plasticenta is in Environment International, not ES&T.
    let mut found = work(
        "crossref",
        &["10.1016/j.envint.2020.106274"],
        "Plasticenta: First evidence of microplastics in human placenta",
        &[
            "Antonio Ragusa",
            "Alessandro Svelato",
            "Criselda Santacroce",
        ],
        2021,
    );
    found.work.work_type = Some(aspero_core::WorkType::JournalArticle);
    found.work.container_title = Some("Environment International".into());
    found.work.volume = Some("146".into());
    found.work.page = Some("106274".into());
    let crossref = Arc::new(Scripted::new("crossref").matcher(vec![found]));
    let engine = engine(vec![crossref]);
    let cite = |journal: &str| {
        Claim::from_text(format!(
            "Ragusa A, Svelato A, Santacroce C, et al. Plasticenta: first evidence of \
             microplastics in human placenta. {journal}. 2021;146:106274."
        ))
    };

    let v = engine.verify(&cite("Environ Int"), 5).await;
    assert_eq!(
        v.verdict,
        Verdict::Verified,
        "{:?}: {}",
        v.reason,
        v.reason_text
    );
    assert_eq!(v.read.container.as_deref(), Some("Environ Int"));

    let v = engine.verify(&cite("Environ Sci Technol"), 5).await;
    assert_eq!(
        v.verdict,
        Verdict::Plausible,
        "{:?}: {}",
        v.reason,
        v.reason_text
    );
    assert_eq!(v.read.container.as_deref(), Some("Environ Sci Technol"));
    let journal = v
        .reason
        .differs()
        .iter()
        .find(|d| d.field == CitedField::Journal);
    assert_eq!(
        journal.map(|d| (d.cited.as_deref(), d.actual.as_deref())),
        Some((
            Some("Environ Sci Technol"),
            Some("Environment International")
        )),
        "{:?}",
        v.reason
    );
}

#[tokio::test]
async fn a_doi_cut_short_reads_as_written() {
    let full = work(
        "crossref",
        &["10.1097/hjh.0b013e3282f35c67"],
        "Reduced incidence of new-onset atrial fibrillation with angiotensin II receptor blockade",
        &["Schmieder"],
        2008,
    );
    let crossref = Arc::new(
        Scripted::new("crossref")
            .matcher(vec![full.clone()])
            .with(vec![full]),
    );
    let v = engine(vec![crossref])
        .verify(
            &Claim::from_text(
                "Schmieder RE, et al. Reduced incidence of new-onset atrial fibrillation with \
                 angiotensin II receptor blockade. J Hypertens 2008. https://doi.org/10.1097/HJH.0b013e",
            ),
            5,
        )
        .await;
    // Found under the whole DOI, read as written.
    assert_eq!(v.verdict, Verdict::Verified);
    assert_eq!(v.read.ids[0].to_string(), "doi:10.1097/hjh.0b013e");
}

/// #98: a JAMA review shared from the browser, its title alone, and an
/// article of the same title in another journal, published earlier.
const STROKE: &str = "Treatment of Acute Ischemic Stroke: A Review";
const JAMA_DOI: &str = "10.1001/jama.2026.19482";
const OTHER_DOI: &str = "10.7897/2230-8407.08567";

fn stroke(source: &'static str, doi: &str, year: i16) -> aspero_core::SourceRecord {
    work(source, &[doi], STROKE, &[], year)
}

fn stroke_page(site: Option<&str>) -> Claim {
    let mut claim = Claim::default();
    claim.title = Some(STROKE.into());
    claim.site = site.map(str::to_owned);
    claim
}

/// The prefix-filtered searches Crossref was sent: (title, filter).
fn prefix_searches(crossref: &Scripted) -> Vec<(String, String)> {
    crossref
        .sent()
        .iter()
        .filter_map(|q| Some((q.title.clone()?, q.extra.get("filter")?.clone())))
        .collect()
}

fn best_ids(v: &aspero_engine::Verification) -> &[WorkId] {
    &v.report.candidates[v.best_match.unwrap()].ids
}

#[tokio::test]
async fn a_pages_site_picks_its_publishers_work_among_same_titled_ones() {
    let openalex = Arc::new(Scripted::new("openalex").keyword().with(vec![
        stroke("openalex", OTHER_DOI, 2017),
        stroke("openalex", JAMA_DOI, 2026),
    ]));
    let crossref = Arc::new(
        Scripted::new("crossref")
            .matcher(Vec::new())
            .titles()
            .with(vec![stroke("crossref", JAMA_DOI, 2026)]),
    );
    let engine = engine(vec![openalex, crossref.clone()]);

    // Without the site, the earlier of the two ties: the wrong one.
    let v = engine.verify(&stroke_page(None), 5).await;
    assert_eq!(v.verdict, Verdict::Plausible, "{}", v.reason_text);
    assert!(best_ids(&v).contains(&OTHER_DOI.parse().unwrap()));
    assert!(!v.chosen_by_site);
    assert!(prefix_searches(&crossref).is_empty());

    // With it, the publisher's, at its own confidence: still plausible, a
    // title alone being too little to verify.
    let v = engine
        .verify(&stroke_page(Some("jamanetwork.com")), 5)
        .await;
    assert_eq!(v.verdict, Verdict::Plausible, "{}", v.reason_text);
    assert!(best_ids(&v).contains(&JAMA_DOI.parse().unwrap()));
    assert!(v.chosen_by_site);
    let best = &v.report.candidates[0];
    let own = aspero_core::matching::assess(&v.read, &best.record);
    assert!((best.assessment.confidence - own.confidence).abs() < f64::EPSILON);
    assert_eq!(
        prefix_searches(&crossref),
        [(STROKE.to_owned(), "prefix:10.1001".to_owned())]
    );

    // A site whose publisher has neither: as without one.
    let v = engine.verify(&stroke_page(Some("www.nature.com")), 5).await;
    assert_eq!(v.verdict, Verdict::Plausible);
    assert!(best_ids(&v).contains(&OTHER_DOI.parse().unwrap()));
    assert!(!v.chosen_by_site);
}

#[tokio::test]
async fn a_pages_publisher_is_searched_when_the_open_searches_miss_its_work() {
    let crossref = || {
        Arc::new(
            Scripted::new("crossref")
                .matcher(Vec::new())
                .titles()
                .with(vec![stroke("crossref", JAMA_DOI, 2026)]),
        )
    };
    // The open search finds only the other.
    let openalex = Arc::new(
        Scripted::new("openalex")
            .keyword()
            .with(vec![stroke("openalex", OTHER_DOI, 2017)]),
    );
    let v = engine(vec![openalex, crossref()])
        .verify(&stroke_page(Some("jamanetwork.com")), 5)
        .await;
    assert_eq!(v.verdict, Verdict::Plausible, "{}", v.reason_text);
    assert!(best_ids(&v).contains(&JAMA_DOI.parse().unwrap()));
    assert!(v.chosen_by_site);

    // It finds nothing at all: the publisher's search still runs.
    let openalex = Arc::new(Scripted::new("openalex").keyword());
    let crossref = crossref();
    let v = engine(vec![openalex, crossref.clone()])
        .verify(&stroke_page(Some("jamanetwork.com")), 5)
        .await;
    assert_eq!(v.verdict, Verdict::Plausible, "{}", v.reason_text);
    assert!(best_ids(&v).contains(&JAMA_DOI.parse().unwrap()));
    // The only candidate: first without the site too.
    assert!(!v.chosen_by_site);
    assert_eq!(prefix_searches(&crossref).len(), 1);
}

#[tokio::test]
async fn a_site_changes_nothing_beside_identifiers() {
    let openalex = Arc::new(Scripted::new("openalex").keyword().with(vec![
        stroke("openalex", OTHER_DOI, 2017),
        stroke("openalex", JAMA_DOI, 2026),
    ]));
    let crossref = Arc::new(Scripted::new("crossref").matcher(Vec::new()).titles());
    let engine = engine(vec![openalex, crossref.clone()]);
    let mut claim = stroke_page(Some("jamanetwork.com"));
    claim.ids = vec![OTHER_DOI.parse().unwrap()];
    let v = engine.verify(&claim, 5).await;
    assert!(best_ids(&v).contains(&OTHER_DOI.parse().unwrap()));
    assert!(!v.chosen_by_site);
    assert!(prefix_searches(&crossref).is_empty());
}

/// The indexes are asked at once, and only one registry for a DOI it has:
/// waiting for each in turn, `DataCite` and doi.org among them, took most of
/// a minute.
#[tokio::test(start_paused = true)]
async fn abstracts_ask_the_indexes_at_once_and_other_registries_last() {
    let wait = std::time::Duration::from_secs(5);
    let registry = |id, works| {
        let mut source = Scripted::new(id).slow_lookups(wait).with(works);
        source.caps.registers_dois = true;
        source
    };
    let dataset = || work("datacite", &["10.5281/zenodo.1"], "A dataset", &[], 2020);
    let mut crossref = registry("crossref", vec![deep_learning()]);
    crossref.caps.notices = true;
    let datacite = registry("datacite", vec![with_abstract(dataset(), "What it holds")]);
    let europepmc = Scripted::new("europepmc")
        .slow_lookups(wait)
        .with(vec![with_abstract(deep_learning(), "Deep learning allows")]);
    let engine = engine(vec![
        Arc::new(Scripted::new("openalex")),
        Arc::new(crossref),
        Arc::new(datacite),
        Arc::new(europepmc),
    ]);
    let at_openalex = |mut record: aspero_core::SourceRecord| {
        record.source = ProviderId::from_static("openalex");
        record
    };
    let (article, dataset) = (at_openalex(deep_learning()), at_openalex(dataset()));

    let source = |report: &aspero_engine::AbstractsReport, i: usize| {
        report.found[i].as_ref().map(|a| a.source.to_string())
    };
    let started = tokio::time::Instant::now();
    let report = engine.abstracts(&[&article]).await;
    assert_eq!(source(&report, 0).as_deref(), Some("europepmc"));
    assert!(started.elapsed() < wait * 2, "{:?}", started.elapsed());

    let report = engine.abstracts(&[&dataset]).await;
    assert_eq!(source(&report, 0).as_deref(), Some("datacite"));
}
