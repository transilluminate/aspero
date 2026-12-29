//! Whether a work's free copy can be fetched by a program, or only read in
//! a browser (#204).
//!
//! A free copy is often only an article page on PubMed Central or Europe
//! PMC: their PDF links answer a script with a challenge, a 403 or a 404
//! (Europe PMC's `?pdf=render` and `ptpmcrender.fcgi`, PMC's
//! `/articles/PMC…/pdf/`; tried 2026-11-22). So do many publishers' PDF
//! links that OpenAlex offers (NEJM, JAMA, the Lancet, Wiley, …; probed
//! 2026-11-29). [`FreeCopyKind`] says which case a client is in, as data.

use serde::{Deserialize, Serialize};

use crate::id::{Doi, WorkId};

/// Whether, and where, a work can be read free and legally (as with
/// Unpaywall, whose data OpenAlex carries).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct OpenAccess {
    /// Free to read somewhere.
    pub is_oa: bool,
    /// Unpaywall's classes: `gold`, `diamond`, `hybrid`, `bronze` (free on
    /// the publisher's site without a licence), `green` (a repository
    /// copy), `closed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The best free copy as a PDF.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_url: Option<String>,
    /// The best free copy's page (HTML full text or a landing page).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// That copy's licence, e.g. `cc-by`; none for bronze.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// `publishedVersion`, `acceptedVersion` or `submittedVersion`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Who said so: "openalex", "europepmc", ….
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Every free copy known, each once, the best (the one above) first:
    /// what to try when it can't be had. OpenAlex's, Europe PMC's and
    /// PMC's, from a lookup or a search. Empty means none was listed, not
    /// that there is none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub copies: Vec<OpenAccessCopy>,
}

/// One free copy of a work ([`OpenAccess::copies`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct OpenAccessCopy {
    /// Where it is, by name: a journal, or a repository ("PubMed
    /// Central").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_type: Option<HostType>,
    /// Its page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pdf_url: Option<String>,
    /// As [`OpenAccess::license`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license: Option<String>,
    /// As [`OpenAccess::version`]. OpenAlex gives `submittedVersion` for
    /// many repository copies whose version it doesn't know.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    /// Who said so, as [`OpenAccess::source`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

/// Whose site a free copy is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum HostType {
    /// Where the work was published: a journal's, a conference's or a
    /// book's.
    Publisher,
    /// An archive: a university's, PubMed Central, arXiv, ….
    Repository,
}

/// What kind of free copy is known: a PDF a program can fetch, a copy to
/// read only in a browser, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum FreeCopyKind {
    /// `pdf_url` is a PDF not known to turn programs away.
    Pdf,
    /// Free to read, but only as a page (`url`) or through a PDF link that
    /// turns programs away: PMC's and Europe PMC's article pages, their
    /// author manuscripts and articles outside PMC's open-access subset,
    /// and publishers' sites that answer programs with a challenge.
    BrowserOnly,
    /// No free copy is known (`is_oa` false).
    #[serde(rename = "none")]
    NoneKnown,
}

impl FreeCopyKind {
    pub const ALL: &[FreeCopyKind] = &[
        FreeCopyKind::Pdf,
        FreeCopyKind::BrowserOnly,
        FreeCopyKind::NoneKnown,
    ];

    /// As serialized: `pdf`, `browser_only` or `none`.
    pub fn as_str(self) -> &'static str {
        match self {
            FreeCopyKind::Pdf => "pdf",
            FreeCopyKind::BrowserOnly => "browser_only",
            FreeCopyKind::NoneKnown => "none",
        }
    }
}

impl OpenAccess {
    /// What kind of free copy this is: [`Pdf`](FreeCopyKind::Pdf) for a
    /// `pdf_url` that [`pdf_is_fetchable`], else
    /// [`BrowserOnly`](FreeCopyKind::BrowserOnly) when the work is free,
    /// else [`NoneKnown`](FreeCopyKind::NoneKnown).
    pub fn free_copy(&self) -> FreeCopyKind {
        if self.pdf_url.as_deref().is_some_and(pdf_is_fetchable) {
            FreeCopyKind::Pdf
        } else if self.is_oa {
            FreeCopyKind::BrowserOnly
        } else {
            FreeCopyKind::NoneKnown
        }
    }
}

