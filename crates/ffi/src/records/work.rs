//! Works as found: their authors, notices (retractions, corrections) and
//! open access, and back to the engine's work for writing out.

use std::time::SystemTime;

use aspero_core::SourceRecord;
use aspero_engine::Candidate as CoreCandidate;

use super::time;

#[derive(Debug, Clone, uniffi::Record)]
pub struct Author {
    pub name: String,
    /// The bare ORCID iD.
    pub orcid: Option<String>,
    /// The family name: as the provider gave it, or split from `name`
    /// ("van Gogh"). Absent for an organisation.
    pub family: Option<String>,
    /// The given names, where known.
    pub given: Option<String>,
    /// As Vancouver writes it: "Laan DV"; an organisation as `name`.
    pub short: String,
    /// The author's OpenAlex id, bare ("A5023888391"), where an OpenAlex
    /// record of the work gives it: for `SearchField.authorId`.
    #[uniffi(default = None)]
    pub openalex_id: Option<String>,
    /// Whether the name is a group's ("Open Science Collaboration",
    /// "National Institutes of Health"): written whole by its source and
    /// naming a body. `family` is then absent; it is absent too for a
    /// whole name that isn't known to be either ("WHO").
    #[uniffi(default = false)]
    pub is_group: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct Work {
    /// The provider the record came from.
    pub source: String,
    pub ids: Vec<String>,
    /// The work's one identifier, the same whichever identifier found it:
    /// for deduplicating.
    pub canonical_id: Option<String>,
    pub title: Option<String>,
    pub authors: Vec<Author>,
    /// `2015`, `2015-05` or `2015-05-27`.
    pub issued: Option<String>,
    pub year: Option<i16>,
    /// The CSL type: `article-journal`, `book`, ….
    pub work_type: Option<String>,
    /// Journal, proceedings or book title.
    pub container: Option<String>,
    pub volume: Option<String>,
    pub issue: Option<String>,
    pub page: Option<String>,
    pub publisher: Option<String>,
    pub url: Option<String>,
    pub abstract_text: Option<String>,
    /// Retractions, corrections and other notices about the work.
    pub notices: Vec<Notice>,
    /// When the work is itself a notice, the works it updates.
    pub notice_for: Vec<NoticeFor>,
    pub open_access: Option<OpenAccess>,
    /// Works citing this one, as the source counts them (counts differ
    /// between sources; a verified work merged from several shows
    /// OpenAlex's count when one has it, else the largest). DataCite counts
    /// only the citations it tracks, so gives none rather than 0.
    #[uniffi(default = None)]
    pub cited_by_count: Option<u64>,
    pub fetched_at: SystemTime,
    /// Everything known, as the JSON contract's full `work`.
    pub json: String,
    /// When the work was read at its `url`, ISO 8601: a web page's
    /// access date (`webPageWork`'s), exported and cited with it.
    #[uniffi(default = None)]
    pub accessed: Option<String>,
    /// The work's language, as a language tag (`en`, `en-GB`).
    #[uniffi(default = None)]
    pub language: Option<String>,
    /// When the work appeared in print, as its journal issue (`2017`,
    /// `2017-02` or `2017-02-15`): Crossref's, else Europe PMC's; none for
    /// a work published only online. Often later than `issued`, the
    /// earliest date (usually online first), and sometimes in the next
    /// year. Known only where Crossref's or Europe PMC's record was read:
    /// a full lookup reads both.
    #[uniffi(default = None)]
    pub issued_print: Option<String>,
    /// How many works it cites, as the source counts them (OpenAlex's or
    /// Crossref's count of its references). `nil` where no source says, or
    /// says 0: a work whose references weren't deposited reads the same as
    /// one citing nothing.
    #[uniffi(default = None)]
    pub references_count: Option<u64>,
    /// Which kinds of review or trial the source says it is, the most
    /// particular first, each with the broader ones it's one of: a
    /// meta-analysis has `metaAnalysis` and `review`. Empty where the
    /// source says nothing, not only for a work that's neither: most come
    /// from PubMed's indexers, weeks after a paper is out.
    #[uniffi(default = [])]
    pub study_kinds: Vec<StudyKind>,
    /// Whose `abstractText` is: the work's own `source`, or another that
    /// had one where it had none (`europepmc` for a work from `openalex`).
    /// `nil` without an abstract.
    #[uniffi(default = None)]
    pub abstract_source: Option<String>,
}

/// What kind of review or trial a work reports, beside its `workType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StudyKind {
    /// Pools the results of several studies. A review too.
    MetaAnalysis,
    /// A review too.
    SystematicReview,
    /// A review of the literature, of any kind: not of a book or a product.
    Review,
    /// A trial that gave its treatments at random. A trial too.
    RandomisedTrial,
    /// Reports a clinical trial, of any kind or phase; not a protocol.
    Trial,
}

