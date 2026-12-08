//! A work's free copy that a program can fetch (#204).

use std::sync::Arc;

use crate::records::{FreeCopy, Work};
use crate::{Aspero, AsperoError, CallToken, Patience};

#[uniffi::export]
impl Aspero {
    /// The free copy of `work`, for an app about to fetch it: its open
    /// access, with a PDF a program can fetch where PubMed Central's open
    /// data has one. Asks PMC's open data
    /// (`pmc-oa-opendata.s3.amazonaws.com`, sending only the PMCID: two
    /// requests, one when PMC hasn't the article) when the work has a
    /// PMCID and no fetchable PDF; nothing for other works. `lookup` never
    /// asks, even with `full`. Cached like lookups.
    #[uniffi::method(default(cancel = None))]
    pub async fn free_copy(
        &self,
        work: Work,
        patience: Patience,
        cancel: Option<Arc<CallToken>>,
    ) -> Result<FreeCopy, AsperoError> {
        let engine = self.engine(patience);
        self.run(
            async move { FreeCopy::from(&engine.free_copy(&work.to_record()).await) },
            cancel,
        )
        .await
    }
}

#[uniffi::export]
impl Aspero {
    /// [`free_copy`](Self::free_copy), but a copy other than `url`: for an
    /// app whose fetch of the work's `pdfUrl` turned out not to be the
    /// work (another work's PDF, a sign-in or challenge page, a 403).
    /// Asks PMC's open data as for a work without a fetchable PDF, even
    /// when the work's own PDF would have been answered; a work without a
    /// PMCID, or outside PMC's open-access subset, answers `.browserOnly`
    /// or `.noneKnown`, with the `attempt` when PMC was asked. Never
    /// answers `url` again. PMC's answer is cached apart from the work's
    /// other sources, so an earlier `free_copy` doesn't stand in for it.
    #[uniffi::method(default(cancel = None))]
    pub async fn free_copy_besides(
        &self,
        work: Work,
        url: String,
        patience: Patience,
        cancel: Option<Arc<CallToken>>,
    ) -> Result<FreeCopy, AsperoError> {
        let engine = self.engine(patience);
        self.run(
            async move { FreeCopy::from(&engine.free_copy_besides(&work.to_record(), &url).await) },
            cancel,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use aspero_core::testing::{ReplayClient, fixture};
    use aspero_core::{
        Capabilities, FieldSet, IdKind, Lookup, OpenAccess, Provider, ProviderId, Raw,
        ResiliencePolicy, Response, Result, SourceRecord, WorkId,
    };
    use aspero_engine::Engine;
    use aspero_pmc::{Pmc, PmcConfig};

    use super::*;
    use crate::records::{FreeCopyKind, LookupStatus};

    const FIXTURES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../providers/pmc/tests/fixtures"
    );
    const S3_PDF: &str = "https://pmc-oa-opendata.s3.amazonaws.com/PMC8114386.1/PMC8114386.1.pdf";

    /// Europe PMC as it answers for a PMC article: free, its PDF link the
    /// render endpoint that turns scripts away.
    struct EuropePmc(Capabilities);

    #[async_trait::async_trait]
    impl Provider for EuropePmc {
        fn id(&self) -> ProviderId {
            ProviderId::from_static("europepmc")
        }

        fn capabilities(&self) -> &Capabilities {
            &self.0
        }

        async fn lookup(&self, ids: &[WorkId], _: FieldSet) -> Result<Response<Vec<Lookup>>> {
            let lookups = ids
                .iter()
                .map(|id| {
                    let mut work = aspero_core::Work::default();
                    work.title = Some("Success in increasing physical activity".into());
                    let mut oa = OpenAccess::default();
                    oa.is_oa = true;
                    oa.pdf_url =
                        Some("https://europepmc.org/articles/PMC8114386?pdf=render".into());
                    oa.source = Some("europepmc".into());
                    work.open_access = Some(oa);
                    let ids = vec![id.clone(), "10.1080/21642850.2018.1462707".parse().unwrap()];
                    let raw = Raw {
                        media_type: "application/json".into(),
                        body: "{}".into(),
                    };
                    let record = SourceRecord::new(
                        self.id(),
                        ids,
                        work,
                        FieldSet::ALL,
                        raw,
                        jiff::Timestamp::UNIX_EPOCH,
                    );
                    Lookup {
                        id: id.clone(),
                        record: Some(record),
                    }
                })
                .collect();
            Ok(Response::new(lookups))
        }
    }

    fn block_on<T>(f: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(f)
    }

    #[test]
    fn full_lookups_never_ask_pmc_and_free_copy_does() {
        let mut caps = Capabilities::default();
        caps.lookup_kinds = vec![IdKind::Pmcid];
        caps.max_batch = 1;
        caps.fields = FieldSet::ALL;
        let http = Arc::new(ReplayClient::new([
            fixture(FIXTURES, "list_oa"),
            fixture(FIXTURES, "meta_oa"),
        ]));
        let engine = Engine::builder()
            .provider(Arc::new(EuropePmc(caps)), ResiliencePolicy::default(), 0)
            .free_copies(
                Arc::new(Pmc::new(PmcConfig::default(), http.clone())),
                ResiliencePolicy::default(),
            )
            .build();
        let aspero = Aspero::over(engine);

        let found = block_on(aspero.lookup(vec!["PMC8114386".into()], true, Patience::Batch, None))
            .unwrap();
        let lookup = &found.results[0];
        assert_eq!(lookup.status, LookupStatus::Found);
        let work = lookup.work.clone().unwrap();
        let oa = work.open_access.clone().unwrap();
        assert_eq!(oa.free_copy, Some(FreeCopyKind::BrowserOnly));
        assert!(
            http.requests().is_empty(),
            "a full lookup asks nothing of PMC: {:?}",
            http.requests()
        );

        let copy = block_on(aspero.free_copy(work, Patience::Batch, None)).unwrap();
        assert_eq!(copy.kind, FreeCopyKind::Pdf);
        let oa = copy.open_access.unwrap();
        assert_eq!(oa.pdf_url.as_deref(), Some(S3_PDF));
        assert_eq!(oa.free_copy, Some(FreeCopyKind::Pdf));
        assert_eq!(copy.attempt.unwrap().provider, "pmc");
        assert_eq!(http.requests().len(), 2);
    }

    #[test]
    fn a_copy_besides_the_works_own_pdf_is_asked_of_pmc() {
        let mut caps = Capabilities::default();
        caps.lookup_kinds = vec![IdKind::Pmcid];
        caps.max_batch = 1;
        caps.fields = FieldSet::ALL;
        let http = Arc::new(ReplayClient::new([
            fixture(FIXTURES, "list_oa"),
            fixture(FIXTURES, "meta_oa"),
            fixture(FIXTURES, "list_oa"),
            fixture(FIXTURES, "meta_oa"),
        ]));
        let engine = Engine::builder()
            .provider(Arc::new(EuropePmc(caps)), ResiliencePolicy::default(), 0)
            .free_copies(
                Arc::new(Pmc::new(PmcConfig::default(), http.clone())),
                ResiliencePolicy::default(),
            )
            .build();
        let aspero = Aspero::over(engine);
        let found =
            block_on(aspero.lookup(vec!["PMC8114386".into()], false, Patience::Batch, None))
                .unwrap();
        let mut work = found.results[0].work.clone().unwrap();
        let own = "https://journals.plos.org/plosmedicine/article/file?id=10.1371/x&type=printable";
        work.open_access.as_mut().unwrap().pdf_url = Some(own.into());

        let first = block_on(aspero.free_copy(work.clone(), Patience::Batch, None)).unwrap();
        assert_eq!(first.kind, FreeCopyKind::Pdf);
        assert_eq!(first.open_access.unwrap().pdf_url.as_deref(), Some(own));
        assert!(first.attempt.is_none(), "a fetchable own PDF asks nothing");

        let other =
            block_on(aspero.free_copy_besides(work.clone(), own.into(), Patience::Batch, None))
                .unwrap();
        assert_eq!(other.kind, FreeCopyKind::Pdf);
        assert_eq!(other.open_access.unwrap().pdf_url.as_deref(), Some(S3_PDF));
        assert_eq!(other.attempt.unwrap().provider, "pmc");
        assert_eq!(http.requests().len(), 2);

        // Clearing the own PDF before `free_copy` asks PMC too.
        work.open_access.as_mut().unwrap().pdf_url = None;
        let cleared = block_on(aspero.free_copy(work, Patience::Batch, None)).unwrap();
        assert_eq!(
            cleared.open_access.unwrap().pdf_url.as_deref(),
            Some(S3_PDF)
        );
        assert_eq!(http.requests().len(), 4);
    }
}