impl OpenAccess {
    /// This open access without the copies that are another version's
    /// than the work with `ids` ([`another_versions_copy`]): those links
    /// dropped and, when no link is left, the work not known to be free
    /// (`is_oa` false, its status, licence and version, which were that
    /// copy's, unknown), unless one of its other copies can stand in.
    /// Unchanged when no link is another version's.
    #[must_use]
    pub fn without_other_versions(mut self, ids: &[WorkId]) -> Self {
        self.copies.retain(|copy| !copy.is_another_versions(ids));
        let other = |url: &Option<String>| {
            url.as_deref()
                .is_some_and(|u| another_versions_copy(u, ids))
        };
        let (page, pdf) = (other(&self.url), other(&self.pdf_url));
        if !page && !pdf {
            return self;
        }
        if page {
            self.url = None;
        }
        if pdf {
            self.pdf_url = None;
        }
        if self.url.is_none() && self.pdf_url.is_none() {
            self.is_oa = false;
            self.status = None;
            self.license = None;
            self.version = None;
            if let Some(next) = self.copies.first().cloned() {
                self.is_oa = true;
                self.status =
                    (next.host_type == Some(HostType::Repository)).then(|| "green".to_owned());
                self.url = next.url;
                self.pdf_url = next.pdf_url;
                self.license = next.license;
                self.version = next.version;
            }
        }
        self
    }

    /// The most [`copies`](Self::copies) kept. OpenAlex lists 203 for one
    /// release of a software package, each another release's; a paper has
    /// a handful.
    pub const MAX_COPIES: usize = 20;

    /// Adds free copies to [`copies`](Self::copies), each once and in the
    /// order worth trying: the first there stays first, the rest by
    /// version (published, accepted, submitted, unknown), then a PDF a
    /// program can fetch, another PDF, a page alone; else as given. Of two
    /// at one page the one with a PDF is kept, with what only the other
    /// says, or both if their PDFs differ.
    pub fn add_copies(&mut self, copies: impl IntoIterator<Item = OpenAccessCopy>) {
        for copy in copies {
            if copy.url.is_none() && copy.pdf_url.is_none() {
                continue;
            }
            match self.copies.iter_mut().find(|known| known.same_as(&copy)) {
                Some(known) => known.join(copy),
                None => self.copies.push(copy),
            }
        }
        if let [_, rest @ ..] = self.copies.as_mut_slice() {
            rest.sort_by_key(OpenAccessCopy::rank);
        }
        self.copies.truncate(Self::MAX_COPIES);
    }
}

impl OpenAccessCopy {
    /// What kind of copy this is, as [`OpenAccess::free_copy`] says of the
    /// best: a PDF a program can fetch, or one to read in a browser.
    pub fn free_copy(&self) -> FreeCopyKind {
        if self.pdf_url.as_deref().is_some_and(pdf_is_fetchable) {
            FreeCopyKind::Pdf
        } else {
            FreeCopyKind::BrowserOnly
        }
    }

    /// Whether either link is another version's than the work with `ids`
    /// ([`another_versions_copy`]).
    pub fn is_another_versions(&self, ids: &[WorkId]) -> bool {
        [&self.url, &self.pdf_url]
            .into_iter()
            .flatten()
            .any(|u| another_versions_copy(u, ids))
    }

    /// One PDF, or one page without two different PDFs.
    fn same_as(&self, other: &Self) -> bool {
        let same = |a: &Option<String>, b: &Option<String>| match (a, b) {
            (Some(a), Some(b)) => Some(page_key(a) == page_key(b)),
            _ => None,
        };
        match same(&self.pdf_url, &other.pdf_url) {
            Some(same_pdf) => same_pdf,
            None => same(&self.url, &other.url) == Some(true),
        }
    }

    /// Takes in another account of the same copy: the one with a PDF
    /// leads, and the other fills its gaps.
    fn join(&mut self, mut other: Self) {
        if self.pdf_url.is_none() && other.pdf_url.is_some() {
            std::mem::swap(self, &mut other);
        }
        self.host = self.host.take().or(other.host);
        self.host_type = self.host_type.or(other.host_type);
        self.url = self.url.take().or(other.url);
        self.license = self.license.take().or(other.license);
        self.version = self.version.take().or(other.version);
    }