impl StudyKind {
    pub(crate) fn from_core(kind: aspero_core::StudyKind) -> Option<Self> {
        use aspero_core::StudyKind as Core;
        Some(match kind {
            Core::MetaAnalysis => StudyKind::MetaAnalysis,
            Core::SystematicReview => StudyKind::SystematicReview,
            Core::Review => StudyKind::Review,
            Core::RandomisedTrial => StudyKind::RandomisedTrial,
            Core::Trial => StudyKind::Trial,
            _ => return None,
        })
    }
}

impl From<StudyKind> for aspero_core::StudyKind {
    fn from(kind: StudyKind) -> Self {
        match kind {
            StudyKind::MetaAnalysis => Self::MetaAnalysis,
            StudyKind::SystematicReview => Self::SystematicReview,
            StudyKind::Review => Self::Review,
            StudyKind::RandomisedTrial => Self::RandomisedTrial,
            StudyKind::Trial => Self::Trial,
        }
    }
}

impl Work {
    pub(crate) fn from_record(record: &SourceRecord) -> Self {
        let w = &record.work;
        Work {
            source: record.source.to_string(),
            ids: record.ids.iter().map(ToString::to_string).collect(),
            canonical_id: aspero_core::canonical(&record.ids).map(ToString::to_string),
            title: w.title.clone(),
            authors: w
                .authors
                .iter()
                .filter_map(|p| {
                    let parts = p.parts();
                    Some(Author {
                        name: p.display_name()?,
                        orcid: p.orcid.clone(),
                        family: parts.as_ref().map(|(f, _)| f.clone()),
                        given: parts.and_then(|(_, g)| g),
                        short: p.short()?,
                        openalex_id: p.openalex_id.clone(),
                        is_group: p.is_group(),
                    })
                })
                .collect(),
            issued: w.issued.map(|d| d.to_string()),
            year: w.issued.map(|d| d.year()),
            work_type: w.work_type.as_ref().map(|t| t.as_csl().to_owned()),
            container: w.container_title.clone(),
            volume: w.volume.clone(),
            issue: w.issue.clone(),
            page: w.page.clone(),
            publisher: w.publisher.clone(),
            url: w.url.clone(),
            abstract_text: w.abstract_text.clone(),
            notices: w.notices.iter().map(Notice::from).collect(),
            notice_for: w.notice_for.iter().map(NoticeFor::from).collect(),
            open_access: w.open_access.as_ref().map(OpenAccess::from),
            cited_by_count: w.cited_by_count,
            fetched_at: time(record.fetched_at),
            json: aspero_json::work(record, true).to_string(),
            accessed: w.accessed.map(|d| d.to_string()),
            language: w.language.clone(),
            issued_print: w.issued_print.map(|d| d.to_string()),
            references_count: w.references_count,
            study_kinds: w
                .study_kinds
                .iter()
                .filter_map(|k| StudyKind::from_core(*k))
                .collect(),
            abstract_source: w.abstract_text.as_ref().map(|_| {
                w.abstract_source
                    .clone()
                    .unwrap_or_else(|| record.source.to_string())
            }),
        }
    }

    /// Takes in the abstract found for it, in its `json` too: nothing else
    /// of the work changes, so one an app has stored stays as it was.
    pub(crate) fn fill_abstract(&mut self, found: &aspero_engine::Abstract) {
        let source = found.source.to_string();
        if self.abstract_text.as_ref() == Some(&found.text) && source == self.source {
            return;
        }
        if let Ok(serde_json::Value::Object(mut json)) = serde_json::from_str(&self.json) {
            json.insert("abstract".into(), found.text.clone().into());
            json.insert("abstract_source".into(), source.clone().into());
            self.json = serde_json::Value::Object(json).to_string();
        }
        self.abstract_text = Some(found.text.clone());
        self.abstract_source = Some(source);
    }

