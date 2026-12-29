//! OpenAlex JSON as received, and its mapping into aspero's model.
//!
//! Wire types are lenient: every field defaults, unknown fields are ignored
//! (the full response is kept in `Raw`), so upstream additions never break
//! decoding.

use std::collections::BTreeMap;

use aspero_core::csl::{null_default, plain_text};
use aspero_core::site::{doi_prefixes, has_prefix, site_of};
use aspero_core::{
    ArxivId, AuthorId, Doi, FieldSet, HostType, Notice, NoticeKind, OpenAccess, OpenAccessCopy,
    OpenAlexId, PartialDate, Person, Pmcid, Pmid, Raw, SourceRecord, StudyKind, Work, WorkId,
    WorkType, another_versions_copy, orcid, tidy_abstract,
};
use jiff::Timestamp;
use serde::Deserialize;

use crate::ID;

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireWork {
    id: Option<String>,
    doi: Option<String>,
    title: Option<String>,
    display_name: Option<String>,
    publication_year: Option<i16>,
    publication_date: Option<String>,
    #[serde(rename = "type")]
    work_type: Option<String>,
    #[serde(deserialize_with = "null_default")]
    ids: WireIds,
    #[serde(deserialize_with = "null_default")]
    authorships: Vec<WireAuthorship>,
    primary_location: Option<WireLocation>,
    #[serde(deserialize_with = "null_default")]
    locations: Vec<WireLocation>,
    #[serde(deserialize_with = "null_default")]
    biblio: WireBiblio,
    abstract_inverted_index: Option<BTreeMap<String, Vec<usize>>>,
    cited_by_count: Option<u64>,
    /// 0 for a work OpenAlex has no references for, as for one citing
    /// nothing ([`Self::references`]): read as unknown.
    referenced_works_count: Option<u64>,
    /// From Retraction Watch; OpenAlex gives no notice details.
    #[serde(deserialize_with = "null_default")]
    is_retracted: bool,
    /// Unpaywall's data.
    open_access: Option<WireOpenAccess>,
    best_oa_location: Option<WireLocation>,
    /// The works this one cites, as OpenAlex work URLs.
    #[serde(deserialize_with = "null_default")]
    referenced_works: Vec<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WireOpenAccess {
    #[serde(deserialize_with = "null_default")]
    is_oa: bool,
    oa_status: Option<String>,
    oa_url: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WireIds {
    openalex: Option<String>,
    doi: Option<String>,
    pmid: Option<String>,
    pmcid: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WireAuthorship {
    #[serde(deserialize_with = "null_default")]
    author: WireAuthor,
    raw_author_name: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WireAuthor {
    id: Option<String>,
    display_name: Option<String>,
    orcid: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WireLocation {
    #[serde(deserialize_with = "null_default")]
    is_oa: bool,
    landing_page_url: Option<String>,
    pdf_url: Option<String>,
    license: Option<String>,
    version: Option<String>,
    source: Option<WireSource>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WireSource {
    display_name: Option<String>,
    host_organization_name: Option<String>,
    #[serde(rename = "type")]
    source_type: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct WireBiblio {
    volume: Option<String>,
    issue: Option<String>,
    first_page: Option<String>,
    last_page: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireList {
    #[serde(deserialize_with = "null_default")]
    pub meta: WireMeta,
    /// Kept as raw values so each work's `Raw` is its own JSON object.
    #[serde(deserialize_with = "null_default")]
    pub results: Vec<serde_json::Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct WireMeta {
    pub count: Option<u64>,
    pub next_cursor: Option<String>,
}

/// Maps one OpenAlex work object into a [`SourceRecord`].
pub(crate) fn to_record(
    value: &serde_json::Value,
    raw: Raw,
    fetched_at: Timestamp,
) -> serde_json::Result<SourceRecord> {
    let w = WireWork::deserialize(value)?;
    Ok(
        SourceRecord::new(ID, w.ids(), w.work(), FieldSet::ALL, raw, fetched_at)
            .with_references(w.references()),
    )
}

impl WireWork {
    /// Every identifier OpenAlex asserts, OpenAlex ID first. Values that don't
    /// parse are skipped here; they remain in the raw record.
    fn ids(&self) -> Vec<WorkId> {
        let mut ids: Vec<WorkId> = Vec::new();
        let mut push = |id: WorkId| {
            if !ids.contains(&id) {
                ids.push(id);
            }
        };

        let openalex = self.ids.openalex.as_ref().or(self.id.as_ref());
        if let Some(id) = openalex.and_then(|s| s.parse::<OpenAlexId>().ok()) {
            push(id.into());
        }
        let doi = self.ids.doi.as_ref().or(self.doi.as_ref());
        if let Some(doi) = doi.and_then(|s| s.parse::<Doi>().ok()) {
            if let Some(arxiv) = doi.arxiv() {
                push(arxiv.into());
            }
            push(doi.into());
        }
        if let Some(id) = self.ids.pmid.as_ref().and_then(|s| s.parse::<Pmid>().ok()) {
            push(id.into());
        }
        if let Some(id) = self
            .ids
            .pmcid
            .as_ref()
            .and_then(|s| s.parse::<Pmcid>().ok())
        {
            push(id.into());
        }
        // arXiv versions of published works appear as arxiv.org locations.
        for url in self
            .locations
            .iter()
            .filter_map(|l| l.landing_page_url.as_ref())
        {
            if url.contains("arxiv.org/")
                && let Ok(id) = url.parse::<ArxivId>()
            {
                push(id.unversioned().into());
            }
        }
        ids
    }

    /// The works cited, or `None` when OpenAlex has none listed. OpenAlex
    /// gives the same empty `referenced_works` (and a
    /// `referenced_works_count` of 0) for works it has no reference data for
    /// (books, and works whose publisher deposited no references) as for
    /// works citing nothing, and no other field tells them apart (seen
    /// 2026-11: the DSM-5's record, indexed from Crossref, has none). Works
    /// citing nothing are rare, so an empty list reads as unknown.
    fn references(&self) -> Option<Vec<WorkId>> {
        let cited: Vec<WorkId> = self
            .referenced_works
            .iter()
            .filter_map(|url| url.parse::<OpenAlexId>().ok())
            .map(WorkId::from)
            .collect();
        (!cited.is_empty()).then_some(cited)
    }

    /// Where the work appeared: its primary location's source, unless
    /// that is a repository holding a copy of an article ("PubMed Central",
    /// "arXiv (Cornell University)"), which appeared in the journal another
    /// location names, if any.
    fn source(&self) -> Option<&WireSource> {
        let primary = self
            .primary_location
            .as_ref()
            .and_then(|l| l.source.as_ref());
        let is = |s: &WireSource, kind: &str| s.source_type.as_deref() == Some(kind);
        match primary {
            Some(s) if is(s, "repository") && self.work_type.as_deref().is_some_and(is_article) => {
                self.locations
                    .iter()
                    .filter_map(|l| l.source.as_ref())
                    .find(|s| is(s, "journal"))
            }
            _ => primary,
        }
    }

    fn work(&self) -> Work {
        let source = self.source();
        let mut work = Work::default();
        work.title = self
            .title
            .clone()
            .or_else(|| self.display_name.clone())
            .map(plain_text);
        work.authors = self
            .authorships
            .iter()
            .filter_map(WireAuthorship::person)
            .collect();
        work.issued = self
            .publication_date
            .as_deref()
            .and_then(|d| d.parse().ok())
            .or(self.publication_year.map(PartialDate::from_year));
        work.work_type = self
            .work_type
            .as_deref()
            .map(|t| work_type(t, source.and_then(|s| s.source_type.as_deref())));
        if self.work_type.as_deref() == Some("review") {
            work.study_kinds = vec![StudyKind::Review];
        }
        work.container_title = source.and_then(|s| s.display_name.clone()).map(plain_text);
        work.publisher = source.and_then(|s| s.host_organization_name.clone());
        work.volume.clone_from(&self.biblio.volume);
        work.issue.clone_from(&self.biblio.issue);
        work.page = match (&self.biblio.first_page, &self.biblio.last_page) {
            (Some(first), Some(last)) if first != last => Some(format!("{first}-{last}")),
            (Some(first), _) => Some(first.clone()),
            (None, last) => last.clone(),
        };
        work.abstract_text = self
            .abstract_inverted_index
            .as_ref()
            .and_then(rebuild_abstract)
            .map(|text| tidy_abstract(&text))
            .and_then(without_footer)
            .filter(|text| !scraped_page(text) && text.chars().count() <= LONGEST_ABSTRACT);
        work.url = self
            .primary_location
            .as_ref()
            .and_then(|l| l.landing_page_url.clone());
        work.cited_by_count = self.cited_by_count;
        work.references_count = self.referenced_works_count.filter(|&n| n > 0);
        work.open_access = self.open_access();
        if self.is_retracted {
            let mut retraction = Notice::new(NoticeKind::Retraction);
            retraction.source = Some("openalex".into());
            work.notices.push(retraction);
        }
        work
    }
}

impl WireWork {
    /// Unpaywall's data: its best free copy, unless that is another
    /// version's (a Cochrane review's `.pub4` offered for its `.pub5`,
    /// [`another_versions_copy`]), then the next free location that isn't.
    /// A location chosen so has its own status: `green` in a repository,
    /// else unknown. With no such location, the work isn't known to be
    /// free. Then every free location that isn't another version's, that
    /// one first, the publisher's under one name ([`Publisher`]).
    fn open_access(&self) -> Option<OpenAccess> {
        let oa = self.open_access.as_ref()?;
        let ids = self.ids();
        let theirs = |l: &WireLocation| {
            [&l.landing_page_url, &l.pdf_url]
                .into_iter()
                .flatten()
                .any(|u| another_versions_copy(u, &ids))
        };
        let mut status = oa.oa_status.clone();
        let best = match self.best_oa_location.as_ref().filter(|_| oa.is_oa) {
            Some(best) if theirs(best) => {
                let next = self.locations.iter().find(|l| l.is_oa && !theirs(l));
                let repository = next
                    .and_then(|l| l.source.as_ref())
                    .is_some_and(|s| s.source_type.as_deref() == Some("repository"));
                status = repository.then(|| "green".to_owned());
                next
            }
            best => best,
        };
        let mut out = OpenAccess::default();
        out.is_oa = oa.is_oa;
        out.status = status;
        out.pdf_url = best.and_then(|l| l.pdf_url.clone());
        out.url = best
            .and_then(|l| l.landing_page_url.clone())
            .or_else(|| oa.oa_url.clone().filter(|_| oa.is_oa));
        out.license = best.and_then(|l| l.license.clone());
        out.version = best.and_then(|l| l.version.clone());
        out.source = Some("openalex".into());
        if oa.is_oa {
            let free = self.locations.iter().filter(|l| l.is_oa);
            let free = best.into_iter().chain(free).filter(|l| !theirs(l));
            let journal = |l: &&WireLocation| l.host_type() == Some(HostType::Publisher);
            let own = self.locations.iter().filter(|l| !theirs(l)).filter(journal);
            let copies = Publisher::of(own.collect(), &ids).copies(free);
            // What an index's entry added to the best copy.
            if let Some(first) = copies.first().filter(|_| best.is_some()) {
                out.pdf_url = out.pdf_url.or_else(|| first.pdf_url.clone());
                out.license = out.license.or_else(|| first.license.clone());
                out.version.clone_from(&first.version);
            }
            out.add_copies(copies);
        }
        Some(out.without_other_versions(&ids))
    }
}

/// A work's publisher, by OpenAlex's locations of it: its journal's,
/// conference's or book's. Some of the repositories OpenAlex lists are
/// indexes (`RePEc`, LA Referencia, at times a university's archive), whose
/// entry is only a link to the publisher's site: the publisher's copy, not
/// another (#336).
struct Publisher<'a> {
    locations: Vec<&'a WireLocation>,
    /// The sites its locations are on, but for DOI links and the archives
    /// OpenAlex now and then gives a journal's location at.
    sites: Vec<String>,
    doi: Option<&'a Doi>,
}

/// Addresses that lead elsewhere, so are no one's site.
const RESOLVERS: &[&str] = &["doi.org", "dx.doi.org", "hdl.handle.net"];

/// Archives, never a publisher's site.
const ARCHIVES: &[&str] = &[
    "arxiv.org",
    "europepmc.org",
    "ncbi.nlm.nih.gov",
    "pmc.ncbi.nlm.nih.gov",
];

impl<'a> Publisher<'a> {
    fn of(locations: Vec<&'a WireLocation>, ids: &'a [WorkId]) -> Self {
        let sites = locations
            .iter()
            .flat_map(|l| [&l.landing_page_url, &l.pdf_url])
            .flatten()
            .filter_map(|u| site_of(u))
            .filter(|s| !RESOLVERS.contains(&s.as_str()) && !ARCHIVES.contains(&s.as_str()))
            .collect();
        let doi = ids.iter().find_map(|id| match id {
            WorkId::Doi(doi) => Some(doi),
            _ => None,
        });
        Publisher {
            locations,
            sites,
            doi,
        }
    }

    /// Whether `url` is the work's own DOI link.
    fn is_doi_link(&self, url: &str) -> bool {
        let resolver = site_of(url).is_some_and(|s| s == "doi.org" || s == "dx.doi.org");
        resolver && matches!(url.parse(), Ok(WorkId::Doi(d)) if Some(&d) == self.doi)
    }

    /// Whether `url` is on the publisher's site: one its locations are on,
    /// or one known to be of the publisher the work's DOI is.
    fn is_at(&self, url: &str) -> bool {
        site_of(url).is_some_and(|site| self.sites.contains(&site))
            || self
                .doi
                .is_some_and(|doi| has_prefix(doi, doi_prefixes(url)))
    }

    /// The free locations as copies, in order. A repository's entry whose
    /// every link is the publisher's is the publisher's copy, and fills
    /// what the publisher's own entry lacks (its PDF). One whose page is
    /// only the DOI's link, but whose PDF is its own, is that PDF.
    fn copies(&self, free: impl Iterator<Item = &'a WireLocation>) -> Vec<OpenAccessCopy> {
        let mut out: Vec<OpenAccessCopy> = Vec::new();
        // Where the publisher's copy is, and whether only an index told it.
        let mut known: Option<(usize, bool)> = None;
        for location in free {
            let mut copy = location.copy();
            let named = self
                .locations
                .first()
                .filter(|_| copy.host_type == Some(HostType::Repository));
            let Some(named) = named else {
                match known {
                    Some((at, true)) if copy.host_type == Some(HostType::Publisher) => {
                        let told = std::mem::replace(&mut out[at], copy);
                        fill(&mut out[at], told);
                        known = Some((at, false));
                    }
                    _ => {
                        if copy.host_type == Some(HostType::Publisher) && known.is_none() {
                            known = Some((out.len(), false));
                        }
                        out.push(copy);
                    }
                }
                continue;
            };
            let links = [&copy.url, &copy.pdf_url];
            let publishers = links
                .into_iter()
                .flatten()
                .all(|u| self.is_at(u) || self.is_doi_link(u));
            if publishers {
                let told = named.copy();
                copy.host = told.host;
                copy.host_type = told.host_type;
                copy.version = told.version;
                if let Some((at, _)) = known {
                    fill(&mut out[at], copy);
                } else {
                    known = Some((out.len(), true));
                    out.push(copy);
                }
            } else {
                if copy.pdf_url.is_some() && copy.url.as_ref().is_some_and(|u| self.is_doi_link(u))
                {
                    copy.url = None;
                }
                out.push(copy);
            }
        }
        out
    }
}

/// Gives `copy` what only `other`, of the same copy, says.
fn fill(copy: &mut OpenAccessCopy, other: OpenAccessCopy) {
    copy.url = copy.url.take().or(other.url);
    copy.pdf_url = copy.pdf_url.take().or(other.pdf_url);
    copy.license = copy.license.take().or(other.license);
    copy.version = copy.version.take().or(other.version);
}

impl WireLocation {
    fn host_type(&self) -> Option<HostType> {
        match self.source.as_ref()?.source_type.as_deref()? {
            "repository" => Some(HostType::Repository),
            "journal" | "conference" | "book series" | "ebook platform" => {
                Some(HostType::Publisher)
            }
            _ => None,
        }
    }

    fn copy(&self) -> OpenAccessCopy {
        let mut out = OpenAccessCopy::default();
        out.host = self.source.as_ref().and_then(|s| s.display_name.clone());
        out.host_type = self.host_type();
        out.url.clone_from(&self.landing_page_url);
        out.pdf_url.clone_from(&self.pdf_url);
        out.license.clone_from(&self.license);
        out.version.clone_from(&self.version);
        out.source = Some("openalex".into());
        out
    }
}

impl WireAuthorship {
    /// The author's display name, or the name as printed (`raw_author_name`)
    /// when there is none or the display name is cut short of it: OpenAlex
    /// shows the Société française d'anesthésie et de réanimation as
    /// "Société française d'anesthésie et" (W894996489, seen 2026-11-14).
    /// A display name without a letter is none: OpenAlex shows a
    /// placeholder Crossref lists ("_ _") as it is. Neither an "et al."
    /// standing for the rest nor a placeholder is an author
    /// ([`Person::is_named`]).
    fn person(&self) -> Option<Person> {
        let raw = self.raw_author_name.as_deref().map(str::trim);
        let named = |s: &str| s.chars().any(char::is_alphabetic);
        let name = match (self.author.display_name.as_deref().map(str::trim), raw) {
            (Some(shown), Some(raw)) if cut_short(shown, raw) => raw,
            (Some(shown), _) if named(shown) => shown,
            (_, raw) => raw?,
        };
        if is_et_al(name) {
            return None;
        }
        let mut person = Person::literal(name.to_owned());
        person.orcid = self.author.orcid.as_deref().and_then(orcid);
        person.openalex_id = match self.author.id.as_deref().and_then(AuthorId::parse) {
            Some(AuthorId::OpenAlex(id)) => Some(id),
            _ => None,
        };
        Some(person).filter(Person::is_named)
    }
}

/// Whether `shown`, an organisation's name (three words or more, not a
/// person's), is `raw` cut short: a shorter start of it, comparing letters
/// and digits only (quotes and spacing differ). People's names are left
/// alone: "Smith" starts "Smith, John" too.
fn cut_short(shown: &str, raw: &str) -> bool {
    let key = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let organisation =
        shown.split_whitespace().count() >= 3 && Person::literal(shown).parts().is_none();
    let (shown, raw) = (key(shown), key(raw));
    organisation && raw.len() > shown.len() && raw.starts_with(&shown)
}

/// "et al.", "et al", "et. al.": a list's tail, not a name.
fn is_et_al(name: &str) -> bool {
    let words: String = name
        .chars()
        .filter(|c| c.is_alphabetic())
        .flat_map(char::to_lowercase)
        .collect();
    words == "etal"
}

/// OpenAlex types to CSL. Conference papers have their own type
/// (`conference-paper`, seen 2026-11), but older records may still be an
/// `article` in a conference source. OpenAlex's `review` means a review
/// *article*, unlike CSL's `review` (a review of another work). An
/// `article` in a book series or an ebook is a chapter of a book.
fn work_type(openalex: &str, source_type: Option<&str>) -> WorkType {
    match (openalex, source_type) {
        ("conference-paper", _) | ("article", Some("conference")) => WorkType::ConferencePaper,
        ("article", Some("book series" | "ebook platform")) => WorkType::Chapter,
        (t, _) if is_article(t) => WorkType::JournalArticle,
        ("preprint", _) => WorkType::Preprint,
        ("book", _) => WorkType::Book,
        ("book-chapter", _) => WorkType::Chapter,
        ("dissertation", _) => WorkType::Thesis,
        ("report", _) => WorkType::Report,
        ("dataset", _) => WorkType::Dataset,
        (other, _) => WorkType::from_csl(other),
    }
}

/// OpenAlex types of journal articles.
fn is_article(openalex: &str) -> bool {
    matches!(openalex, "article" | "review" | "letter" | "editorial")
}

/// Whether an "abstract" is a publisher's landing page read as one, its
/// furniture and all (OpenAlex has some): Wiley's and the ACP journals'
/// "Search for more papers by this author" beside each author, Wiley's
/// header (the journal's name run into "Volume 154, Issue S1 p. 3-31"), a journal site's "Back to table of contents".
/// None of these is in an abstract; the work is better without one.
fn scraped_page(text: &str) -> bool {
    const FURNITURE: &[&str] = &[
        "Search for more papers by this author",
        "Back to table of contents Previous article Next article",
    ];
    if FURNITURE.iter().any(|f| text.contains(f)) {
        return true;
    }
    // A section's name run into its date and the title ("Letters16 March
    // 2020COVID-19 and the Risk …", "Quality ImprovementSeptember 1,
    // 2004Review: …"): the ACP journals' pages.
    if glued_date(text) {
        return true;
    }
    // "<journal>Volume 154, Issue S1 p. 3-31": the journal's name run into
    // its issue's, near the start.
    let head: String = text.chars().take(200).collect();
    head.find("Volume ").is_some_and(|at| {
        let glued = head[..at].ends_with(|c: char| c.is_alphabetic());
        let rest = &head[at + "Volume ".len()..];
        let number = rest
            .split(',')
            .next()
            .is_some_and(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()));
        glued && number && rest.contains(", Issue ") && rest.contains(" p. ")
    })
}

/// The longest text taken for an abstract, in characters. Longer is a full
/// text or a page OpenAlex indexed as one: of the tape's 64,533 whole
/// indexes (2026-11-27), the longest real abstracts are reviews' and
/// technology assessments' at 7,000 to 8,000 characters; the 86 over
/// 10,000 are articles' and editorials' opening sections, book lists and
/// pages, up to 29,309 ("New books Astronomy and astrophysics Section:
/// Choose Top of page…").
const LONGEST_ABSTRACT: usize = 10_000;

/// Shortest text before a page's footer that is still an abstract.
const ABSTRACT_BEFORE_FOOTER: usize = 100;

/// An abstract without the page footer OpenAlex ran into it ("… the
/// long-range order in the lattice.Received 18 September 1952DOI:https://
/// doi.org/10.1103/…©1952 American Physical Society"), `None` when too
/// little is left to be one ("A Reply to the Comment by Robert Alicki.").
fn without_footer(text: String) -> Option<String> {
    let Some(doi) = text
        .find("DOI:https://doi.org/")
        .filter(|_| text.contains('©'))
    else {
        return Some(text);
    };
    let start = text[..doi]
        .rfind("Received ")
        .filter(|at| doi - at < 30)
        .unwrap_or(doi);
    let kept = text[..start].trim();
    (kept.chars().count() >= ABSTRACT_BEFORE_FOOTER).then(|| kept.to_string())
}

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// Whether, in its first 60 characters, `text` has a date ("16 March 2020",
/// "September 1, 2004") with a letter run into it before and a capital
/// after: a page's heading, not a sentence.
fn glued_date(text: &str) -> bool {
    let head: String = text.chars().take(60).collect();
    let year_then_capital = |rest: &str| {
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        digits == 4 && rest[4..].starts_with(|c: char| c.is_uppercase())
    };
    MONTHS.iter().any(|month| {
        head.match_indices(month).any(|(at, _)| {
            let before = &head[..at];
            let after = &head[at + month.len()..];
            // "…Letters16 March 2020C…"
            let day_first = before
                .strip_suffix(' ')
                .map(|b| b.trim_end_matches(|c: char| c.is_ascii_digit()))
                .is_some_and(|b| {
                    b.len() + 1 < before.len()
                        && b.len() + 3 >= before.len()
                        && b.ends_with(|c: char| c.is_alphabetic())
                })
                && after.strip_prefix(' ').is_some_and(year_then_capital);
            // "…ImprovementSeptember 1, 2004R…"
            let month_first = before.ends_with(|c: char| c.is_lowercase())
                && after.strip_prefix(' ').is_some_and(|a| {
                    let day = a.chars().take_while(char::is_ascii_digit).count();
                    (1..=2).contains(&day)
                        && a[day..].strip_prefix(", ").is_some_and(year_then_capital)
                });
            day_first || month_first
        })
    })
}

/// OpenAlex ships abstracts as `{word: [positions]}`; put the words back in
/// order. `None` when a position has no word, or two: the index has lost
/// words, and the text would read on across them ("…was reported in of it
/// was not seen in any patient…", W2089383900, a guideline's full text
/// with 636 of its 4,588 positions empty). Of 64,975 indexes on the
/// red-team tape (2026-11-27), 442 have holes: some long full texts with
/// hundreds or thousands, and 125 with one, which still drops a word that
/// matters ("use of ▯ key systems", "on a ▯ dataset"). Without it another
/// provider's abstract can stand.
fn rebuild_abstract(index: &BTreeMap<String, Vec<usize>>) -> Option<String> {
    let mut positioned: Vec<(usize, &str)> = index
        .iter()
        .flat_map(|(word, positions)| positions.iter().map(move |&p| (p, word.as_str())))
        .collect();
    positioned.sort_unstable();
    let whole = positioned.iter().enumerate().all(|(i, &(p, _))| p == i);
    whole.then(|| {
        positioned
            .into_iter()
            .map(|(_, word)| word)
            .collect::<Vec<_>>()
            .join(" ")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn authorship(display: Option<&str>, raw: Option<&str>) -> Option<Person> {
        let wire = WireAuthorship {
            author: WireAuthor {
                id: None,
                display_name: display.map(str::to_owned),
                orcid: None,
            },
            raw_author_name: raw.map(str::to_owned),
        };
        wire.person()
    }

    fn name(p: Option<Person>) -> Option<String> {
        p.and_then(|p| p.display_name())
    }

    /// As OpenAlex gives W894996489 (2015), whose first author's display
    /// name stops at "et": the name as printed is used.
    #[test]
    fn a_name_cut_short_is_read_as_printed_and_et_al_is_no_author() {
        assert_eq!(
            name(authorship(
                Some("Société française d'anesthésie et"),
                Some("Société française d’anesthésie et de réanimation"),
            ))
            .as_deref(),
            Some("Société française d’anesthésie et de réanimation")
        );
        // People's display names stand.
        for (display, raw) in [
            ("Jason Edward Smith", "J. E. Smith"),
            ("Smith", "Smith, John"),
            ("S. C. S", "S. C. S"),
        ] {
            assert_eq!(
                name(authorship(Some(display), Some(raw))).as_deref(),
                Some(display)
            );
        }
        assert_eq!(
            name(authorship(None, Some("M. Rockett"))).as_deref(),
            Some("M. Rockett")
        );
        for tail in ["et al.", "et al", "Et. Al.", " et al "] {
            assert!(authorship(Some(tail), None).is_none(), "{tail}");
        }
        assert!(authorship(Some(" "), None).is_none());
    }

    /// OpenAlex's last author of 10.1530/EC-18-0154 (2018), shown as
    /// Crossref lists it: "_ _". A name as printed stands in for it.
    #[test]
    fn a_placeholder_is_no_author() {
        for placeholder in ["_ _", "- -", "...", ":"] {
            assert!(
                authorship(Some(placeholder), None).is_none(),
                "{placeholder}"
            );
            assert!(
                authorship(None, Some(placeholder)).is_none(),
                "{placeholder}"
            );
        }
        assert_eq!(
            name(authorship(Some("_ _"), Some("J. Smith"))).as_deref(),
            Some("J. Smith")
        );
        assert_eq!(name(authorship(Some("J."), None)).as_deref(), Some("J."));
        assert_eq!(
            name(authorship(Some("王伟"), None)).as_deref(),
            Some("王伟")
        );
    }

    /// W1949163494, minimised: OpenAlex's record of a Cochrane review's
    /// `.pub5` (2023), merging its versions, offers `.pub4`'s copy as the
    /// best; PMC's copy of `.pub5` is the next free location.
    fn croup(locations: &serde_json::Value) -> Work {
        let pub4 = "https://doi.org/10.1002/14651858.cd001955.pub4";
        let pdf4 =
            "https://www.cochranelibrary.com/cdsr/doi/10.1002/14651858.CD001955.pub4/pdf/full";
        let wire: WireWork = serde_json::from_value(serde_json::json!({
            "doi": "https://doi.org/10.1002/14651858.cd001955.pub5",
            "ids": {"pmcid": "https://www.ncbi.nlm.nih.gov/pmc/articles/9831289"},
            "open_access": {"is_oa": true, "oa_status": "bronze", "oa_url": pdf4},
            "best_oa_location": {"is_oa": true, "landing_page_url": pub4, "pdf_url": pdf4},
            "locations": locations,
        }))
        .unwrap();
        wire.work()
    }

    #[test]
    fn another_versions_free_copy_gives_way_to_the_next() {
        let pmc = serde_json::json!([
            {"is_oa": false, "landing_page_url": "https://doi.org/10.1002/14651858.cd001955.pub5"},
            {"is_oa": true, "landing_page_url": "https://doi.org/10.1002/14651858.cd001955.pub4"},
            {"is_oa": true,
             "landing_page_url": "https://www.ncbi.nlm.nih.gov/pmc/articles/9831289",
             "pdf_url": "https://pmc.ncbi.nlm.nih.gov/articles/PMC9831289/pdf/CD001955.pdf",
             "version": "publishedVersion",
             "source": {"display_name": "PubMed Central", "type": "repository"}},
        ]);
        let oa = croup(&pmc).open_access.unwrap();
        assert!(oa.is_oa);
        assert_eq!(
            oa.url.as_deref(),
            Some("https://www.ncbi.nlm.nih.gov/pmc/articles/9831289")
        );
        assert_eq!(
            oa.pdf_url.as_deref(),
            Some("https://pmc.ncbi.nlm.nih.gov/articles/PMC9831289/pdf/CD001955.pdf")
        );
        assert_eq!(oa.status.as_deref(), Some("green"));
        assert_eq!(oa.free_copy(), aspero_core::FreeCopyKind::BrowserOnly);
        let [copy] = oa.copies.as_slice() else {
            panic!("{:?}", oa.copies)
        };
        assert_eq!(copy.host.as_deref(), Some("PubMed Central"));
        assert_eq!(copy.host_type, Some(HostType::Repository));
        assert_eq!((&copy.url, &copy.pdf_url), (&oa.url, &oa.pdf_url));
        // With no copy of its own, the work isn't known to be free.
        let oa = croup(&serde_json::json!([])).open_access.unwrap();
        assert!(!oa.is_oa);
        assert_eq!((oa.url, oa.pdf_url, oa.status), (None, None, None));
        assert!(oa.copies.is_empty());
    }

    /// A journal's article (10.1371/journal.pmed.0020124) with these
    /// locations, all free, the first the best.
    fn plos(locations: &serde_json::Value) -> OpenAccess {
        let wire: WireWork = serde_json::from_value(serde_json::json!({
            "doi": "https://doi.org/10.1371/journal.pmed.0020124",
            "open_access": {"is_oa": true, "oa_status": "gold"},
            "best_oa_location": locations[0],
            "locations": locations,
        }))
        .unwrap();
        wire.work().open_access.unwrap()
    }

    const PLOS_DOI: &str = "https://doi.org/10.1371/journal.pmed.0020124";
    const PLOS_PAGE: &str =
        "https://journals.plos.org/plosmedicine/article?id=10.1371/journal.pmed.0020124";
    const PLOS_PDF: &str = "https://journals.plos.org/plosmedicine/article/file?id=10.1371/journal.pmed.0020124&type=printable";

    /// An index's entry is only links to the publisher's site (#336).
    #[test]
    fn an_indexes_links_to_the_publisher_are_the_publishers_copy() {
        let journal = serde_json::json!({"is_oa": true, "landing_page_url": PLOS_DOI,
            "license": "cc-by", "version": "publishedVersion",
            "source": {"display_name": "PLoS Medicine", "type": "journal"}});
        let repec = serde_json::json!({"is_oa": true, "landing_page_url": PLOS_PAGE,
            "pdf_url": PLOS_PDF, "version": "submittedVersion",
            "source": {"display_name": "RePEc", "type": "repository"}});
        let archive = serde_json::json!({"is_oa": true, "landing_page_url": PLOS_DOI,
            "pdf_url": "https://olympias.lib.uoi.gr/1.pdf", "version": "submittedVersion",
            "source": {"display_name": "University of Ioannina", "type": "repository"}});

        for order in [[&journal, &repec, &archive], [&repec, &archive, &journal]] {
            let oa = plos(&serde_json::json!(order));
            let [publisher, other] = oa.copies.as_slice() else {
                panic!("{:?}", oa.copies)
            };
            assert_eq!(publisher.host.as_deref(), Some("PLoS Medicine"));
            assert_eq!(publisher.host_type, Some(HostType::Publisher));
            assert_eq!(publisher.version.as_deref(), Some("publishedVersion"));
            assert_eq!(publisher.license.as_deref(), Some("cc-by"));
            assert_eq!(publisher.pdf_url.as_deref(), Some(PLOS_PDF));
            // The best copy has the PDF too.
            assert_eq!(oa.pdf_url.as_deref(), Some(PLOS_PDF));
            assert_eq!(oa.version.as_deref(), Some("publishedVersion"));
            assert_eq!(oa.free_copy(), aspero_core::FreeCopyKind::Pdf);
            // The archive's own PDF, though its page is the DOI's.
            assert_eq!(other.host.as_deref(), Some("University of Ioannina"));
            assert_eq!(other.url, None);
        }
    }

    /// A copy elsewhere stays the repository's: another site of the same
    /// university, a work with no publisher, an archive OpenAlex took for
    /// the journal's site.
    #[test]
    fn a_repositorys_own_copy_stays_its_own() {
        let at = |url: &str, name: &str, kind: &str| {
            serde_json::json!({"is_oa": true, "landing_page_url": url,
                "source": {"display_name": name, "type": kind}})
        };
        for (journal, repository) in [
            (
                "https://journal.city.ac.uk/1",
                "https://eprints.city.ac.uk/1",
            ),
            (
                "https://europepmc.org/articles/PMC1",
                "https://europepmc.org/articles/PMC12",
            ),
        ] {
            let oa = plos(&serde_json::json!([
                at(journal, "A Journal", "journal"),
                at(repository, "An Archive", "repository"),
            ]));
            assert_eq!(oa.copies.len(), 2, "{:?}", oa.copies);
            assert_eq!(oa.copies[1].host.as_deref(), Some("An Archive"));
        }
        let oa = plos(&serde_json::json!([at(PLOS_DOI, "Zenodo", "repository")]));
        assert_eq!(oa.copies[0].host.as_deref(), Some("Zenodo"));
        assert_eq!(oa.copies[0].host_type, Some(HostType::Repository));
    }

    /// An article whose primary location is a repository holding a copy.
    fn in_repository(locations: &[(&str, &str)]) -> Work {
        let location = |(kind, name): &(&str, &str)| serde_json::json!({ "source": { "display_name": name, "type": kind } });
        let wire: WireWork = serde_json::from_value(serde_json::json!({
            "type": "article",
            "primary_location": location(&locations[0]),
            "locations": locations.iter().map(location).collect::<Vec<_>>(),
        }))
        .unwrap();
        wire.work()
    }

    #[test]
    fn a_repository_holding_a_copy_is_not_the_journal() {
        let w = in_repository(&[
            ("repository", "PubMed Central"),
            ("journal", "New England Journal of Medicine"),
        ]);
        assert_eq!(w.work_type, Some(WorkType::JournalArticle));
        assert_eq!(
            w.container_title.as_deref(),
            Some("New England Journal of Medicine")
        );
        let w = in_repository(&[("repository", "arXiv (Cornell University)")]);
        assert_eq!(w.work_type, Some(WorkType::JournalArticle));
        assert_eq!(w.container_title, None);
    }

    #[test]
    fn a_landing_page_read_as_an_abstract_is_none() {
        let wiley = "International Journal of Gynecology & ObstetricsVolume 154, Issue S1 \
            p. 3-31 SUPPLEMENT ARTICLEOpen Access A literature review and best practice \
            advice … Liona C. Poon, Corresponding Author Liona C. Poon";
        assert!(scraped_page(wiley));
        let acp = "Letters11 November 2020Sixty-Day Outcomes Among Patients Hospitalized \
            With COVID-19FREEVineet Chopra, MD, MScSearch for more papers by this author";
        assert!(scraped_page(acp));
        assert!(scraped_page(
            "Quality ImprovementSeptember 1, 2004Review: Individualized written action plans"
        ));
        assert_eq!(
            without_footer(
                "Received 6 December 2005DOI:https://doi.org/10.1103/PhysRevLett.96.039901\
                 ©2006 American Physical Society"
                    .into()
            ),
            None
        );
        let ising = "The spontaneous magnetization of a two-dimensional Ising model is \
            calculated exactly. The result also gives the long-range order in the lattice.";
        assert_eq!(
            without_footer(format!(
                "{ising}Received 18 September 1952DOI:https://doi.org/10.1103/PhysRev.85.808\
                 ©1952 American Physical Society"
            ))
            .as_deref(),
            Some(ising)
        );
        for real in [
            "On 16 March 2020 the WHO declared a pandemic. We studied 400 patients.",
            "Between September 1, 2004 and May 2005, we enrolled 120 adults.",
            "BACKGROUND: Coronary heart disease is the leading cause of mortality worldwide.",
            "We report outcomes (Volume 3, Issue 2 p. 4 of the registry) for 2,000 patients.",
            "Journal Article Future Directions in the Sociology of Religion Get access \
             Social Forces, Volume 86, Issue 4, June 2008",
        ] {
            assert!(!scraped_page(real), "{real}");
        }
    }

    #[test]
    fn rebuilds_inverted_abstracts() {
        let index = BTreeMap::from([
            ("is".to_owned(), vec![1]),
            ("Attention".to_owned(), vec![0]),
            ("all".to_owned(), vec![2]),
            ("you".to_owned(), vec![3, 5]),
            ("need".to_owned(), vec![4]),
        ]);
        assert_eq!(
            rebuild_abstract(&index).as_deref(),
            Some("Attention is all you need you")
        );
    }

    #[test]
    fn an_index_with_holes_is_no_abstract() {
        let index = |pairs: &[(&str, &[usize])]| -> BTreeMap<String, Vec<usize>> {
            pairs
                .iter()
                .map(|(word, at)| ((*word).to_owned(), at.to_vec()))
                .collect()
        };
        // W2089383900's: "…was reported in [25%] of [patients]; it was not
        // seen…", two words gone.
        let holed = index(&[
            ("was", &[0]),
            ("reported", &[1]),
            ("in", &[2]),
            ("of", &[4]),
            ("it", &[6]),
            ("seen", &[7]),
        ]);
        assert_eq!(rebuild_abstract(&holed), None);
        // One word gone is still a hole: "use of [public] key systems".
        let one = index(&[
            ("use", &[0]),
            ("of", &[1]),
            ("key", &[3]),
            ("systems", &[4]),
        ]);
        assert_eq!(rebuild_abstract(&one), None);
        // Nothing at the start.
        assert_eq!(rebuild_abstract(&index(&[("late", &[1])])), None);
        // Two words at one place.
        let doubled = index(&[("a", &[0]), ("b", &[0]), ("c", &[1])]);
        assert_eq!(rebuild_abstract(&doubled), None);
        assert_eq!(rebuild_abstract(&BTreeMap::new()).as_deref(), Some(""));
    }

    #[test]
    fn a_full_text_indexed_as_an_abstract_is_none() {
        let abstract_of = |words: usize| {
            let index: BTreeMap<String, Vec<usize>> =
                (0..words).map(|i| (format!("w{i:05}"), vec![i])).collect();
            let wire: WireWork = serde_json::from_value(serde_json::json!({
                "type": "article",
                "abstract_inverted_index": index,
            }))
            .unwrap();
            wire.work().abstract_text
        };
        // 1,428 six-letter words and their spaces: 9,995 characters.
        assert!(abstract_of(1_428).is_some_and(|a| a.len() == 9_995));
        assert_eq!(abstract_of(1_430), None);
    }

    #[test]
    fn maps_types_with_source_context() {
        assert_eq!(
            work_type("article", Some("conference")),
            WorkType::ConferencePaper
        );
        assert_eq!(
            work_type("conference-paper", Some("conference")),
            WorkType::ConferencePaper
        );
        assert_eq!(
            work_type("article", Some("journal")),
            WorkType::JournalArticle
        );
        assert_eq!(work_type("review", None), WorkType::JournalArticle);
        // An article in a book series or an ebook is a chapter of a book.
        for source in ["book series", "ebook platform"] {
            assert_eq!(work_type("article", Some(source)), WorkType::Chapter);
        }
        assert_eq!(
            work_type("paratext", None),
            WorkType::Other("paratext".into())
        );
    }
}