    /// Lower is better.
    fn rank(&self) -> (u8, u8) {
        let version = match self.version.as_deref() {
            Some("publishedVersion") => 0,
            Some("acceptedVersion") => 1,
            Some("submittedVersion") => 2,
            _ => 3,
        };
        let kind = match (self.free_copy(), &self.pdf_url) {
            (FreeCopyKind::Pdf, _) => 0,
            (_, Some(_)) => 1,
            _ => 2,
        };
        (version, kind)
    }
}

/// What tells two links to one page or file apart from two pages: the
/// address without its scheme, `www.` and closing slash. PMC's pages have
/// two addresses, and Europe PMC's links to them a `?tool=`.
fn page_key(url: &str) -> String {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let pmc = [
        "ncbi.nlm.nih.gov/pmc/articles/",
        "pmc.ncbi.nlm.nih.gov/articles/",
    ]
    .iter()
    .find_map(|site| rest.strip_prefix(site));
    let key = match pmc {
        Some(article) => {
            let path = article.split(['?', '#']).next().unwrap_or(article);
            format!("pmc:{}", path.strip_prefix("pmc").unwrap_or(path))
        }
        None => rest.to_owned(),
    };
    key.trim_end_matches('/').to_owned()
}

/// Whether `url` is the copy of another version of the work with `ids`:
/// it names a DOI (at doi.org, or in a publisher's path,
/// `cochranelibrary.com/cdsr/doi/10.1002/14651858.CD001955.pub4/pdf/full`)
/// that is another numbered version of one of the work's DOIs
/// ([`Doi::other_version`]). OpenAlex merges a Cochrane review's versions,
/// and offers one version's copy for another's. Other DOIs aren't held
/// against a link: a repository's copy has the repository's own DOI, and a
/// work can have two (checked on 48,416 OpenAlex records, 2026-11-27).
pub fn another_versions_copy(url: &str, ids: &[WorkId]) -> bool {
    let Ok(WorkId::Doi(named)) = url.trim().parse::<WorkId>() else {
        return false;
    };
    let own = ids.iter().filter_map(|id| match id {
        WorkId::Doi(d) => Some(d),
        _ => None,
    });
    let mut versions = false;
    for doi in own {
        if names(&named, doi) {
            return false;
        }
        versions |= doi.other_version(&named);
    }
    versions
}