    /// Takes in the open access and identifiers found for it, in its
    /// `json` too: nothing else of the work changes.
    pub(crate) fn fill_open_access(&mut self, found: &aspero_engine::WorkOpenAccess) {
        let mut record = self.to_record();
        let same = record.work.open_access == found.open_access;
        if same && found.gained_ids.is_empty() {
            return;
        }
        record.ids.extend(found.gained_ids.iter().cloned());
        record.work.open_access.clone_from(&found.open_access);
        let filled = Work::from_record(&record);
        let full = serde_json::from_str(&filled.json);
        if let (Ok(serde_json::Value::Object(mut json)), Ok(serde_json::Value::Object(mut full))) =
            (serde_json::from_str(&self.json), full)
        {
            for key in ["ids", "canonical_id", "open_access"] {
                if let Some(value) = full.remove(key) {
                    json.insert(key.into(), value);
                }
            }
            self.json = serde_json::Value::Object(json).to_string();
        }
        self.ids = filled.ids;
        self.canonical_id = filled.canonical_id;
        self.open_access = filled.open_access;
    }

    /// A candidate's work, with every identifier and notice its merged
    /// records gave.
    pub(super) fn from_candidate(c: &CoreCandidate) -> Self {
        Work::from_record(&c.merged_record())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum NoticeKind {
    Retraction,
    Withdrawal,
    ExpressionOfConcern,
    Correction,
    /// A newer version or edition supersedes the work; the notice is the
    /// newer work.
    NewVersion,
    Other {
        name: String,
    },
}

impl From<&aspero_core::NoticeKind> for NoticeKind {
    fn from(kind: &aspero_core::NoticeKind) -> Self {
        match kind {
            aspero_core::NoticeKind::Retraction => NoticeKind::Retraction,
            aspero_core::NoticeKind::Withdrawal => NoticeKind::Withdrawal,
            aspero_core::NoticeKind::ExpressionOfConcern => NoticeKind::ExpressionOfConcern,
            aspero_core::NoticeKind::Correction => NoticeKind::Correction,
            aspero_core::NoticeKind::NewVersion => NoticeKind::NewVersion,
            other => NoticeKind::Other {
                name: other.as_str().to_owned(),
            },
        }
    }
}

/// An editorial notice about a work.
#[derive(Debug, Clone, uniffi::Record)]
pub struct Notice {
    pub kind: NoticeKind,
    /// The notice's own identifier (for a new version, the newer work's).
    pub notice: Option<String>,
    pub date: Option<String>,
    /// Who reported it: `retraction-watch`, `publisher`, `openalex`, ….
    pub source: Option<String>,
}

impl From<&aspero_core::Notice> for Notice {
    fn from(u: &aspero_core::Notice) -> Self {
        Notice {
            kind: (&u.kind).into(),
            notice: u.notice.as_ref().map(ToString::to_string),
            date: u.date.map(|d| d.to_string()),
            source: u.source.clone(),
        }
    }
}

/// A notice's link to the work it updates.
#[derive(Debug, Clone, uniffi::Record)]
pub struct NoticeFor {
    pub kind: NoticeKind,
    pub work: String,
    pub date: Option<String>,
}

impl From<&aspero_core::NoticeFor> for NoticeFor {
    fn from(u: &aspero_core::NoticeFor) -> Self {
        NoticeFor {
            kind: (&u.kind).into(),
            work: u.work.to_string(),
            date: u.date.map(|d| d.to_string()),
        }
    }
}

/// Whether, and where, a work can be read free and legally.
#[derive(Debug, Clone, uniffi::Record)]
pub struct OpenAccess {
    pub is_oa: bool,
    /// `gold`, `diamond`, `hybrid`, `bronze`, `green` or `closed`.
    pub status: Option<String>,
    pub pdf_url: Option<String>,
    pub url: Option<String>,
    pub license: Option<String>,
    /// What kind of copy this is: whether `pdf_url` can be fetched by a
    /// program, or the work is free to read in a browser only. Always set
    /// by aspero; optional only so records made in Swift needn't give it.
    #[uniffi(default = None)]
    pub free_copy: Option<FreeCopyKind>,
    /// Every free copy known, each once, the best (the one above) first,
    /// then in the order worth trying: published versions before accepted
    /// and submitted ones, and a PDF before a page. For when the best
    /// can't be had. From a search as from a lookup, 20 at most, by
    /// OpenAlex, Europe PMC and PMC: empty means none was listed, not
    /// that there's none. A work cached before 0.56 has none until it's
    /// fetched again.
    #[uniffi(default = [])]
    pub copies: Vec<OpenAccessCopy>,
    /// Who said so: `openalex`, `europepmc` or `pmc`, often not the work's
    /// own `source`.
    #[uniffi(default = None)]
    pub source: Option<String>,
}

/// One free copy of a work.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpenAccessCopy {
    /// Where it is, by name: a journal, or a repository ("PubMed
    /// Central").
    pub host: Option<String>,
    pub host_type: Option<HostType>,
    /// Its page. A copy has this, `pdfUrl` or both.
    pub url: Option<String>,
    pub pdf_url: Option<String>,
    pub license: Option<String>,
    /// `publishedVersion`, `acceptedVersion` or `submittedVersion`; the
    /// last also for many repository copies whose version isn't known.
    pub version: Option<String>,
    /// Who said so: `openalex`, `europepmc` or `pmc`.
    pub source: Option<String>,
    /// Whether a program can fetch its PDF, or it's to read in a browser.
    pub free_copy: FreeCopyKind,
}

/// Whose site a free copy is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HostType {
    /// Where the work was published: a journal's, a conference's or a
    /// book's.
    Publisher,
    /// An archive: a university's, PubMed Central, arXiv, ….
    Repository,
}

