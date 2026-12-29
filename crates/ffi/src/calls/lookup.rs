//! Looking up identifiers, and the work a document is.

use std::sync::Arc;

use aspero_engine::Extras;
use aspero_json::InputClaim;

use crate::records::{
    self, AbstractLookup, Abstracts, Failure, Identification, Identified, Lookup, Lookups,
    OpenAccessLookup, OpenAccesses, Verification, Work,
};
use crate::{Aspero, AsperoError, CallToken, Patience};

#[uniffi::export]
impl Aspero {
    /// Looks up identifiers as written (DOIs, URLs, PMIDs, arXiv IDs, …).
    /// With `full`: notices in both directions, open access, disagreements
    /// with the DOI's registry, the latest version, and the abstract from
    /// another source where the work's own has none
    /// (`Work.abstractSource` says whose).
    #[uniffi::method(default(cancel = None))]
    pub async fn lookup(
        &self,
        ids: Vec<String>,
        full: bool,
        patience: Patience,
        cancel: Option<Arc<CallToken>>,
    ) -> Result<Lookups, AsperoError> {
        let engine = self.engine(patience);
        self.run(
            async move {
                let mut extras = Extras::default();
                extras.full = full;
                extras.abstracts = full;
                let report = engine.lookup_inputs(&ids, extras).await;
                Lookups {
                    results: ids
                        .iter()
                        .zip(&report.items)
                        .map(|(input, item)| Lookup::new(input, item))
                        .collect(),
                    usage: records::usage(&report.usage),
                }
            },
            cancel,
        )
        .await
    }

    /// Abstracts for works in hand, a search's results or an app's own: a
    /// work that has one keeps it, and the others are asked about at each
    /// source that has abstracts, by any of their identifiers, until one
    /// has it. Batched and cached like lookups, so give it the whole list
    /// at once.
    #[uniffi::method(default(cancel = None))]
    pub async fn abstracts(
        &self,
        works: Vec<Work>,
        patience: Patience,
        cancel: Option<Arc<CallToken>>,
    ) -> Result<Abstracts, AsperoError> {
        let engine = self.engine(patience);
        self.run(
            async move {
                let kept: Vec<_> = works.iter().map(Work::to_record).collect();
                let report = engine.abstracts(&kept.iter().collect::<Vec<_>>()).await;
                let results = works
                    .into_iter()
                    .zip(report.found)
                    .zip(&report.errors)
                    .map(|((mut work, found), errors)| {
                        if let Some(found) = &found {
                            work.fill_abstract(found);
                        }
                        AbstractLookup {
                            work,
                            errors: errors.iter().map(Failure::from).collect(),
                        }
                    })
                    .collect();
                Abstracts {
                    results,
                    usage: records::usage(&report.usage),
                }
            },
            cancel,
        )
        .await
    }

    /// Where works in hand can be read free, a search's results or an app's
    /// own: a work with a PDF a program can fetch is given back as it is,
    /// and the others are asked about, by any of their identifiers, at
    /// every source that knows (OpenAlex and Europe PMC), at once. Each
    /// gets the best free copy, every other in `copies`, and the PMID and
    /// PMCID it lacked, so `freeCopy` can look in PMC's open data. Batched
    /// and cached like lookups, so give it the whole list at once.
    #[uniffi::method(default(cancel = None))]
    pub async fn open_access(
        &self,
        works: Vec<Work>,
        patience: Patience,
        cancel: Option<Arc<CallToken>>,
    ) -> Result<OpenAccesses, AsperoError> {
        let engine = self.engine(patience);
        self.run(
            async move {
                let kept: Vec<_> = works.iter().map(Work::to_record).collect();
                let report = engine.open_access(&kept.iter().collect::<Vec<_>>()).await;
                let results = works
                    .into_iter()
                    .zip(&report.works)
                    .map(|(mut work, found)| {
                        work.fill_open_access(found);
                        OpenAccessLookup {
                            work,
                            asked: found.asked.iter().map(ToString::to_string).collect(),
                            errors: found.errors.iter().map(Failure::from).collect(),
                        }
                    })
                    .collect();
                OpenAccesses {
                    results,
                    usage: records::usage(&report.usage),
                }
            },
            cancel,
        )
        .await
    }

