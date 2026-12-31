//! Europe PMC provider: biomedical and life-science literature.
//!
//! Covers PubMed, PubMed Central and preprints; free and keyless. Adds
//! what the other providers lack: PMCID lookup, broad abstract coverage
//! for biomedical work, "Retracted Publication" flags, and PubMed's
//! errata, retractions, expressions of concern and updates in both
//! directions (`commentCorrectionList`, in the core records it already
//! asks for).
//!
//! - Lookups batch PMIDs, PMCIDs and DOIs into one OR query
//!   (`(EXT_ID:… AND SRC:MED) OR PMCID:… OR DOI:"…"`); results come back
//!   unordered and are matched by identifier.
//! - Search is relevance-ordered and pages by `cursorMark` *without*
//!   losing that order (checked 2026-11-10, unlike Crossref and DataCite).

use std::sync::Arc;
use std::time::Duration;

use aspero_core::csl::{null_default, plain_text, strip_markup};
use aspero_core::http::{escape_lucene, status_error};
use aspero_core::query::{
    check_supported, lucene_and, lucene_quoted, lucene_term, lucene_words, lucene_years,
    render_lucene,
};
use aspero_core::{
    BooleanSupport, Capabilities, Cursor, Doi, Error, FieldSet, Filter, FilterValue, Hit, HostType,
    HttpClient, HttpRequest, HttpResponse, IdKind, Lookup, Nbk, Notice, NoticeKind, OpenAccess,
    OpenAccessCopy, Page, PartialDate, Person, Pmcid, Pmid, Provider, ProviderId, QueryNode, Raw,
    Refusal, RefusalReason, ResiliencePolicy, Response, Result, SearchMode, SearchQuery, Sort,
    SourceRecord, StudyKind, TermField, Work, WorkId, WorkType, tidy_abstract,
};
use async_trait::async_trait;
use jiff::Timestamp;
use serde::Deserialize;

mod notices;

pub use notices::{CitedNotice, cited_notices};

pub const ID: ProviderId = ProviderId::from_static("europepmc");

pub const DEFAULT_BASE_URL: &str = "https://www.ebi.ac.uk/europepmc/webservices/rest";

/// Identifiers per batched lookup.
const MAX_BATCH: usize = 50;

/// Europe PMC's page-size cap.
const MAX_PAGE: u32 = 1000;

#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct EuropePmcConfig {
    pub base_url: String,
}

impl Default for EuropePmcConfig {
    fn default() -> Self {
        EuropePmcConfig {
            base_url: DEFAULT_BASE_URL.to_owned(),
        }
    }
}

pub struct EuropePmc {
    config: EuropePmcConfig,
    http: Arc<dyn HttpClient>,
    capabilities: Capabilities,
}

impl EuropePmc {
    pub fn new(config: EuropePmcConfig, http: Arc<dyn HttpClient>) -> Self {
        let mut capabilities = Capabilities::default();
        capabilities.lookup_kinds = vec![IdKind::Pmid, IdKind::Pmcid, IdKind::Doi, IdKind::Nbk];
        capabilities.max_batch = MAX_BATCH;
        // All of PubMed is here, a day behind at most; other sources have
        // their PMIDs from it later.
        capabilities.final_misses = vec![IdKind::Pmid];
        capabilities.fields = FieldSet::ALL;
        capabilities.search = true;
        capabilities.corrections = true;
        capabilities.search_filters = vec![
            Filter::Years,
            Filter::OpenAccess,
            Filter::Author,
            Filter::Title,
            Filter::Container,
            Filter::Keywords,
            Filter::Abstract,
            Filter::AuthorId,
            Filter::NotRetracted,
            Filter::Language,
            Filter::HasAbstract,
            Filter::StudyKind,
            Filter::Since,
            Filter::Identifier,
        ];
        capabilities.sorts = vec![Sort::Relevance, Sort::Newest, Sort::MostCited];
        // Lucene: AND, OR and NOT across fields, nested.
        capabilities.search_any = BooleanSupport::Anywhere;
        capabilities.search_none = BooleanSupport::Anywhere;
        capabilities.search_nesting = true;
        // `*` ends a word, though not in a phrase, where it finds the bare
        // stem (checked live 2026-12-31).
        capabilities.search_truncation = vec![
            TermField::Keywords,
            TermField::Title,
            TermField::Author,
            TermField::Container,
            TermField::Abstract,
        ];
        EuropePmc {
            config,
            http,
            capabilities,
        }
    }