impl From<&aspero_core::OpenAccessCopy> for OpenAccessCopy {
    fn from(copy: &aspero_core::OpenAccessCopy) -> Self {
        OpenAccessCopy {
            host: copy.host.clone(),
            host_type: copy.host_type.and_then(|t| match t {
                aspero_core::HostType::Publisher => Some(HostType::Publisher),
                aspero_core::HostType::Repository => Some(HostType::Repository),
                _ => None,
            }),
            url: copy.url.clone(),
            pdf_url: copy.pdf_url.clone(),
            license: copy.license.clone(),
            version: copy.version.clone(),
            source: copy.source.clone(),
            free_copy: copy.free_copy().into(),
        }
    }
}

impl From<&OpenAccessCopy> for aspero_core::OpenAccessCopy {
    fn from(copy: &OpenAccessCopy) -> Self {
        let mut out = aspero_core::OpenAccessCopy::default();
        out.host.clone_from(&copy.host);
        out.host_type = copy.host_type.map(|t| match t {
            HostType::Publisher => aspero_core::HostType::Publisher,
            HostType::Repository => aspero_core::HostType::Repository,
        });
        out.url.clone_from(&copy.url);
        out.pdf_url.clone_from(&copy.pdf_url);
        out.license.clone_from(&copy.license);
        out.version.clone_from(&copy.version);
        out.source.clone_from(&copy.source);
        out
    }
}

impl From<&aspero_core::OpenAccess> for OpenAccess {
    fn from(oa: &aspero_core::OpenAccess) -> Self {
        OpenAccess {
            is_oa: oa.is_oa,
            status: oa.status.clone(),
            pdf_url: oa.pdf_url.clone(),
            url: oa.url.clone(),
            license: oa.license.clone(),
            free_copy: Some(oa.free_copy().into()),
            copies: oa.copies.iter().map(OpenAccessCopy::from).collect(),
            source: oa.source.clone(),
        }
    }
}

/// What kind of free copy is known (#204).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum FreeCopyKind {
    /// `pdfUrl` is a PDF not known to turn programs away.
    Pdf,
    /// Free to read, but only as a page, or through a PDF link that turns
    /// programs away (PubMed Central's and Europe PMC's): PMC's author
    /// manuscripts and articles outside its open-access subset.
    BrowserOnly,
    /// No free copy is known (`isOa` false). Not `none`, which Swift
    /// would confuse with an optional's.
    NoneKnown,
}

