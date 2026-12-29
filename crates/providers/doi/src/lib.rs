//! doi.org content-negotiation provider.
//!
//! Asks the DOI system itself for CSL-JSON (`Accept:
//! application/vnd.citationstyles.csl+json`); doi.org redirects to the DOI's
//! registration agency — Crossref, DataCite, mEDRA, JaLC, … — which answers.
//! So it covers every registered DOI, not just one agency's, and its 404 is
//! the authoritative "this DOI does not exist".
//!
//! One DOI per request (no batching), so it sits after the batch-capable
//! providers as a fallback. Observed 2026-11-10: Crossref-registered DOIs
//! answer with Crossref's own type names and a 10 req/s limit header;
//! DataCite's answers (e.g. arXiv) carry abstracts.

use std::sync::Arc;
use std::time::Duration;

use aspero_core::csl::CslItem;
use aspero_core::http::{path_segment, status_error};
use aspero_core::{
    Capabilities, Doi, Error, Field, FieldSet, HttpClient, HttpRequest, HttpResponse, IdKind,
    Lookup, ProviderId, Raw, ResiliencePolicy, Response, Result, SourceRecord, WorkId,
};
use async_trait::async_trait;

pub const ID: ProviderId = ProviderId::from_static("doi");

pub const DEFAULT_BASE_URL: &str = "https://doi.org";

const CSL_JSON: &str = "application/vnd.citationstyles.csl+json";

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct DoiConfig {
    pub base_url: String,
}

impl Default for DoiConfig {
    fn default() -> Self {
        DoiConfig {
            base_url: DEFAULT_BASE_URL.to_owned(),
        }
    }
}

pub struct DoiOrg {
    config: DoiConfig,
    http: Arc<dyn HttpClient>,
    capabilities: Capabilities,
}

impl DoiOrg {
    pub fn new(config: DoiConfig, http: Arc<dyn HttpClient>) -> Self {
        let mut capabilities = Capabilities::default();
        capabilities.lookup_kinds = vec![IdKind::Doi, IdKind::Arxiv];
        capabilities.max_batch = 1;
        capabilities.registers_dois = true;
        // Every registered DOI resolves here, whatever its agency, and
        // every arXiv paper has one.
        capabilities.final_misses = vec![IdKind::Doi, IdKind::Arxiv];
        // Records say nothing about free copies.
        capabilities.fields = FieldSet::ALL.difference(FieldSet::of(&[Field::OpenAccess]));
        DoiOrg {
            config,
            http,
            capabilities,
        }
    }

    /// Agencies advertise about 10 req/s; stay well under.
    pub fn default_policy() -> ResiliencePolicy {
        let mut policy = ResiliencePolicy::default();
        policy.min_interval = Duration::from_millis(200);
        policy
    }

    async fn fetch(&self, doi: &Doi) -> Result<Option<SourceRecord>> {
        let url = format!(
            "{}/{}",
            self.config.base_url.trim_end_matches('/'),
            path_segment(doi.as_str())
        );
        let resp = self
            .http
            .send(HttpRequest::get(url).header("accept", CSL_JSON))
            .await?;
        match check(&resp) {
            Ok(()) => {}
            // Only doi.org's own says the DOI doesn't exist: it redirects
            // those that do, to pages that may be gone.
            Err(Error::NotFound) if resp.redirected_to.is_none() => return Ok(None),
            Err(Error::NotFound) => {
                return Err(Error::Unsupported(
                    "this DOI, which is registered: the page it leads to has no record of it",
                ));
            }
            Err(e) => return Err(e),
        }
        let value: serde_json::Value = serde_json::from_slice(&resp.body).map_err(Error::decode)?;
        let item: CslItem = serde_json::from_value(value.clone()).map_err(Error::decode)?;
        let raw = Raw {
            media_type: CSL_JSON.into(),
            body: resp.text(),
        };
        Ok(Some(SourceRecord::new(
            ID,
            ids(doi, &item),
            item.to_work(),
            FieldSet::ALL,
            raw,
            resp.received_at,
        )))
    }
}

/// The record's identifiers: its DOI as served (else as asked), plus the
/// arXiv ID behind an arXiv DataCite DOI.
fn ids(asked: &Doi, item: &CslItem) -> Vec<WorkId> {
    let doi = item
        .doi
        .as_deref()
        .and_then(|d| d.parse::<Doi>().ok())
        .unwrap_or_else(|| asked.clone());
    let arxiv = doi.arxiv().map(WorkId::Arxiv);
    std::iter::once(WorkId::Doi(doi)).chain(arxiv).collect()
}

fn check(resp: &HttpResponse) -> Result<()> {
    if resp.is_success() {
        return Ok(());
    }
    Err(match resp.status {
        // The DOI exists, but its agency offers no CSL-JSON.
        406 => Error::Unsupported("CSL-JSON from this DOI's registration agency"),
        _ => status_error(resp, None),
    })
}

#[async_trait]
impl aspero_core::Provider for DoiOrg {
    fn id(&self) -> ProviderId {
        ID
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    async fn lookup(&self, ids: &[WorkId], _fields: FieldSet) -> Result<Response<Vec<Lookup>>> {
        let mut lookups = Vec::with_capacity(ids.len());
        for id in ids {
            let doi = match id {
                WorkId::Doi(doi) => doi.clone(),
                WorkId::Arxiv(arxiv) => arxiv.doi(),
                _ => return Err(Error::Unsupported("doi.org lookup of non-DOI identifiers")),
            };
            lookups.push(Lookup {
                id: id.clone(),
                record: self.fetch(&doi).await?,
            });
        }
        Ok(Response::new(lookups))
    }
}