    pub fn default_policy() -> ResiliencePolicy {
        let mut policy = ResiliencePolicy::default();
        policy.min_interval = Duration::from_millis(200);
        policy
    }

    async fn search_raw(&self, params: &[(&str, String)]) -> Result<(WireResults, Timestamp)> {
        let base = format!("{}/search", self.config.base_url.trim_end_matches('/'));
        let url = url::Url::parse_with_params(&base, params)
            .map_err(|e| Error::BadRequest(format!("invalid Europe PMC base URL: {e}")))?;
        let resp = self
            .http
            .send(HttpRequest::get(String::from(url)).header("accept", "application/json"))
            .await?;
        check(&resp)?;
        let results = serde_json::from_slice(&resp.body).map_err(Error::decode)?;
        Ok((results, resp.received_at))
    }
}

fn check(resp: &HttpResponse) -> Result<()> {
    if resp.is_success() {
        return Ok(());
    }
    Err(match resp.status {
        400 => Error::BadRequest("rejected by Europe PMC".into()),
        _ => status_error(resp, None),
    })
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct WireResults {
    hit_count: Option<u64>,
    next_cursor_mark: Option<String>,
    #[serde(deserialize_with = "null_default")]
    result_list: ResultList,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ResultList {
    #[serde(deserialize_with = "null_default")]
    result: Vec<serde_json::Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct WireRecord {
    id: Option<String>,
    source: Option<String>,
    pmid: Option<String>,
    pmcid: Option<String>,
    doi: Option<String>,
    title: Option<String>,
    #[serde(deserialize_with = "null_default")]
    author_list: AuthorList,
    pub_year: Option<String>,
    first_publication_date: Option<String>,
    #[serde(deserialize_with = "null_default")]
    journal_info: JournalInfo,
    page_info: Option<String>,
    abstract_text: Option<String>,
    #[serde(deserialize_with = "null_default")]
    pub_type_list: PubTypes,
    cited_by_count: Option<u64>,
    is_open_access: Option<String>,
    license: Option<String>,
    #[serde(deserialize_with = "null_default")]
    full_text_url_list: FullTextUrls,
    /// NCBI Bookshelf ID, for books and chapters (StatPearls).
    bookid: Option<String>,
    #[serde(deserialize_with = "null_default")]
    book_or_report_details: BookDetails,
    /// PubMed's comments and corrections: errata, retractions, ….
    #[serde(deserialize_with = "null_default")]
    comment_correction_list: notices::CommentCorrections,
    /// PubMed's publication model: `Print`, `Print-Electronic`,
    /// `Electronic`, `Electronic-eCollection`, ….
    pub_model: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct BookDetails {
    publisher: Option<String>,
    /// The book a chapter is part of, e.g. "StatPearls".
    comprising_title: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct FullTextUrls {
    #[serde(rename = "fullTextUrl")]
    #[serde(deserialize_with = "null_default")]
    full_text_url: Vec<FullTextUrl>,
}

/// A full-text link, e.g. `{"availabilityCode": "OA", "documentStyle":
/// "pdf", "site": "Europe_PMC", "url": "…"}`. Codes: OA (open access), F
/// (free to read), S (subscription).
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct FullTextUrl {
    availability_code: Option<String>,
    document_style: Option<String>,
    site: Option<String>,
    url: Option<String>,
}

impl WireRecord {
    /// The print issue's date: none for a work published only online
    /// (`Electronic`, `Electronic-eCollection`), whose issue date is no
    /// print date and often its online one.
    fn print_date(&self) -> Option<PartialDate> {
        let online_only = matches!(
            self.pub_model.as_deref(),
            Some("Electronic" | "Electronic-eCollection")
        );
        self.journal_info.print_date().filter(|_| !online_only)
    }

    fn open_access(&self) -> Option<OpenAccess> {
        let links = &self.full_text_url_list.full_text_url;
        if self.is_open_access.is_none() && links.is_empty() {
            return None;
        }
        let mut open: Vec<&FullTextUrl> = links
            .iter()
            .filter(|l| matches!(l.availability_code.as_deref(), Some("OA" | "F")))
            .collect();
        // Europe PMC's own copies first: stable, and the PDF renders.
        open.sort_by_key(|l| l.site.as_deref() != Some("Europe_PMC"));
        let first = |style: &str, site: Option<&str>| {
            open.iter()
                .filter(|l| l.document_style.as_deref() == Some(style))
                .find(|l| site.is_none() || l.site.as_deref() == site)
                .and_then(|l| l.url.clone())
        };
        let mut oa = OpenAccess::default();
        oa.pdf_url = first("pdf", None);
        oa.url = first("html", None);
        oa.is_oa =
            self.is_open_access.as_deref() == Some("Y") || oa.pdf_url.is_some() || oa.url.is_some();
        oa.license = self
            .license
            .as_deref()
            .map(|l| l.trim().to_lowercase().replace(' ', "-"));
        // Closed, by a Creative Commons licence, contradicts itself: the
        // licence is the article's, and Europe PMC only lacks its text.
        let creative = |l: &str| l.starts_with("cc-") || l.starts_with("cc0");
        if !oa.is_oa && oa.license.as_deref().is_some_and(creative) {
            return None;
        }
        oa.source = Some("europepmc".into());
        // A copy a site: its page and its PDF.
        let mut sites: Vec<&str> = open.iter().filter_map(|l| l.site.as_deref()).collect();
        sites.dedup();
        oa.add_copies(sites.into_iter().map(|site| {
            let mut copy = OpenAccessCopy::default();
            (copy.host, copy.host_type) = match site {
                "Europe_PMC" => (Some("Europe PMC".into()), Some(HostType::Repository)),
                "PubMedCentral" => (Some("PubMed Central".into()), Some(HostType::Repository)),
                "DOI" => (None, Some(HostType::Publisher)),
                // Who found it (Unpaywall), not where it is.
                _ => (None, None),
            };
            copy.url = first("html", Some(site));
            copy.pdf_url = first("pdf", Some(site));
            copy.source = Some("europepmc".into());
            copy
        }));
        Some(oa)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct AuthorList {
    #[serde(deserialize_with = "null_default")]
    author: Vec<Author>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
// The wire's names: `authorId` is Europe PMC's.
#[allow(clippy::struct_field_names)]
struct Author {
    full_name: Option<String>,
    first_name: Option<String>,
    last_name: Option<String>,
    collective_name: Option<String>,
    author_id: Option<AuthorId>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AuthorId {
    #[serde(rename = "type")]
    id_type: Option<String>,
    value: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
#[serde(rename_all = "camelCase")]
struct JournalInfo {
    year_of_publication: Option<i16>,
    /// 0 when the issue names no single month.
    month_of_publication: Option<i64>,
    /// As PubMed gives it: "2026 Sep", "2026 Mar-Apr", "2026 Sept 15".
    date_of_publication: Option<String>,
    /// "2026-09-01": unknown parts padded with `01`.
    print_publication_date: Option<String>,
    volume: Option<String>,
    issue: Option<String>,
    #[serde(deserialize_with = "null_default")]
    journal: Journal,
}

impl JournalInfo {
    /// The journal issue's date, as precise as it's given. The padded
    /// `printPublicationDate` lends only its year; the month is
    /// `monthOfPublication`, else the first named in `dateOfPublication`
    /// ("2026 Mar-Apr"), and the day one given after a single month
    /// ("2026 Sept 15").
    fn print_date(&self) -> Option<PartialDate> {
        let padded = self.print_publication_date.as_deref();
        let year = self
            .year_of_publication
            .or_else(|| padded?.get(..4)?.parse().ok())?;
        let words: Vec<&str> = self
            .date_of_publication
            .as_deref()
            .unwrap_or_default()
            .split_whitespace()
            .collect();
        let named = words.get(1).and_then(|w| month_named(w));
        let month = self
            .month_of_publication
            .and_then(|m| u8::try_from(m).ok())
            .filter(|m| (1..=12).contains(m))
            .or(named);
        let day = match words[..] {
            [_, one, day] if named.is_some() && !one.contains(['-', '/']) => day.parse().ok(),
            _ => None,
        };
        PartialDate::new(year, month, day).or_else(|| PartialDate::new(year, month, None))
    }
}

/// The month a word starts with ("Sep", "Sept", "Mar-Apr").
fn month_named(word: &str) -> Option<u8> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let word = word.get(..3)?.to_ascii_lowercase();
    let at = MONTHS.iter().position(|m| *m == word)?;
    u8::try_from(at + 1).ok()
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Journal {
    title: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct PubTypes {
    #[serde(deserialize_with = "null_default")]
    pub_type: Vec<String>,
}

impl Author {
    fn person(self) -> Option<Person> {
        let mut person = Person::default();
        match (self.last_name, self.collective_name, self.full_name) {
            (Some(last), _, _) => {
                person.family = Some(last);
                person.given = self.first_name;
            }
            (None, Some(name), _) | (None, None, Some(name)) => person.literal = Some(name),
            (None, None, None) => return None,
        }
        person.orcid = self
            .author_id
            .filter(|id| id.id_type.as_deref() == Some("ORCID"))
            .and_then(|id| id.value);
        Some(person).filter(Person::is_named)
    }
}

/// The record, or `None` with a warning when it doesn't decode: one bad
/// record shouldn't cost the rest of the page.
fn or_skip(record: serde_json::Result<SourceRecord>) -> Option<SourceRecord> {
    record
        .inspect_err(|e| {
            tracing::warn!(
                target: "aspero::net",
                provider = %ID, "record_undecodable"
            );
            tracing::debug!(target: "aspero::net", provider = %ID, error = %e, "decode_error");
        })
        .ok()
}

fn to_record(value: &serde_json::Value, at: Timestamp) -> serde_json::Result<SourceRecord> {
    let r = WireRecord::deserialize(value)?;
    let open_access = r.open_access();
    let issued_print = r.print_date();
    let mut ids: Vec<WorkId> = Vec::new();
    ids.extend(
        r.pmid
            .as_deref()
            .and_then(|p| p.parse::<Pmid>().ok())
            .map(WorkId::Pmid),
    );
    ids.extend(
        r.pmcid
            .as_deref()
            .and_then(|p| p.parse::<Pmcid>().ok())
            .map(WorkId::Pmcid),
    );
    ids.extend(
        r.doi
            .as_deref()
            .and_then(|d| d.parse::<Doi>().ok())
            .map(WorkId::Doi),
    );
    let nbk = r.bookid.as_deref().and_then(|b| b.parse::<Nbk>().ok());
    ids.extend(nbk.map(WorkId::Nbk));
    let book = &r.book_or_report_details;

    let types = &r.pub_type_list.pub_type;
    let has = |t: &str| types.iter().any(|p| p.eq_ignore_ascii_case(t));
    let mut work = Work::default();
    work.title = r
        .title
        .map(|t| plain_text(t).trim_end_matches('.').to_owned());
    work.authors = r
        .author_list
        .author
        .into_iter()
        .filter_map(Author::person)
        .collect();
    work.issued = r
        .first_publication_date
        .as_deref()
        .and_then(|d| d.parse::<PartialDate>().ok())
        .or_else(|| {
            r.pub_year
                .as_deref()?
                .parse()
                .ok()
                .map(PartialDate::from_year)
        });
    work.work_type = if nbk.is_some() {
        // Bookshelf: a chapter of a book (a StatPearls article), or a book.
        Some(match book.comprising_title {
            Some(_) => WorkType::Chapter,
            None => WorkType::Book,
        })
    } else if r.source.as_deref() == Some("PPR") || has("Preprint") {
        Some(WorkType::Preprint)
    } else if has("Journal Article") || has("research-article") || has("Review") {
        Some(WorkType::JournalArticle)
    } else {
        None
    };
    work.study_kinds = study_kinds(types);
    work.issued_print = issued_print;
    // First publication (often online) vs the journal issue's year.
    let issued_year = work.issued.map(|d| d.year());
    let mut other: Vec<i16> = r
        .journal_info
        .year_of_publication
        .into_iter()
        .chain(r.pub_year.as_deref().and_then(|y| y.parse().ok()))
        .filter(|y| Some(*y) != issued_year)
        .collect();
    other.sort_unstable();
    other.dedup();
    work.other_years = other;
    work.container_title = r
        .journal_info
        .journal
        .title
        .or_else(|| book.comprising_title.clone())
        .map(plain_text);
    work.publisher.clone_from(&book.publisher);
    work.volume = r.journal_info.volume;
    work.issue = r.journal_info.issue;
    work.page = r.page_info;
    work.abstract_text = r
        .abstract_text
        .as_deref()
        .map(|a| tidy_abstract(&strip_markup(a)))
        .filter(|a| !a.is_empty());
    work.url = match (r.source.as_deref(), r.id.as_deref()) {
        _ if nbk.is_some() => nbk.map(|n| format!("https://www.ncbi.nlm.nih.gov/books/{n}/")),
        (Some(source), Some(id)) => Some(format!("https://europepmc.org/article/{source}/{id}")),
        _ => None,
    };
    work.cited_by_count = r.cited_by_count;
    work.open_access = open_access;
    if has("Retracted Publication") {
        let mut retraction = Notice::new(NoticeKind::Retraction);
        retraction.source = Some("europepmc".into());
        work.notices.push(retraction);
    }
    r.comment_correction_list.add_to(&mut work, &ids);
    Ok(SourceRecord::new(
        ID,
        ids,
        work,
        FieldSet::ALL,
        Raw::json(value),
        at,
    ))
}

/// The query clause that finds `id`.
fn clause(id: &WorkId) -> Result<String> {
    Ok(match id {
        WorkId::Pmid(p) => format!("(EXT_ID:{p} AND SRC:MED)"),
        WorkId::Pmcid(p) => format!("PMCID:{p}"),
        WorkId::Nbk(n) => format!("BOOK_ID:{n}"),
        WorkId::Doi(d) => format!("DOI:{}", lucene_quoted(d.as_str())),
        _ => {
            return Err(Error::Unsupported(
                "Europe PMC lookup of this identifier kind",
            ));
        }
    })
}

#[async_trait]
impl Provider for EuropePmc {
    fn id(&self) -> ProviderId {
        ID
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    async fn lookup(&self, ids: &[WorkId], _fields: FieldSet) -> Result<Response<Vec<Lookup>>> {
        let clauses = ids.iter().map(clause).collect::<Result<Vec<_>>>()?;
        let mut found = Vec::new();
        for chunk in clauses.chunks(MAX_BATCH) {
            // Room for clauses matching more than one record, so a requested
            // one isn't pushed to a second page and taken as not found.
            let page_size = (2 * chunk.len()).min(MAX_PAGE as usize);
            let params = [
                ("query", chunk.join(" OR ")),
                ("resultType", "core".to_owned()),
                ("format", "json".to_owned()),
                ("pageSize", page_size.to_string()),
            ];
            let (results, at) = self.search_raw(&params).await?;
            let records = results.result_list.result.iter();
            found.extend(records.filter_map(|v| or_skip(to_record(v, at))));
        }
        let lookups = ids
            .iter()
            .map(|id| Lookup {
                id: id.clone(),
                record: found.iter().find(|r| r.ids.contains(id)).cloned(),
            })
            .collect();
        Ok(Response::new(lookups))
    }

    async fn search(&self, query: &SearchQuery) -> Result<Response<Page>> {
        if query.mode != SearchMode::Keywords {
            return Err(Error::Unsupported("Europe PMC has no citation matcher"));
        }
        let tree = query
            .tree
            .as_ref()
            .map(|t| express(t, &self.capabilities))
            .transpose()
            .map_err(Error::UnsupportedQuery)?;
        let mut clauses = Vec::new();
        if !query.text.trim().is_empty() {
            // Words, never operators: an upper-case AND, OR or NOT in a
            // citation is searched for (#195).
            clauses.push(format!("({})", lucene_words(query.text.trim())));
        }
        for (key, value) in &query.extra {
            match key.as_str() {
                // Raw Europe PMC query syntax, ANDed with the rest.
                "query" => clauses.push(format!("({value})")),
                other => {
                    return Err(Error::BadRequest(format!(
                        "unknown Europe PMC parameter {other:?} (supported: query)"
                    )));
                }
            }
        }
        clauses.extend(query.years.map(|y| lucene_years("PUB_YEAR", y)));
        if let Some(oa) = query.open_access {
            clauses.push(format!("OPEN_ACCESS:{}", if oa { "y" } else { "n" }));
        }
        // Names as phrases ("Jumper J" also matches "Jumper JM"); a title's
        // words in any order.
        if let Some(author) = query.field(Filter::Author) {
            clauses.push(format!("AUTH:\"{}\"", escape_lucene(author)));
        }
        if let Some(title) = query.field(Filter::Title) {
            clauses.push(format!("TITLE:({})", lucene_words(title)));
        }
        if let Some(journal) = query.field(Filter::Container) {
            clauses.push(format!("JOURNAL:\"{}\"", escape_lucene(journal)));
        }
        // When Europe PMC first indexed the record (checked live
        // 2026-11-13).
        if let Some(since) = query.since {
            clauses.push(format!("FIRST_IDATE:[{since} TO *]"));
        }
        let cursor = query.page.cursor.as_ref().map_or("*", |c| c.0.as_str());
        let mut params = vec![
            ("query", lucene_and(tree, clauses)),
            ("resultType", "core".to_owned()),
            ("format", "json".to_owned()),
            ("pageSize", query.page.limit.clamp(1, MAX_PAGE).to_string()),
            ("cursorMark", cursor.to_owned()),
        ];
        // Relevance is the default; sorted results still page by cursor.
        match query.sort {
            Sort::Relevance => {}
            Sort::Newest => params.push(("sort", "P_PDATE_D desc".to_owned())),
            Sort::MostCited => params.push(("sort", "CITED desc".to_owned())),
            _ => return Err(Error::Unsupported("Europe PMC sort")),
        }
        let (results, at) = self.search_raw(&params).await?;
        let hits: Vec<Hit> = results
            .result_list
            .result
            .iter()
            .filter_map(|v| or_skip(to_record(v, at)))
            .map(|r| Hit::new(r, None))
            .collect();
        // The last page repeats its cursor; an empty page is also the end.
        let next = results
            .next_cursor_mark
            .filter(|next| !hits.is_empty() && next != cursor)
            .map(Cursor);
        Ok(Response::new(Page::new(hits, results.hit_count, next)))
    }

    fn express(&self, tree: &QueryNode) -> std::result::Result<(), Refusal> {
        express(tree, &self.capabilities).map(|_| ())
    }
}

/// The works [`study_kinds`] gives `kind` for. `PUB_TYPE` matches words
/// anywhere in a type, in any case (counted live 2026-12-27): "Review" is
/// also in `systematic-review` and "Scoping Review", but in "Book Review"
/// too, and "Trial" in "Randomized Controlled Trial" and "Clinical Trial,
/// Phase III", but in "Clinical Trial Protocol" too. No type has "Review"
/// in it for a quarter of the meta-analyses.
fn study_kind_clause(kind: StudyKind) -> Option<&'static str> {
    Some(match kind {
        StudyKind::Review => {
            "((PUB_TYPE:\"Review\" OR PUB_TYPE:\"Meta-Analysis\") AND \
             (NOT PUB_TYPE:\"Book Review\") AND (NOT PUB_TYPE:\"Product Review\"))"
        }
        StudyKind::SystematicReview => "PUB_TYPE:\"Systematic Review\"",
        StudyKind::MetaAnalysis => "PUB_TYPE:\"Meta-Analysis\"",
        StudyKind::Trial => "(PUB_TYPE:\"Trial\" AND (NOT PUB_TYPE:\"Clinical Trial Protocol\"))",
        StudyKind::RandomisedTrial => "PUB_TYPE:\"Randomized Controlled Trial\"",
        _ => return None,
    })
}

/// The kinds of review and trial a record's publication types say it is:
/// PubMed's ("Randomized Controlled Trial, Veterinary") and, for full
/// texts, JATS's (`review-article`), read as [`study_kind_clause`] finds
/// them.
fn study_kinds(types: &[String]) -> Vec<StudyKind> {
    let types: Vec<String> = types
        .iter()
        .map(|t| format!(" {} ", t.to_ascii_lowercase().replace(['-', ','], " ")))
        .collect();
    let has = |words: &str| types.iter().any(|t| t.contains(&format!(" {words} ")));
    let mut kinds = Vec::new();
    if has("meta analysis") {
        kinds.push(StudyKind::MetaAnalysis);
    }
    if has("systematic review") {
        kinds.push(StudyKind::SystematicReview);
    }
    if has("review") && !has("book review") && !has("product review") {
        kinds.push(StudyKind::Review);
    }
    if has("randomized controlled trial") {
        kinds.push(StudyKind::RandomisedTrial);
    }
    if has("trial") && !has("clinical trial protocol") {
        kinds.push(StudyKind::Trial);
    }
    StudyKind::with_broader(kinds)
}

/// A query tree in Europe PMC's syntax (Lucene, checked live 2026-11-13):
/// fields `TITLE`, `AUTH`, `JOURNAL`, `ABSTRACT` and `AUTHORID` (a bare
/// ORCID; the URL form finds nothing), `LANG` with MEDLINE's
/// three-letter codes (`ger`, not `deu`), `HAS_ABSTRACT:Y`, and retracted
/// works left out by PubMed's "Retracted Publication" type, which flags
/// the retracted works themselves (the notices are "Retraction of
/// Publication"). `NOT` works alone and nested. Identifiers are the
/// clauses lookups use: `DOI:"…"`, `(EXT_ID:… AND SRC:MED)` for a PMID,
/// `PMCID:PMC…` and `BOOK_ID:NBK…` (checked live 2026-11-14); its arXiv
/// preprints carry no DOI, so there is no finding them by arXiv id.
fn express(tree: &QueryNode, caps: &Capabilities) -> std::result::Result<String, Refusal> {
    const NAME: &str = "Europe PMC";
    check_supported(tree, caps, NAME)?;
    render_lucene(tree, &mut |leaf| match leaf {
        QueryNode::Term(t) => {
            let prefix = match t.field {
                TermField::Keywords => None,
                TermField::Title => Some("TITLE"),
                TermField::Author => Some("AUTH"),
                TermField::Container => Some("JOURNAL"),
                TermField::Abstract => Some("ABSTRACT"),
                TermField::Identifier => {
                    let id = t.work_id()?;
                    return clause(&id).map_err(|_| {
                        Refusal::new(
                            RefusalReason::IdentifierKind(id.kind()),
                            format!("{NAME} can't find works by {}", id.kind().name()),
                        )
                    });
                }
                TermField::AuthorId => {
                    return match aspero_core::AuthorId::parse(&t.value) {
                        Some(aspero_core::AuthorId::Orcid(orcid)) => {
                            Ok(format!("AUTHORID:\"{orcid}\""))
                        }
                        _ => Err(
                            format!("{NAME} finds authors by ORCID, not OpenAlex author ids")
                                .into(),
                        ),
                    };
                }
                _ => return Err(Refusal::field(NAME, t.field)),
            };
            Ok(lucene_term(prefix, &t.value, t.phrase))
        }
        QueryNode::Filter(f) => Ok(match f {
            FilterValue::Years(years) => lucene_years("PUB_YEAR", *years),
            FilterValue::OpenAccess(oa) => format!("OPEN_ACCESS:{}", if *oa { "y" } else { "n" }),
            FilterValue::NotRetracted => "(NOT PUB_TYPE:\"Retracted Publication\")".to_owned(),
            FilterValue::Language(code) => {
                let (medline, _) = aspero_core::query::language(code)
                    .ok_or_else(|| format!("{code:?} is not an ISO 639-1 language code"))?;
                format!("LANG:{medline}")
            }
            FilterValue::HasAbstract => "HAS_ABSTRACT:Y".to_owned(),
            FilterValue::StudyKind(kind) => study_kind_clause(*kind)
                .ok_or_else(|| {
                    Refusal::new(
                        RefusalReason::StudyKind(*kind),
                        format!("{NAME} can't find a {}", kind.label()),
                    )
                })?
                .to_owned(),
            _ => return Err(Refusal::node(NAME, leaf)),
        }),
        other => Err(Refusal::node(NAME, other)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publication_types_say_the_kinds_of_study() {
        use StudyKind::{MetaAnalysis, RandomisedTrial, Review, SystematicReview, Trial};
        let kinds = |types: &[&str]| {
            study_kinds(&types.iter().map(|t| (*t).to_owned()).collect::<Vec<_>>())
        };
        // As records list them (2026-12-27).
        assert_eq!(kinds(&["Journal Article"]), []);
        assert_eq!(kinds(&["Scoping Review", "Journal Article"]), [Review]);
        assert_eq!(kinds(&["review-article", "Journal Article"]), [Review]);
        assert_eq!(
            kinds(&["systematic-review", "Review"]),
            [SystematicReview, Review]
        );
        assert_eq!(
            kinds(&["Network Meta-Analysis", "Journal Article"]),
            [MetaAnalysis, Review]
        );
        assert_eq!(kinds(&["Clinical Trial, Phase III"]), [Trial]);
        assert_eq!(kinds(&["Equivalence Trial"]), [Trial]);
        assert_eq!(
            kinds(&["Randomized Controlled Trial, Veterinary"]),
            [RandomisedTrial, Trial]
        );
        // Neither a review of the literature nor a trial that reports.
        assert_eq!(kinds(&["Book Review", "book-review"]), []);
        assert_eq!(kinds(&["product-review"]), []);
        assert_eq!(kinds(&["Clinical Trial Protocol", "Journal Article"]), []);
    }

    fn print_date(info: serde_json::Value) -> Option<String> {
        let info: JournalInfo = serde_json::from_value(info).unwrap();
        info.print_date().map(|d| d.to_string())
    }

    #[test]
    fn an_issue_date_is_as_precise_as_given() {
        let date = |year: i16, month: i64, said: &str, padded: &str| {
            print_date(serde_json::json!({
                "yearOfPublication": year,
                "monthOfPublication": month,
                "dateOfPublication": said,
                "printPublicationDate": padded,
            }))
        };
        assert_eq!(date(2026, 9, "2026 Sep", "2026-09-01").unwrap(), "2026-09");
        assert_eq!(date(2026, 0, "2026 ", "2026-01-01").unwrap(), "2026");
        assert_eq!(
            date(2025, 0, "2025 Jan-Feb", "2025-01-01").unwrap(),
            "2025-01"
        );
        assert_eq!(
            date(2016, 0, "2016 Nov/Dec", "2016-11-01").unwrap(),
            "2016-11"
        );
        assert_eq!(
            date(2026, 0, "2026 Sept 15", "2026-09-01").unwrap(),
            "2026-09-15"
        );
        assert_eq!(
            date(2026, 0, "2026 Nov-Dec 01", "2026-11-01").unwrap(),
            "2026-11"
        );
        assert_eq!(
            date(2004, 0, "2004 Aug 16-23", "2004-08-01").unwrap(),
            "2004-08"
        );
        assert_eq!(date(2010, 0, "2010 Spring", "2010-01-01").unwrap(), "2010");
        assert_eq!(date(2007, 0, "2007-2008", "2007-01-01").unwrap(), "2007");
        // The padded date alone lends its year only.
        assert_eq!(
            print_date(serde_json::json!({"printPublicationDate": "2019-01-01"})).unwrap(),
            "2019"
        );
        assert_eq!(print_date(serde_json::json!({})), None);
    }

    #[test]
    fn a_work_only_online_has_no_print_date() {
        let record = |model: &str| -> WireRecord {
            serde_json::from_value(serde_json::json!({
                "pubModel": model,
                "journalInfo": {"yearOfPublication": 2019, "monthOfPublication": 3},
            }))
            .unwrap()
        };
        for model in [
            "Print",
            "Print-Electronic",
            "Electronic-Print",
            "Undetermined",
        ] {
            let date = record(model).print_date().map(|d| d.to_string());
            assert_eq!(date.as_deref(), Some("2019-03"), "{model}");
        }
        for model in ["Electronic", "Electronic-eCollection"] {
            assert_eq!(record(model).print_date(), None, "{model}");
        }
    }
}