impl From<aspero_core::FreeCopyKind> for FreeCopyKind {
    fn from(kind: aspero_core::FreeCopyKind) -> Self {
        match kind {
            aspero_core::FreeCopyKind::Pdf => FreeCopyKind::Pdf,
            aspero_core::FreeCopyKind::BrowserOnly => FreeCopyKind::BrowserOnly,
            // Non-exhaustive: a kind added later is no fetchable copy.
            _ => FreeCopyKind::NoneKnown,
        }
    }
}

impl Work {
    /// The record the work came from, for comparing with a claim: read
    /// from its full `json` (every field), else from its fields here.
    /// Its open access is the work's own fields here, which an app may
    /// have changed (a `pdf_url` cleared), over the JSON's (#299).
    pub(crate) fn to_record(&self) -> SourceRecord {
        let full = serde_json::from_str(&self.json).ok();
        if let Some(mut record) = full.as_ref().and_then(super::record_from) {
            record.work.open_access = self.open_access_over(record.work.open_access.take());
            return record;
        }
        let (mut work, ids) = self.to_core();
        work.open_access = self.open_access_over(None);
        let source = aspero_core::ProviderId::parse(&self.source)
            .unwrap_or(aspero_core::ProviderId::from_static("app"));
        let raw = aspero_core::Raw {
            media_type: String::new(),
            body: String::new(),
        };
        let fetched =
            jiff::Timestamp::try_from(self.fetched_at).unwrap_or(jiff::Timestamp::UNIX_EPOCH);
        SourceRecord::new(source, ids, work, aspero_core::FieldSet::ALL, raw, fetched)
    }

    /// This work's open access fields over `known` (the full JSON's),
    /// which keeps the version they don't carry, and its source where they
    /// name none.
    fn open_access_over(
        &self,
        known: Option<aspero_core::OpenAccess>,
    ) -> Option<aspero_core::OpenAccess> {
        let here = self.open_access.as_ref()?;
        let mut oa = known.unwrap_or_default();
        oa.is_oa = here.is_oa;
        oa.status.clone_from(&here.status);
        oa.pdf_url.clone_from(&here.pdf_url);
        oa.url.clone_from(&here.url);
        oa.license.clone_from(&here.license);
        oa.copies = here.copies.iter().map(Into::into).collect();
        if here.source.is_some() {
            oa.source.clone_from(&here.source);
        }
        Some(oa)
    }

    /// The work and its identifiers as found, for writing out.
    pub(crate) fn to_core(&self) -> (aspero_core::Work, Vec<aspero_core::WorkId>) {
        let mut w = aspero_core::Work::default();
        w.title.clone_from(&self.title);
        // The full JSON keeps family and given names apart.
        let json: Option<serde_json::Value> = serde_json::from_str(&self.json).ok();
        w.authors = json
            .and_then(|j| serde_json::from_value(j.get("authors")?.clone()).ok())
            .unwrap_or_else(|| {
                self.authors
                    .iter()
                    .map(|a| {
                        let mut p = match &a.family {
                            Some(family) => {
                                let mut p = aspero_core::Person::default();
                                p.family = Some(family.clone());
                                p.given.clone_from(&a.given);
                                p.orcid.clone_from(&a.orcid);
                                p
                            }
                            None => aspero_core::Person::literal(&a.name),
                        };
                        p.openalex_id.clone_from(&a.openalex_id);
                        p
                    })
                    .collect()
            });
        w.issued = self
            .issued
            .as_deref()
            .and_then(|d| d.parse().ok())
            .or_else(|| self.year.map(aspero_core::PartialDate::from_year));
        w.work_type = self
            .work_type
            .as_deref()
            .map(aspero_core::WorkType::from_csl);
        w.container_title.clone_from(&self.container);
        w.volume.clone_from(&self.volume);
        w.issue.clone_from(&self.issue);
        w.page.clone_from(&self.page);
        w.publisher.clone_from(&self.publisher);
        w.url.clone_from(&self.url);
        w.accessed = self.accessed.as_deref().and_then(|d| d.parse().ok());
        w.language.clone_from(&self.language);
        w.issued_print = self.issued_print.as_deref().and_then(|d| d.parse().ok());
        w.study_kinds = self.study_kinds.iter().map(|k| (*k).into()).collect();
        let ids = self.ids.iter().filter_map(|id| id.parse().ok()).collect();
        (w, ids)
    }
}