    /// The work a document is, from its first page's text: not the works
    /// it cites or links to. `title_hint` is the largest type at the top of
    /// the page, `title` the file's title metadata (ignored when junk).
    /// Each identifier on the page (header and footer first, at most six)
    /// must be confirmed by the title or the page; with none, the title
    /// and top of the page are searched. `identification` is `nil` when
    /// nothing is sure enough; `errors` names every source that failed,
    /// identified or not.
    #[uniffi::method(default(title = None, title_hint = None, cancel = None))]
    pub async fn identify(
        &self,
        first_page: String,
        title: Option<String>,
        title_hint: Option<String>,
        patience: Patience,
        cancel: Option<Arc<CallToken>>,
    ) -> Result<Identified, AsperoError> {
        let engine = self.engine(patience);
        self.run(
            async move {
                let report = engine
                    .identify(&first_page, title.as_deref(), title_hint.as_deref())
                    .await;
                let identification = report.identified.as_ref().map(|found| {
                    let claim = InputClaim {
                        input: found.input(),
                        key: None,
                        claim: Ok(found.claim.clone()),
                    };
                    Identification {
                        decided_by: found.decided_by.into(),
                        verification: Verification::new(0, &claim, &found.verification, false),
                    }
                });
                Identified {
                    identification,
                    errors: report.errors.iter().map(Failure::from).collect(),
                    usage: records::usage(&report.usage),
                }
            },
            cancel,
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use aspero_core::{
        Capabilities, Error, FieldSet, IdKind, Provider, ProviderId, Raw, ResiliencePolicy,
        Response, Result, SourceRecord, WorkId,
    };
    use aspero_engine::Engine;

    use super::*;

    const TRIAL: &str = "10.5664/jcsm.11324";

    /// Knows every DOI, with `text` as its abstract, or is down.
    struct Source {
        id: &'static str,
        caps: Capabilities,
        text: Option<&'static str>,
        down: bool,
    }

    #[async_trait::async_trait]
    impl Provider for Source {
        fn id(&self) -> ProviderId {
            ProviderId::from_static(self.id)
        }

        fn capabilities(&self) -> &Capabilities {
            &self.caps
        }

        async fn lookup(
            &self,
            ids: &[WorkId],
            _: FieldSet,
        ) -> Result<Response<Vec<aspero_core::Lookup>>> {
            if self.down {
                return Err(Error::AuthRejected { message: None });
            }
            let lookups = ids.iter().map(|id| {
                let mut work = aspero_core::Work::default();
                work.title = Some("A randomised trial".into());
                work.abstract_text = self.text.map(Into::into);
                let raw = Raw {
                    media_type: "application/json".into(),
                    body: "{}".into(),
                };
                let at = jiff::Timestamp::UNIX_EPOCH;
                let mut ids = vec![id.clone()];
                if self.id == "europepmc" {
                    ids.push("PMC1234567".parse().unwrap());
                    let mut oa = aspero_core::OpenAccess::default();
                    oa.is_oa = true;
                    oa.url = Some("https://europepmc.org/articles/PMC1234567".into());
                    oa.source = Some("europepmc".into());
                    work.open_access = Some(oa);
                }
                aspero_core::Lookup {
                    id: id.clone(),
                    record: Some(SourceRecord::new(
                        self.id(),
                        ids,
                        work,
                        FieldSet::ALL,
                        raw,
                        at,
                    )),
                }
            });
            Ok(Response::new(lookups.collect()))
        }
    }

    /// OpenAlex, without the abstract, before Europe PMC as `text` and
    /// `down` say.
    fn aspero(text: Option<&'static str>, down: bool) -> Arc<Aspero> {
        let source = |id, text, down| {
            let mut caps = Capabilities::default();
            caps.lookup_kinds = vec![IdKind::Doi];
            caps.max_batch = 10;
            caps.fields = FieldSet::ALL;
            caps.corrections = id == "europepmc";
            Arc::new(Source {
                id,
                caps,
                text,
                down,
            })
        };
        let policy = ResiliencePolicy::default;
        Aspero::over(
            Engine::builder()
                .provider(source("openalex", None, false), policy(), 0)
                .provider(source("europepmc", text, down), policy(), 1)
                .build(),
        )
    }

    fn block_on<T>(f: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(f)
    }

    fn look_up(aspero: &Aspero, full: bool) -> Lookup {
        block_on(aspero.lookup(vec![TRIAL.into()], full, Patience::Batch, None))
            .unwrap()
            .results
            .remove(0)
    }

    #[test]
    fn abstracts_come_from_another_source_which_is_named() {
        let aspero = aspero(Some("Sleep improved."), false);
        let lean = look_up(&aspero, false).work.unwrap();
        assert_eq!((&lean.abstract_text, &lean.abstract_source), (&None, &None));

        let full = look_up(&aspero, true).work.unwrap();
        let mut asked = block_on(aspero.abstracts(vec![lean], Patience::Batch, None)).unwrap();
        let asked = asked.results.remove(0);
        assert!(asked.errors.is_empty());
        for work in [full, asked.work] {
            assert_eq!(work.source, "openalex");
            assert_eq!(work.abstract_text.as_deref(), Some("Sleep improved."));
            assert_eq!(work.abstract_source.as_deref(), Some("europepmc"));
            // And kept in the JSON an app stores.
            let back = records::work_from_json(work.json.clone()).unwrap();
            assert_eq!(back.abstract_text, work.abstract_text);
            assert_eq!(back.abstract_source, work.abstract_source);
            // Asked again, it's as it was.
            let again = block_on(aspero.abstracts(vec![work.clone()], Patience::Batch, None));
            let again = again.unwrap().results.remove(0).work;
            assert_eq!(format!("{again:?}"), format!("{work:?}"));
        }
    }

    /// Works in hand come back with what was found, in their JSON too, and
    /// otherwise as they were.
    #[test]
    fn open_access_is_filled_in_with_its_source() {
        let aspero = aspero(None, false);
        let mut lean = look_up(&aspero, false).work.unwrap();
        lean.title = Some("As the app has it".into());
        let asked = block_on(aspero.open_access(vec![lean.clone()], Patience::Batch, None));
        let asked = asked.unwrap().results.remove(0);
        assert!(asked.errors.is_empty());
        assert_eq!(asked.asked, ["europepmc"]);
        let work = asked.work;
        assert_eq!(work.title, lean.title);
        assert_eq!(work.source, "openalex");
        assert_eq!(work.ids, ["doi:10.5664/jcsm.11324", "pmcid:PMC1234567"]);
        let oa = work.open_access.as_ref().unwrap();
        assert!(oa.is_oa);
        assert_eq!(oa.source.as_deref(), Some("europepmc"));
        let back = records::work_from_json(work.json.clone()).unwrap();
        assert_eq!(back.ids, work.ids);
        assert_eq!(
            format!("{:?}", back.open_access),
            format!("{:?}", work.open_access)
        );
        // Asked again, it's as it was.
        let again = block_on(aspero.open_access(vec![work.clone()], Patience::Batch, None));
        let again = again.unwrap().results.remove(0).work;
        assert_eq!(format!("{again:?}"), format!("{work:?}"));
    }

    /// Keeps each result's best match, and the work its notices gave.
    #[derive(Default)]
    struct Kept(std::sync::Mutex<(Option<Work>, Option<Work>)>);

    impl crate::VerifyListener for Kept {
        fn on_result(&self, result: records::Verification) {
            self.0.lock().unwrap().0 = result.best_match.map(|c| c.work);
        }

        fn on_notices(&self, index: u32, work: Work, errors: Vec<Failure>) {
            assert_eq!((index, errors.len()), (0, 0));
            self.0.lock().unwrap().1 = Some(work);
        }
    }

    /// What's learnt with the notices comes in the whole work, its JSON
    /// too, the rest as it was (#342).
    #[test]
    fn late_notices_give_the_best_match_again_with_its_json() {
        let kept = Arc::new(Kept::default());
        let claim = records::Claim {
            text: Some(format!("A randomised trial. doi:{TRIAL}")),
            ..records::Claim::default()
        };
        let aspero = aspero(None, false);
        let verified = aspero.verify_each(
            vec![claim],
            false,
            Patience::Batch,
            kept.clone(),
            None,
            None,
        );
        block_on(verified).unwrap();
        let (was, is) = std::mem::take(&mut *kept.0.lock().unwrap());
        let (was, is) = (was.unwrap(), is.unwrap());
        assert_eq!(was.ids, ["doi:10.5664/jcsm.11324"]);
        assert_eq!(is.ids, ["doi:10.5664/jcsm.11324", "pmcid:PMC1234567"]);
        assert_eq!((&is.source, &is.title), (&was.source, &was.title));
        let back = records::work_from_json(is.json.clone()).unwrap();
        assert_eq!(format!("{back:?}"), format!("{is:?}"));
        assert!(is.open_access.unwrap().is_oa);
    }

    #[test]
    fn a_source_that_failed_is_told_from_no_abstract() {
        for down in [true, false] {
            let aspero = aspero(None, down);
            let full = look_up(&aspero, true);
            let work = full.work.unwrap();
            assert_eq!(work.abstract_text, None);
            let asked = block_on(aspero.abstracts(vec![work], Patience::Batch, None)).unwrap();
            for errors in [&full.errors, &asked.results[0].errors] {
                let failed: Vec<_> = errors
                    .iter()
                    .filter_map(|e| e.provider.as_deref())
                    .collect();
                assert_eq!(failed.contains(&"europepmc"), down, "{errors:?}");
            }
        }
    }
}