/// Whether a link's DOI is `doi`, maybe with its page's path after it.
fn names(link: &Doi, doi: &Doi) -> bool {
    link == doi
        || link
            .as_str()
            .strip_prefix(doi.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
}

/// Publishers' and repositories' sites whose PDF links turn programs
/// away, each with its subdomains: every probe answered 403, a Cloudflare
/// or Akamai challenge ("Just a moment…", "Access Denied"), or a 200 or
/// 202 HTML page instead of the PDF. Probed 2026-11-29 with three of
/// OpenAlex's `pdf_url`s per site (47 sites, nearly all among those most
/// often linked on the red-team tape), aspero's user agent, redirects
/// followed. A site that
/// changes can be probed again and taken off.
///
/// Sites that served PDFs then, and stay fetchable: `arxiv.org`,
/// `biorxiv.org`, `link.springer.com`, `biomedcentral.com`,
/// `springeropen.com`, `nature.com`, `cambridge.org`, `frontiersin.org`,
/// `journals.plos.org`, `ieeexplore.ieee.org`, `iopscience.iop.org`,
/// `jstage.jst.go.jp`, `scielo.br`, `researchsquare.com`,
/// `aclanthology.org`, `archive.org`, `hal.science`, `ora.ox.ac.uk`,
/// `dergipark.org.tr` and PMC's open data on AWS. Others were left as
/// they were: `cochranelibrary.com` (one PDF, two 429s), `dovepress.com`
/// (404s), and `doi.org` links, which lead to many sites.
const REFUSE_PROGRAMS: &[&str] = &[
    "academic.oup.com",
    "acm.org",
    "ahajournals.org",
    "annualreviews.org",
    "aps.org",
    "bjanaesthesia.org",
    "bmj.com",
    "cairn.info",
    "cell.com",
    "degruyter.com",
    "degruyterbrill.com",
    "escholarship.org",
    "ersjournals.com",
    "hindawi.com",
    "jamanetwork.com",
    "mdpi.com",
    "nejm.org",
    "pubs.acs.org",
    "pubs.rsc.org",
    "sagepub.com",
    "sciencedirect.com",
    "tandfonline.com",
    "thelancet.com",
    "thieme-connect.de",
    "wiley.com",
];

/// Whether a PDF link can be fetched by a program, as far as is known: not
/// PubMed Central's site (`pmc.ncbi.nlm.nih.gov`, `ncbi.nlm.nih.gov/pmc/`),
/// whose PDF links serve a browser challenge, nor Europe PMC's rendering
/// of a PMC article (`?pdf=render`, `ptpmcrender.fcgi`), which answers
/// scripts with 403, nor a site known to turn programs away
/// (NEJM, JAMA, the Lancet, BMJ, Wiley, Elsevier's ScienceDirect and
/// Cell, …, probed 2026-11-29). Every other address is taken as fetchable:
/// other publishers may still turn a script away, which can't be known
/// without fetching.
pub fn pdf_is_fetchable(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let rest = lower
        .strip_prefix("https://")
        .or_else(|| lower.strip_prefix("http://"))
        .unwrap_or(&lower);
    let (host, path) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let host = host.rsplit('@').next().unwrap_or(host);
    let host = host.split(':').next().unwrap_or(host);
    let host = host.trim_end_matches('.');
    let host = host.strip_prefix("www.").unwrap_or(host);
    let pmc_site =
        host == "pmc.ncbi.nlm.nih.gov" || (host == "ncbi.nlm.nih.gov" && path.starts_with("/pmc/"));
    let europe_pmc = matches!(host, "europepmc.org" | "ebi.ac.uk");
    let rendered = path.contains("pdf=render") || path.contains("ptpmcrender.fcgi");
    let refuses = REFUSE_PROGRAMS.iter().any(|site| {
        host.strip_suffix(site)
            .is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))
    });
    !(pmc_site || (europe_pmc && rendered) || refuses)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(version: &str, url: &str, pdf: Option<&str>) -> OpenAccessCopy {
        OpenAccessCopy {
            url: Some(url.into()),
            pdf_url: pdf.map(Into::into),
            version: Some(version.into()),
            ..OpenAccessCopy::default()
        }
    }

    fn pages(oa: &OpenAccess) -> Vec<&str> {
        oa.copies.iter().filter_map(|c| c.url.as_deref()).collect()
    }

    #[test]
    fn copies_are_listed_once_the_best_first() {
        let mut oa = OpenAccess::default();
        oa.add_copies([
            // The best stays first, whatever its version.
            copy("submittedVersion", "https://best.org/1", None),
            copy(
                "submittedVersion",
                "https://a.org/1",
                Some("https://a.org/1.pdf"),
            ),
            copy("publishedVersion", "https://b.org/1", None),
            copy(
                "publishedVersion",
                "https://www.nejm.org/1",
                Some("https://www.nejm.org/1.pdf"),
            ),
            copy(
                "publishedVersion",
                "https://c.org/1",
                Some("https://c.org/1.pdf"),
            ),
            copy("acceptedVersion", "https://d.org/1", None),
            // The same pages again.
            copy("submittedVersion", "http://www.b.org/1/", None),
            copy(
                "submittedVersion",
                "https://d.org/1",
                Some("https://d.org/file"),
            ),
            // Another file at one page.
            copy(
                "submittedVersion",
                "https://a.org/1",
                Some("https://a.org/2.pdf"),
            ),
            OpenAccessCopy::default(),
        ]);
        assert_eq!(
            pages(&oa),
            [
                "https://best.org/1",
                "https://c.org/1",
                "https://www.nejm.org/1",
                "https://b.org/1",
                "https://a.org/1",
                "https://d.org/1",
                "https://a.org/1",
            ]
        );
        assert_eq!(oa.copies[5].pdf_url.as_deref(), Some("https://d.org/file"));
        assert_eq!(oa.copies[1].free_copy(), FreeCopyKind::Pdf);
        assert_eq!(oa.copies[2].free_copy(), FreeCopyKind::BrowserOnly);
        let before = oa.clone();
        oa.add_copies(before.copies.clone());
        assert_eq!(oa, before);
    }

    #[test]
    fn a_pmc_page_is_one_copy_at_either_address() {
        let mut oa = OpenAccess::default();
        let bare = OpenAccessCopy {
            url: Some("https://pmc.ncbi.nlm.nih.gov/articles/PMC123/".into()),
            host: Some("PubMed Central".into()),
            ..OpenAccessCopy::default()
        };
        oa.add_copies([
            bare,
            copy(
                "acceptedVersion",
                "https://www.ncbi.nlm.nih.gov/pmc/articles/123",
                None,
            ),
            copy(
                "",
                "https://www.ncbi.nlm.nih.gov/pmc/articles/PMC123/?tool=EBI",
                None,
            ),
            copy("", "https://europepmc.org/articles/PMC123", None),
        ]);
        assert_eq!(oa.copies.len(), 2);
        assert_eq!(oa.copies[0].host.as_deref(), Some("PubMed Central"));
        assert_eq!(oa.copies[0].version.as_deref(), Some("acceptedVersion"));
    }

    #[test]
    fn copies_are_capped() {
        let mut oa = OpenAccess::default();
        oa.add_copies((0..203).map(|n| copy("", &format!("https://x.org/{n}"), None)));
        assert_eq!(oa.copies.len(), OpenAccess::MAX_COPIES);
    }

    /// Another version's copies go, and the next of the work's own stands
    /// in for a best one that goes.
    #[test]
    fn another_versions_copies_go_and_the_next_stands_in() {
        let ids = [WorkId::Doi(
            "10.1002/14651858.cd001955.pub5".parse().unwrap(),
        )];
        let pub4 = "https://doi.org/10.1002/14651858.cd001955.pub4";
        let mut oa = OpenAccess {
            is_oa: true,
            status: Some("bronze".into()),
            url: Some(pub4.into()),
            ..OpenAccess::default()
        };
        let mut pmc = copy("publishedVersion", "https://pmc.example/1", None);
        pmc.host_type = Some(HostType::Repository);
        oa.add_copies([copy("publishedVersion", pub4, None), pmc]);
        let oa = oa.without_other_versions(&ids);
        assert_eq!(pages(&oa), ["https://pmc.example/1"]);
        assert_eq!(oa.url.as_deref(), Some("https://pmc.example/1"));
        assert_eq!((oa.is_oa, oa.status.as_deref()), (true, Some("green")));
    }

    #[test]
    fn pmc_and_europe_pmc_renders_are_browser_only() {
        for url in [
            "https://europepmc.org/articles/PMC8371605?pdf=render",
            "https://europepmc.org/backend/ptpmcrender.fcgi?accid=PMC6439620&blobtype=pdf",
            "https://www.ebi.ac.uk/europepmc/webservices/rest/PMC1/ptpmcrender.fcgi",
            "https://pmc.ncbi.nlm.nih.gov/articles/PMC10772984/pdf/bbad467.pdf",
            "https://www.ncbi.nlm.nih.gov/pmc/articles/PMC13752167/pdf/?tool=EBI",
            "HTTP://PMC.NCBI.NLM.NIH.GOV/articles/PMC1/pdf/",
        ] {
            assert!(!pdf_is_fetchable(url), "{url}");
        }
        for url in [
            "https://pmc-oa-opendata.s3.amazonaws.com/PMC8114386.1/PMC8114386.1.pdf",
            "https://europepmc.org/api/fulltextRepo?pprId=PPR454062&type=FILE&fileName=x.pdf",
            "https://arxiv.org/pdf/1706.03762",
            "https://www.ncbi.nlm.nih.gov/books/NBK1/pdf/x.pdf",
            "https://example.org/render?pdf=render",
        ] {
            assert!(pdf_is_fetchable(url), "{url}");
        }
    }

    /// OpenAlex's `pdf_url`s for 10.1056/NEJMoa0804656,
    /// 10.1001/jama.2018.12163 and 10.1093/bja/aev360, each a 403 to a
    /// program, and their kind on other publishers' sites.
    #[test]
    fn publishers_that_turn_programs_away_are_browser_only() {
        for url in [
            "https://www.nejm.org/doi/pdf/10.1056/NEJMoa0804656?articleTools=true",
            "https://jamanetwork.com/journals/jama/articlepdf/2702145/jama_harris_2018_oi_180090.pdf",
            "https://www.bjanaesthesia.org/article/S0007-0912(17)30526-3/pdf",
            "https://www.thelancet.com/action/showPdf?pii=S0140-6736(20)30183-5",
            "https://thorax.bmj.com/content/thoraxjnl/75/1/1.full.pdf",
            "https://agupubs.onlinelibrary.wiley.com/doi/pdfdirect/10.1029/2019GL1",
            "http://www.sciencedirect.com./science/article/pii/S1/pdf",
            "https://downloads.hindawi.com/journals/bmri/2022/4817488.pdf",
        ] {
            assert!(!pdf_is_fetchable(url), "{url}");
        }
        for url in [
            "https://link.springer.com/content/pdf/10.1007/s1.pdf",
            "https://www.nature.com/articles/s41586-020-1.pdf",
            "https://bmcpublichealth.biomedcentral.com/counter/pdf/10.1186/s1",
            "https://notwiley.com/x.pdf",
            "https://bmj.com.example.org/x.pdf",
            "https://repository.example/nejm.org/x.pdf",
        ] {
            assert!(pdf_is_fetchable(url), "{url}");
        }
    }

    fn ids(ids: &[&str]) -> Vec<WorkId> {
        ids.iter().map(|s| s.parse().unwrap()).collect()
    }

    /// OpenAlex's record of a Cochrane review's `.pub5` (W1949163494)
    /// offers `.pub4`'s PDF; a repository's copy with its own DOI, or the
    /// work's own page, stand.
    #[test]
    fn another_versions_copy_is_dropped() {
        let pub5 = ids(&["doi:10.1002/14651858.cd001955.pub5", "pmcid:PMC9831289"]);
        for url in [
            "https://doi.org/10.1002/14651858.cd001955.pub4",
            "https://www.cochranelibrary.com/cdsr/doi/10.1002/14651858.CD001955.pub4/pdf/full",
            "https://doi.org/10.1002/14651858.CD001955",
        ] {
            assert!(another_versions_copy(url, &pub5), "{url}");
        }
        for url in [
            "https://doi.org/10.1002/14651858.cd001955.pub5",
            "https://www.cochranelibrary.com/cdsr/doi/10.1002/14651858.CD001955.pub5/pdf/full",
            "https://pmc.ncbi.nlm.nih.gov/articles/PMC9831289/",
            "https://doi.org/10.25405/ncl.34560306.v1",
            "https://doi.org/10.1002/14651858.cd001956.pub4",
        ] {
            assert!(!another_versions_copy(url, &pub5), "{url}");
        }
        let mut oa = OpenAccess {
            is_oa: true,
            status: Some("bronze".into()),
            url: Some("https://doi.org/10.1002/14651858.cd001955.pub4".into()),
            pdf_url: Some(
                "https://www.cochranelibrary.com/cdsr/doi/10.1002/14651858.CD001955.pub4/pdf/full"
                    .into(),
            ),
            ..OpenAccess::default()
        };
        let gone = oa.clone().without_other_versions(&pub5);
        assert!(!gone.is_oa);
        assert_eq!(gone.free_copy(), FreeCopyKind::NoneKnown);
        assert_eq!((gone.url, gone.pdf_url, gone.status), (None, None, None));
        oa.url = Some("https://pmc.ncbi.nlm.nih.gov/articles/PMC9831289/".into());
        let kept = oa.clone().without_other_versions(&pub5);
        assert!(kept.is_oa && kept.pdf_url.is_none());
        assert_eq!(kept.url, oa.url);
        let pub4 = ids(&["doi:10.1002/14651858.cd001955.pub4"]);
        assert_eq!(oa.clone().without_other_versions(&pub4), oa);
    }

    #[test]
    fn kinds_follow_the_pdf_link_then_is_oa() {
        let mut oa = OpenAccess::default();
        assert_eq!(oa.free_copy(), FreeCopyKind::NoneKnown);
        oa.is_oa = true;
        oa.url = Some("https://pmc.ncbi.nlm.nih.gov/articles/PMC2918907/".into());
        assert_eq!(oa.free_copy(), FreeCopyKind::BrowserOnly);
        oa.pdf_url = Some("https://europepmc.org/articles/PMC2918907?pdf=render".into());
        assert_eq!(oa.free_copy(), FreeCopyKind::BrowserOnly);
        oa.pdf_url = Some("https://journal.example/article.pdf".into());
        assert_eq!(oa.free_copy(), FreeCopyKind::Pdf);
        let names: Vec<String> = FreeCopyKind::ALL
            .iter()
            .map(|k| {
                serde_json::to_value(k)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        let strs: Vec<&str> = FreeCopyKind::ALL.iter().map(|k| k.as_str()).collect();
        assert_eq!(names, strs);
        assert_eq!(strs, ["pdf", "browser_only", "none"]);
    }
}
