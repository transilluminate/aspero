//! The minimal, provider-neutral description of a scholarly work.
//!
//! Shaped after CSL-JSON so export and citation formatting stay cheap, but it
//! is not CSL-JSON itself: identifiers live on [`SourceRecord`](crate::SourceRecord),
//! and anything source-specific stays in the provider's raw response.
//!
//! Every field is optional, because no provider fills everything. The structs
//! are `#[non_exhaustive]`: build them from `Default` and assign fields, so
//! adding a field later is not a breaking change.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::id::is_digits;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Work {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// In byline order. Empty means "not provided", not "anonymous".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub authors: Vec<Person>,
    /// The earliest date the work appeared, usually online first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issued: Option<PartialDate>,
    /// When the work appeared in print, as its journal issue: Crossref's
    /// `published-print`, else Europe PMC's issue date. As precise as the
    /// source gives; often later than `issued`, even a year later.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issued_print: Option<PartialDate>,
    #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
    pub work_type: Option<WorkType>,
    /// Journal, proceedings or book title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, rename = "abstract", skip_serializing_if = "Option::is_none")]
    pub abstract_text: Option<String>,
    /// Landing page for the work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    /// As counted by the providing source; counts differ between sources.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cited_by_count: Option<u64>,
    /// How many works it cites, as the source counts them (OpenAlex's
    /// `referenced_works_count`, Crossref's `reference-count`). None where
    /// the source gives 0: a work whose references weren't deposited reads
    /// the same as one citing nothing, and those are rare.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub references_count: Option<u64>,
    /// Retractions, corrections and other editorial notices about the work.
    ///
    /// Stored as `updates`, its name before 0.35, so caches written by
    /// either read in both.
    #[serde(default, rename = "updates", skip_serializing_if = "Vec::is_empty")]
    pub notices: Vec<Notice>,
    /// When the work is itself a notice, the works it updates: what an
    /// erratum corrects or a retraction notice retracts.
    /// Stored as `update_to`, as `notices` is as `updates`.
    #[serde(default, rename = "update_to", skip_serializing_if = "Vec::is_empty")]
    pub notice_for: Vec<NoticeFor>,
    /// Whether, and where, the work can be read free and legally.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_access: Option<OpenAccess>,
    /// Years of other editions or versions of the same work, when the
    /// provider knows them (a book's later editions). A citation of any of
    /// them is a citation of this work.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_years: Vec<i16>,
    /// When the work was read at its `url`: a web page's access date, as
    /// the caller gives it (CSL `accessed`, BibTeX `urldate`, RIS `Y2`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accessed: Option<PartialDate>,
    /// The work's language, as a language tag (`en`, `en-GB`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// Which kinds of review or trial the source says it is, the most
    /// particular first, each with the broader ones it's one of
    /// ([`StudyKind::with_broader`]). Empty where the source says
    /// nothing, not only for a work that's neither: Europe PMC's are
    /// mostly PubMed's indexers', who come to a paper weeks after it's out.
    #[serde(
        default,
        deserialize_with = "known_study_kinds",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub study_kinds: Vec<StudyKind>,
}

/// The kinds this version knows: a later one's are passed over, not an
/// error that loses the work.
fn known_study_kinds<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<StudyKind>, D::Error> {
    let names = Vec::<String>::deserialize(d)?;
    Ok(names.iter().filter_map(|n| StudyKind::parse(n)).collect())
}

/// An editorial notice about a work: retraction, correction, expression of
/// concern, withdrawal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Notice {
    pub kind: NoticeKind,
    /// The notice's own identifier (usually a DOI), if known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<crate::id::WorkId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<PartialDate>,
    /// Who reported it: "retraction-watch", "publisher", "openalex", ….
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The date the source gives for the update (Crossref's `updated`,
    /// often the issue's), when the notice appeared earlier: `date` is then
    /// the earliest known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub deposited: Option<PartialDate>,
}

impl Notice {
    pub fn new(kind: NoticeKind) -> Self {
        Notice {
            kind,
            notice: None,
            date: None,
            source: None,
            deposited: None,
        }
    }
}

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
}

/// A notice's link to the work it updates (Crossref's `update-to`): the
/// other direction of an [`Notice`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct NoticeFor {
    pub kind: NoticeKind,
    /// The updated work.
    pub work: crate::id::WorkId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub date: Option<PartialDate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

impl NoticeFor {
    pub fn new(kind: NoticeKind, work: crate::id::WorkId) -> Self {
        NoticeFor {
            kind,
            work,
            date: None,
            source: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum NoticeKind {
    Retraction,
    Withdrawal,
    ExpressionOfConcern,
    Correction,
    /// A newer version or edition supersedes the work (Cochrane's
    /// `.pub7` after `.pub6`), or a preprint's published version; the
    /// update's `notice` is the newer work.
    NewVersion,
    Other(String),
}

impl NoticeKind {
    pub fn as_str(&self) -> &str {
        match self {
            NoticeKind::Retraction => "retraction",
            NoticeKind::Withdrawal => "withdrawal",
            NoticeKind::ExpressionOfConcern => "expression_of_concern",
            NoticeKind::Correction => "correction",
            NoticeKind::NewVersion => "new_version",
            NoticeKind::Other(s) => s,
        }
    }

    /// From Crossref/Retraction Watch type names (`retraction`,
    /// `expression_of_concern`, `erratum`, …); never fails.
    pub fn parse(s: &str) -> Self {
        match s.to_ascii_lowercase().replace('-', "_").as_str() {
            "retraction" | "partial_retraction" => NoticeKind::Retraction,
            "withdrawal" | "removal" => NoticeKind::Withdrawal,
            "expression_of_concern" => NoticeKind::ExpressionOfConcern,
            "correction" | "erratum" | "corrigendum" | "addendum" => NoticeKind::Correction,
            "new_version" | "new_edition" => NoticeKind::NewVersion,
            _ => NoticeKind::Other(s.to_owned()),
        }
    }

    /// Whether citing the work is unsafe: retracted or withdrawn.
    pub fn is_retraction(&self) -> bool {
        matches!(self, NoticeKind::Retraction | NoticeKind::Withdrawal)
    }
}

impl Serialize for NoticeKind {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for NoticeKind {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(NoticeKind::parse(&String::deserialize(d)?))
    }
}

impl Work {
    /// The first retraction or withdrawal notice, if any.
    pub fn retraction(&self) -> Option<&Notice> {
        self.notices.iter().find(|u| u.kind.is_retraction())
    }

    /// Types a work that is itself a notice (it has `notice_for`) as one:
    /// `retraction` for retractions and withdrawals, `erratum` for other
    /// notices, as OpenAlex names them. Registries type notices as plain
    /// articles. New versions are works in their own right and keep theirs.
    pub fn type_as_notice(&mut self) {
        let kinds = || self.notice_for.iter().map(|t| &t.kind);
        let name = if kinds().any(NoticeKind::is_retraction) {
            "retraction"
        } else if kinds().any(|k| *k != NoticeKind::NewVersion) {
            "erratum"
        } else {
            return;
        };
        self.work_type = Some(WorkType::Other(name.into()));
    }

    /// The newer version superseding this work, if one is known.
    pub fn newer_version(&self) -> Option<&crate::id::WorkId> {
        self.notices
            .iter()
            .filter(|u| u.kind == NoticeKind::NewVersion)
            .find_map(|u| u.notice.as_ref())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Person {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    /// A name that was not split into given/family, or an organisation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub literal: Option<String>,
    /// Bare ORCID iD, e.g. `0000-0002-1825-0097`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orcid: Option<String>,
    /// The author's OpenAlex id, bare: `A5023888391`. Only OpenAlex's
    /// records give it (and records of the same work merged with one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub openalex_id: Option<String>,
}

impl Person {
    pub fn new(given: impl Into<String>, family: impl Into<String>) -> Self {
        Person {
            given: Some(given.into()),
            family: Some(family.into()),
            ..Person::default()
        }
    }

    pub fn literal(name: impl Into<String>) -> Self {
        Person {
            literal: Some(name.into()),
            ..Person::default()
        }
    }

    /// Family and given names: as given, or split from a name written
    /// whole ("Vincent van Gogh" → "van Gogh", "Vincent"). `None` for an
    /// organisation, or a name that may be one ("WHO", "GBD 2019
    /// Collaborators").
    pub fn parts(&self) -> Option<(String, Option<String>)> {
        match (&self.family, &self.literal) {
            (Some(family), _) => Some((family.clone(), self.given.clone())),
            (None, Some(literal)) => split_literal(literal),
            (None, None) => None,
        }
    }

    /// The given names' initials: "Dong Vu" → "DV", "Jean-Pierre" → "JP",
    /// "T. D. N." → "TDN", and initials as Vancouver runs them together,
    /// "CW" → "CW" (two or three capitals).
    pub fn initials(&self) -> Option<String> {
        let (_, given) = self.parts()?;
        let run = |part: &str| {
            (2..=3).contains(&part.len()) && part.chars().all(|c| c.is_ascii_uppercase())
        };
        let initials: String = given?
            .split(|c: char| c.is_whitespace() || c == '-' || c == '.')
            .flat_map(|part| {
                let first = part.chars().find(|c| c.is_alphabetic());
                let all = run(part).then(|| part.chars().collect::<Vec<_>>());
                all.unwrap_or_else(|| first.into_iter().collect())
            })
            .flat_map(char::to_uppercase)
            .collect();
        (!initials.is_empty()).then_some(initials)
    }

    /// The name as Vancouver writes it: "Laan DV"; an organisation as
    /// written.
    pub fn short(&self) -> Option<String> {
        match self.parts() {
            Some((family, _)) => Some(match self.initials() {
                Some(initials) => format!("{family} {initials}"),
                None => family,
            }),
            None => self.display_name(),
        }
    }

    /// The name as BibTeX and RIS write it: "LeCun, Yann"; an organisation
    /// as written.
    pub fn inverted(&self) -> Option<String> {
        match self.parts() {
            Some((family, Some(given))) => Some(format!("{family}, {given}")),
            Some((family, None)) => Some(family),
            None => self.display_name(),
        }
    }

    /// Whether any part of the name has a letter, in any script: "J.",
    /// "Ng", "王伟" and "Иванов" do. A placeholder some sources list as an
    /// author doesn't: Crossref's and OpenAlex's "_ _" (given `_`, family
    /// `_`), "- -", "...", ":", a number, an ORCID iD given as a name; nor
    /// does Crossref's "&NA;" (not available), its letters an entity's.
    /// Providers drop such authors, and empty names, as they read them. Of
    /// the 198,330 records on the red-team tape (2026-11-29), 109 list a
    /// placeholder: 19 of OpenAlex's 93,355; 41 of Crossref's 40,466, 37
    /// of them "&NA;"; 49 of DataCite's 29,535 (Zenodo's "33", ORCID iDs);
    /// none of Europe PMC's 34,974 (two list empty names). 85 list nothing
    /// else.
    pub fn is_named(&self) -> bool {
        [&self.given, &self.family, &self.literal]
            .into_iter()
            .flatten()
            .any(|part| part.replace("&NA;", "").chars().any(char::is_alphabetic))
    }

    /// Whether the name is a group's: written whole, with no family or
    /// given name, and naming a body ("Open Science Collaboration",
    /// "National Institutes of Health", "GBD 2019 Collaborators"). Sources
    /// give a group whole (Crossref's `name`, Europe PMC's collective
    /// name, DataCite's organisational creator), and OpenAlex gives every
    /// name whole, so the words decide. A whole name without such a word
    /// ("WHO", "Anonymous") isn't known to be one: [`parts`](Self::parts)
    /// is `None` for both.
    pub fn is_group(&self) -> bool {
        self.family.is_none()
            && self.given.is_none()
            && self.literal.as_deref().is_some_and(|name| {
                name.split_whitespace().any(|w| {
                    let w = w
                        .trim_matches(|c: char| !c.is_alphanumeric())
                        .to_lowercase();
                    BODIES.contains(&w.as_str())
                })
            })
    }

    /// The best single-string name: "Given Family", or the literal.
    pub fn display_name(&self) -> Option<String> {
        match (&self.given, &self.family, &self.literal) {
            (Some(g), Some(f), _) => Some(format!("{g} {f}")),
            (None, Some(f), _) => Some(f.clone()),
            (_, _, Some(l)) => Some(l.clone()),
            (Some(g), None, None) => Some(g.clone()),
            (None, None, None) => None,
        }
    }
}

/// Lowercase words that join a family name: "van Gogh", "de la Cruz".
const PARTICLES: [&str; 14] = [
    "van", "von", "de", "der", "den", "da", "di", "du", "la", "le", "del", "dos", "ten", "ter",
];

/// Words that make a name an organisation's.
const BODIES: [&str; 55] = [
    "university",
    "institute",
    "institution",
    "group",
    "team",
    "organization",
    "organisation",
    "consortium",
    "committee",
    "association",
    "society",
    "collaboration",
    "network",
    "centre",
    "center",
    "foundation",
    "agency",
    "council",
    "department",
    "ministry",
    "office",
    "board",
    "federation",
    "alliance",
    "project",
    "initiative",
    "commission",
    "programme",
    "program",
    "inc",
    "ltd",
    "corporation",
    "company",
    "trust",
    "investigators",
    "study",
    "panel",
    "laboratory",
    "hospital",
    "college",
    "subcommittee",
    "taskforce",
    "workgroup",
    "secretariat",
    "trialists",
    "collaborators",
    "collaborative",
    "force",
    "bank",
    "service",
    "services",
    "authority",
    "unit",
    "health",
    "research",
];

/// Whether a (lowercase) word joins a family name: "van", "de".
pub(crate) fn is_particle(word: &str) -> bool {
    PARTICLES.contains(&word)
}

/// Whether a (lowercase) word makes a name an organisation's: "group",
/// "consortium", "collaboration".
pub(crate) fn is_body_word(word: &str) -> bool {
    BODIES.contains(&word)
}

/// A name written family name first, as DataCite's creators often are
/// ("Lubrano, Emanuele", "Carvalho, Schubert Ribeiro de"): its family and
/// given names. Not a name with a suffix or degree after the comma ("Smith,
/// Jr.", "Julio A., M.D. Ramirez"), nor initials before it.
pub(crate) fn inverted(literal: &str) -> Option<(&str, &str)> {
    let (family, given) = literal.split_once(',')?;
    let (family, given) = (family.trim(), given.trim());
    let named = !family.is_empty()
        && family.split_whitespace().count() <= 3
        && family
            .split_whitespace()
            .all(|w| !w.ends_with('.') && w.chars().filter(|c| c.is_alphabetic()).count() >= 2);
    let suffix = given.split_whitespace().any(|w| {
        matches!(
            w.trim_end_matches(['.', ','])
                .replace('.', "")
                .to_lowercase()
                .as_str(),
            "jr" | "sr" | "ii" | "iii" | "iv" | "md" | "phd" | "dr" | "prof" | "msc" | "mph"
        )
    });
    let whole = format!("{given} {family}");
    (named
        && !given.is_empty()
        && !given.contains(',')
        && !suffix
        && split_literal(&whole).is_some())
    .then_some((family, given))
}

/// Suffixes, degrees and honours written after a name, as written (case
/// matters: "MA" is a degree, "Ma" a family name), dots dropped.
const POST_NOMINALS: &[&str] = &[
    "Jr", "Sr", "II", "III", "IV", "PhD", "DPhil", "MD", "MB", "BS", "BCh", "ChB", "MBBS", "MBChB",
    "BM", "BSc", "MSc", "DSc", "MA", "BA", "MS", "MPH", "MBA", "RN", "DO", "PharmD", "EdD", "PsyD",
    "DDS", "DMD", "DVM", "JD", "LLB", "LLM", "FRS", "FRSE", "FRCP", "FRCS", "FRCPC", "FACP",
    "FACS", "FMedSci", "MRCP", "OBE", "CBE", "MBE", "Hon",
];

/// Post-nominals that are family names too ("Wei MA", printed in
/// capitals): taken as post-nominal only before another.
const NAMES_TOO: &[&str] = &["MA", "BA", "DO", "MS"];

/// A name without what follows it, as some records print one (`James M.
/// Ritter DPhil FRCP FBPharmacolS FMedSci`, `Arthur J. Atkinson Jr.`): the
/// words before its first suffix or degree, once a given name and a family
/// name stand before it. Everything after that word goes too, however
/// written (a fellowship's letters: `FBPharmacolS`).
pub(crate) fn without_post_nominals(literal: &str) -> &str {
    let words: Vec<(usize, &str)> = literal
        .split_whitespace()
        .map(|w| (w.as_ptr() as usize - literal.as_ptr() as usize, w))
        .collect();
    let bare = |w: &str| w.trim_end_matches([',', ';']).replace('.', "");
    let letters = |w: &str| w.chars().filter(|c| c.is_alphabetic()).count();
    let cut = (2..words.len()).find(|&i| {
        let w = bare(words[i].1);
        // After a family name, not an initial: "Julio A., M.D. Ramirez"
        // (Open Library's) has its family name after the degree.
        letters(words[i - 1].1) >= 2
            && POST_NOMINALS.contains(&w.as_str())
            && (!NAMES_TOO.contains(&w.as_str())
                || words
                    .get(i + 1)
                    .is_some_and(|(_, next)| POST_NOMINALS.contains(&bare(next).as_str())))
    });
    match cut {
        Some(i) => literal[..words[i].0].trim_end().trim_end_matches(','),
        None => literal,
    }
}

/// A personal name written whole ("Yann LeCun", "Vincent van Gogh"), as
/// family and given names; `None` for anything that may be an
/// organisation's.
fn split_literal(literal: &str) -> Option<(String, Option<String>)> {
    let literal = without_post_nominals(literal);
    if literal.contains(',') {
        return inverted(literal)
            .map(|(family, given)| (family.to_owned(), Some(given.to_owned())));
    }
    let words: Vec<&str> = literal.split_whitespace().collect();
    if let Some(split) = initials_last(&words) {
        return split;
    }
    let acronym = |w: &str| w.chars().count() > 2 && w.chars().all(|c| !c.is_lowercase());
    // A family name in capitals after given names written otherwise
    // ("Seok-Bae LEE", "A. H. LINSSEN"), as some sources print it; not
    // an acronym among other words ("NHS England", "WHO Europe").
    let capitals_last = |i: usize| {
        i + 1 == words.len() && words[..i].iter().all(|w| !acronym(w.trim_end_matches('.')))
    };
    let personal = (2..=5).contains(&words.len())
        && words.iter().enumerate().all(|(i, w)| {
            let lower = w.trim_end_matches(['.', ',']).to_lowercase();
            let capital = w.chars().next().is_some_and(char::is_uppercase);
            (capital || PARTICLES.contains(&lower.as_str()))
                && (!acronym(w) || capitals_last(i))
                && !BODIES.contains(&lower.as_str())
                && !w.chars().any(|c| c.is_ascii_digit())
        });
    if !personal {
        return None;
    }
    let mut start = words.len() - 1;
    while start > 1 && PARTICLES.contains(&words[start - 1]) {
        start -= 1;
    }
    // A family name of one letter is a name mangled upstream, not one to
    // cite by: OpenAlex lists a PASTIES trial author (Siobhan Creanor) as
    // "S. C. S" (A5004132779, seen 2026-11-14). It stays as written. Two
    // letters are a family name often enough (Li, Wu, Ng: "J. Li").
    if words[start..].join("").trim_matches('.').chars().count() == 1 {
        return None;
    }
    Some((words[start..].join(" "), Some(words[..start].join(" "))))
}

/// A name ending in initials, as OpenAlex prints some: "Seymour CW",
/// "Barbarini G" (Vancouver's order: the family name, then initials), and
/// "Glenn Hernández P" (given and family names, then a second family
/// name's initial). `None` when the last word isn't initials; else the
/// split, which is `None` where the rest isn't a name. Capitals with a
/// vowel stay a family name in capitals ("Wei MA", "Chao XUE"), as do
/// "NG" and a name of initials only ("S. C. S"). Of 557,057 OpenAlex
/// names on the red-team tape (2026-12-09), 239 end in two words like
/// "Seymour CW" and 243 like "Glenn Hernández P"; where Crossref's record
/// of the same work splits them, 20 of 21 of the latter have the middle
/// word as the family name.
#[allow(clippy::option_option)]
fn initials_last(words: &[&str]) -> Option<Option<(String, Option<String>)>> {
    let (last, rest) = words.split_last()?;
    let vowel = |c: char| "AEIOU".contains(c);
    let letters: Vec<char> = last.chars().collect();
    let initials = letters.iter().all(char::is_ascii_uppercase)
        && *last != "NG"
        && match letters.len() {
            1 => true,
            2 => !vowel(letters[1]),
            3 => !letters.iter().any(|&c| vowel(c)),
            _ => false,
        };
    let worded = |w: &&str| {
        w.chars().any(char::is_lowercase)
            && w.chars().filter(|c| c.is_alphabetic()).count() >= 2
            && !BODIES.contains(&w.to_lowercase().as_str())
    };
    if !initials || rest.is_empty() || !rest.first().is_some_and(worded) {
        return None;
    }
    Some(match rest {
        [family] => Some(((*family).to_owned(), Some((*last).to_owned()))),
        _ if letters.len() == 1 && rest.last().is_some_and(worded) => {
            split_literal(&rest.join(" "))
        }
        _ => None,
    })
}

/// Removes an "Abstract" heading that some sources leave at the start of
/// abstract text (JATS `<title>Abstract</title>`, kept as a word by
/// OpenAlex). Only a standalone heading: "Abstraction is…" is untouched.
pub fn tidy_abstract(text: &str) -> String {
    let text = text.trim();
    for heading in ["Abstract", "ABSTRACT"] {
        if let Some(rest) = text.strip_prefix(heading)
            && rest.starts_with(|c: char| c.is_whitespace() || matches!(c, ':' | '.' | '-' | '—'))
        {
            return rest
                .trim_start_matches(|c: char| {
                    c.is_whitespace() || matches!(c, ':' | '.' | '-' | '—')
                })
                .to_owned();
        }
    }
    text.to_owned()
}

/// A bare ORCID iD, as [`Person::orcid`] holds it, from one written bare
/// or as an `orcid.org` URL. `None` if nothing is left.
pub fn orcid(raw: &str) -> Option<String> {
    let bare = ["https://orcid.org/", "http://orcid.org/"]
        .iter()
        .find_map(|p| raw.strip_prefix(p))
        .unwrap_or(raw);
    (!bare.is_empty()).then(|| bare.to_owned())
}

/// Years a work could have been published in: a four-digit number in
/// text is read as a year only within these.
pub(crate) const PLAUSIBLE_YEARS: std::ops::RangeInclusive<i16> = 1600..=2100;

/// A date known to year, month or day precision. Serialises as `2017`,
/// `2017-06` or `2017-06-12`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PartialDate {
    year: i16,
    month: Option<u8>,
    day: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid date {0:?}: expected YYYY, YYYY-MM or YYYY-MM-DD")]
pub struct DateError(String);

impl PartialDate {
    pub fn from_year(year: i16) -> Self {
        PartialDate {
            year,
            month: None,
            day: None,
        }
    }

    /// `None` if the month or day is out of range for the calendar.
    pub fn new(year: i16, month: Option<u8>, day: Option<u8>) -> Option<Self> {
        match (month, day) {
            (None, Some(_)) => return None,
            (Some(m), None) if !(1..=12).contains(&m) => return None,
            (Some(m), Some(d)) => {
                jiff::civil::Date::new(year, i8::try_from(m).ok()?, i8::try_from(d).ok()?).ok()?;
            }
            _ => {}
        }
        Some(PartialDate { year, month, day })
    }

    pub fn year(&self) -> i16 {
        self.year
    }

    pub fn month(&self) -> Option<u8> {
        self.month
    }

    pub fn day(&self) -> Option<u8> {
        self.day
    }
}

impl FromStr for PartialDate {
    type Err = DateError;

    fn from_str(s: &str) -> Result<Self, DateError> {
        let err = || DateError(s.to_owned());
        let mut parts = s.trim().splitn(3, '-');
        // The next part, if it is `len` digits.
        let mut num = |len: usize| match parts.next() {
            None => Ok(None),
            Some(p) if p.len() == len && is_digits(p) => Ok(Some(p)),
            Some(_) => Err(err()),
        };
        let year = num(4)?.ok_or_else(err)?;
        let month = num(2)?;
        let day = num(2)?;
        // Four digits fit an `i16`, two a `u8`.
        let two = |d: &str| d.parse().expect("two digits");
        PartialDate::new(
            year.parse().expect("four digits"),
            month.map(two),
            day.map(two),
        )
        .ok_or_else(err)
    }
}

impl fmt::Display for PartialDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}", self.year)?;
        if let Some(m) = self.month {
            write!(f, "-{m:02}")?;
        }
        if let Some(d) = self.day {
            write!(f, "-{d:02}")?;
        }
        Ok(())
    }
}

/// Kind of work, as CSL types. Unknown upstream types are kept verbatim in
/// `Other` rather than dropped.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WorkType {
    JournalArticle,
    ConferencePaper,
    /// CSL `article`: preprints and other unreviewed articles.
    Preprint,
    Book,
    Chapter,
    Thesis,
    Report,
    Dataset,
    Software,
    Review,
    /// CSL `webpage`: a page cited as itself, not as a scholarly work (see
    /// [`crate::webpage::WebPage`]).
    WebPage,
    Other(String),
}

impl WorkType {
    /// The CSL type name.
    pub fn as_csl(&self) -> &str {
        match self {
            WorkType::JournalArticle => "article-journal",
            WorkType::ConferencePaper => "paper-conference",
            WorkType::Preprint => "article",
            WorkType::Book => "book",
            WorkType::Chapter => "chapter",
            WorkType::Thesis => "thesis",
            WorkType::Report => "report",
            WorkType::Dataset => "dataset",
            WorkType::Software => "software",
            WorkType::Review => "review",
            WorkType::WebPage => "webpage",
            WorkType::Other(s) => s,
        }
    }

    /// The type in words, for people: "journal article", "book chapter",
    /// "preprint". Other CSL types as named, without their hyphens.
    pub fn label(&self) -> String {
        let named = match self {
            WorkType::JournalArticle => "journal article",
            WorkType::ConferencePaper => "conference paper",
            WorkType::Preprint => "preprint",
            WorkType::Book => "book",
            WorkType::Chapter => "book chapter",
            WorkType::Thesis => "thesis",
            WorkType::Report => "report",
            WorkType::Dataset => "dataset",
            WorkType::Software => "software",
            WorkType::Review => "review",
            WorkType::WebPage => "web page",
            WorkType::Other(s) => match s.as_str() {
                "article-magazine" => "magazine article",
                "article-newspaper" => "newspaper article",
                "entry-dictionary" => "dictionary entry",
                "entry-encyclopedia" => "encyclopedia entry",
                "post-weblog" => "blog post",
                "retraction" => "retraction notice",
                "erratum" => "correction notice",
                other => return other.replace(['-', '_'], " "),
            },
        };
        named.to_owned()
    }

    /// Inverse of [`WorkType::as_csl`]; never fails.
    pub fn from_csl(s: &str) -> Self {
        match s {
            "article-journal" => WorkType::JournalArticle,
            "paper-conference" => WorkType::ConferencePaper,
            "article" => WorkType::Preprint,
            "book" => WorkType::Book,
            "chapter" => WorkType::Chapter,
            "thesis" => WorkType::Thesis,
            "report" => WorkType::Report,
            "dataset" => WorkType::Dataset,
            "software" => WorkType::Software,
            "review" => WorkType::Review,
            "webpage" => WorkType::WebPage,
            other => WorkType::Other(other.to_owned()),
        }
    }
}

/// What kind of review or trial a work reports, beside its [`WorkType`]: a
/// systematic review is a journal article too, or a preprint.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum StudyKind {
    /// Pools the results of several studies. A review too.
    MetaAnalysis,
    /// A review too.
    SystematicReview,
    /// A review of the literature, of any kind: not of a book or a product
    /// (CSL's `review`, [`WorkType::Review`]).
    Review,
    /// A trial that gave its treatments at random. A trial too.
    RandomisedTrial,
    /// Reports a clinical trial, of any kind or phase. A protocol, for a
    /// trial yet to report, isn't one.
    Trial,
}

impl StudyKind {
    /// Every kind, the more particular before the broader.
    pub const ALL: &[StudyKind] = &[
        StudyKind::MetaAnalysis,
        StudyKind::SystematicReview,
        StudyKind::Review,
        StudyKind::RandomisedTrial,
        StudyKind::Trial,
    ];

    /// As serialized: `meta_analysis`, `systematic_review`, ….
    pub fn as_str(self) -> &'static str {
        match self {
            StudyKind::MetaAnalysis => "meta_analysis",
            StudyKind::SystematicReview => "systematic_review",
            StudyKind::Review => "review",
            StudyKind::RandomisedTrial => "randomised_trial",
            StudyKind::Trial => "trial",
        }
    }

    /// In words, for people: "meta-analysis", "systematic review".
    pub fn label(self) -> &'static str {
        match self {
            StudyKind::MetaAnalysis => "meta-analysis",
            StudyKind::SystematicReview => "systematic review",
            StudyKind::Review => "review",
            StudyKind::RandomisedTrial => "randomised trial",
            StudyKind::Trial => "trial",
        }
    }

    /// A kind by its name ([`StudyKind::as_str`]) in any case, with spaces
    /// or hyphens, and `randomized` spelled either way.
    pub fn parse(name: &str) -> Option<Self> {
        let name = name
            .trim()
            .to_ascii_lowercase()
            .replace(['-', ' '], "_")
            .replace("randomized", "randomised");
        Self::ALL.iter().copied().find(|k| k.as_str() == name)
    }

    /// The broader kind it's one of.
    pub fn broader(self) -> Option<Self> {
        match self {
            StudyKind::MetaAnalysis | StudyKind::SystematicReview => Some(StudyKind::Review),
            StudyKind::RandomisedTrial => Some(StudyKind::Trial),
            StudyKind::Review | StudyKind::Trial => None,
        }
    }

    /// `kinds` as a work lists them: each once, with the broader ones, in
    /// [`StudyKind::ALL`]'s order.
    pub fn with_broader(kinds: impl IntoIterator<Item = Self>) -> Vec<Self> {
        let mut all: Vec<Self> = kinds
            .into_iter()
            .flat_map(|k| std::iter::once(k).chain(k.broader()))
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Of a work's `kinds`, those that say the most, for people: not
    /// "review" beside "systematic review".
    pub fn most_particular(kinds: &[Self]) -> Vec<Self> {
        let within = |k: Self| kinds.iter().any(|o| o.broader() == Some(k));
        kinds.iter().copied().filter(|&k| !within(k)).collect()
    }
}

impl Serialize for WorkType {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_csl())
    }
}

impl<'de> Deserialize<'de> for WorkType {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(WorkType::from_csl(&String::deserialize(d)?))
    }
}

impl Serialize for PartialDate {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for PartialDate {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        String::deserialize(d)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_are_stored_under_their_old_names() {
        // Caches are shared across versions: a work stored by this one
        // reads in one before the rename (#160), and the other way round.
        let mut w = Work::default();
        w.notices.push(Notice::new(NoticeKind::Retraction));
        let doi: crate::id::WorkId = "10.1234/x".parse().unwrap();
        w.notice_for
            .push(NoticeFor::new(NoticeKind::Correction, doi));
        let stored = serde_json::to_value(&w).unwrap();
        assert_eq!(stored["updates"][0]["kind"], "retraction");
        assert_eq!(stored["update_to"][0]["kind"], "correction");
        assert!(stored.get("notices").is_none());
        let read: Work = serde_json::from_value(stored).unwrap();
        assert_eq!(read, w);
    }

    #[test]
    fn names_split_and_shorten_as_vancouver_writes_them() {
        let short = |p: Person| p.short().unwrap();
        assert_eq!(short(Person::new("Dong V.", "Laan")), "Laan DV");
        assert_eq!(short(Person::new("Thi Diem Ngoc", "Vu")), "Vu TDN");
        assert_eq!(short(Person::new("Jean-Pierre", "Dupont")), "Dupont JP");
        assert_eq!(short(Person::literal("Yann LeCun")), "LeCun Y");
        assert_eq!(short(Person::literal("Vincent van Gogh")), "van Gogh V");
        assert_eq!(short(Person::literal("WHO")), "WHO");
        assert_eq!(
            short(Person::literal("GBD 2019 Collaborators")),
            "GBD 2019 Collaborators"
        );
        assert_eq!(
            Person::literal("Vincent van Gogh").parts(),
            Some(("van Gogh".into(), Some("Vincent".into())))
        );
        assert_eq!(Person::literal("World Health Organization").parts(), None);
        // Inverted (DataCite's creators), or the family name in capitals
        // (holdout-2 #407, #482).
        let parts = |name: &str| Person::literal(name).parts();
        assert_eq!(
            parts("Lubrano, Emanuele"),
            Some(("Lubrano".into(), Some("Emanuele".into())))
        );
        assert_eq!(
            parts("van der Berg, Anna"),
            Some(("van der Berg".into(), Some("Anna".into())))
        );
        assert_eq!(
            parts("Seok-Bae LEE"),
            Some(("LEE".into(), Some("Seok-Bae".into())))
        );
        assert_eq!(
            parts("A. H. LINSSEN"),
            Some(("LINSSEN".into(), Some("A. H.".into())))
        );
        assert_eq!(parts("NHS England"), None);
        assert_eq!(parts("Smith, Jr."), None);
        assert_eq!(parts("Consortium, The PROTECT"), None);
        // #69: OpenAlex title-cases "ATLS Subcommittee".
        for body in [
            "Atls Subcommittee",
            "Sepsis Taskforce",
            "CRASH Trialists",
            "Covid Collaborators",
            "Public Health England",
            "Cancer Research UK",
            "World Bank",
            "Health Canada",
            "Sepsis Task Force",
            "CovidSurg Collaborative",
            "Blood Transfusion Service",
            "Indian Health Services",
            "Patient Safety Authority",
            "Clinical Trials Unit",
        ] {
            assert_eq!(Person::literal(body).parts(), None, "{body}");
            assert_eq!(short(Person::literal(body)), body);
        }
    }

    /// #302: OpenAlex's names ending in initials, and groups.
    #[test]
    fn names_ending_in_initials_split_and_groups_are_known() {
        let parts = |name: &str| Person::literal(name).parts();
        let split = |f: &str, g: &str| Some((f.to_owned(), Some(g.to_owned())));
        assert_eq!(parts("Seymour CW"), split("Seymour", "CW"));
        assert_eq!(parts("Barbarini G"), split("Barbarini", "G"));
        assert_eq!(parts("Sadiq AM"), split("Sadiq", "AM"));
        assert_eq!(parts("Abramoff MDJ"), split("Abramoff", "MDJ"));
        assert_eq!(parts("Glenn Hernández P"), split("Hernández", "Glenn"));
        assert_eq!(parts("Joaquim Bellmunt B"), split("Bellmunt", "Joaquim"));
        assert_eq!(
            Person::literal("Seymour CW").short().as_deref(),
            Some("Seymour CW")
        );
        // A family name in capitals keeps its vowel, or is "NG".
        assert_eq!(parts("Wei MA"), split("MA", "Wei"));
        assert_eq!(parts("Chao XUE"), split("XUE", "Chao"));
        assert_eq!(parts("Wei LI"), split("LI", "Wei"));
        assert_eq!(parts("Hong NG"), split("NG", "Hong"));
        // Not a name before the initials.
        assert_eq!(parts("S. C. S"), None);
        assert_eq!(parts("Health CW"), None);
        assert_eq!(parts("Barbara Smith KM"), None);

        for group in [
            "Open Science Collaboration",
            "National Institutes of Health",
            "GBD 2019 Collaborators",
            "The PROTECT Consortium",
            "ATLAS Collaboration",
        ] {
            assert!(Person::literal(group).is_group(), "{group}");
        }
        for not in ["WHO", "Anonymous", "Yann LeCun", "Seymour CW"] {
            assert!(!Person::literal(not).is_group(), "{not}");
        }
        assert!(
            !Person::new("Research", "Health").is_group(),
            "split names are a person's"
        );
    }

    /// OpenAlex gives Siobhan Creanor, on one of the PASTIES trials, as
    /// "S. C. S": not family "S", but the name as written. Two-letter
    /// family names are real.
    #[test]
    fn a_one_letter_family_name_stays_as_written() {
        let mangled = Person::literal("S. C. S");
        assert_eq!(mangled.parts(), None);
        assert_eq!(mangled.short().as_deref(), Some("S. C. S"));
        assert_eq!(mangled.inverted().as_deref(), Some("S. C. S"));
        assert_eq!(
            Person::literal("J. Li").parts(),
            Some(("Li".into(), Some("J.".into())))
        );
        assert_eq!(Person::literal("Wei Wu").short().as_deref(), Some("Wu W"));
    }

    /// Open Library prints degrees and honours after names (wild-4 #322,
    /// #325): the family name is before them.
    #[test]
    fn suffixes_and_degrees_after_a_name_are_not_its_family_name() {
        let parts = |name: &str| Person::literal(name).parts();
        let family = |name: &str| parts(name).map(|(family, _)| family);
        assert_eq!(
            parts("James M. Ritter DPhil FRCP FBPharmacolS FMedSci"),
            Some(("Ritter".into(), Some("James M.".into())))
        );
        assert_eq!(
            family("Yoon Kong Loke MB  BS  MRCP  MD").as_deref(),
            Some("Loke")
        );
        assert_eq!(
            family("David MacEwan PhD  FRSB  FBPhS  SFHEA").as_deref(),
            Some("MacEwan")
        );
        assert_eq!(
            family("Arthur J. Atkinson  Jr.").as_deref(),
            Some("Atkinson")
        );
        assert_eq!(family("John Smith, M.D.").as_deref(), Some("Smith"));
        // A family name that is a degree's letters too, in capitals.
        assert_eq!(family("Wei Jun MA").as_deref(), Some("MA"));
        // Not after an initial: the family name may follow ("Julio A.,
        // M.D. Ramirez", holdout-1 #660), or a degree's letters be a name.
        assert_eq!(
            without_post_nominals("Julio A., M.D. Ramirez"),
            "Julio A., M.D. Ramirez"
        );
        assert_eq!(without_post_nominals("Smith Jr."), "Smith Jr.");
        assert_eq!(without_post_nominals("Ma Long"), "Ma Long");
    }

    #[test]
    fn names_invert_family_first() {
        let inverted = |p: Person| p.inverted();
        assert_eq!(
            inverted(Person::new("Ada", "Lovelace")).as_deref(),
            Some("Lovelace, Ada")
        );
        assert_eq!(
            inverted(Person::literal("Vincent van Gogh")).as_deref(),
            Some("van Gogh, Vincent")
        );
        let family_only = Person {
            family: Some("Plato".into()),
            ..Person::default()
        };
        assert_eq!(inverted(family_only).as_deref(), Some("Plato"));
        assert_eq!(
            inverted(Person::literal("World Health Organization")).as_deref(),
            Some("World Health Organization")
        );
        assert_eq!(inverted(Person::default()), None);
    }

    #[test]
    fn partial_dates_parse_validate_and_round_trip() {
        for s in ["2017", "2017-06", "2017-06-12", "2024-02-29"] {
            assert_eq!(s.parse::<PartialDate>().unwrap().to_string(), s);
        }
        for s in [
            "17",
            "2017-6",
            "2017-13",
            "2017-06-31",
            "2023-02-29",
            "2017--01",
            "x",
        ] {
            assert!(s.parse::<PartialDate>().is_err(), "{s:?}");
        }
        assert_eq!(PartialDate::new(2017, None, Some(3)), None);
    }

    #[test]
    fn work_type_keeps_unknown_values() {
        assert_eq!(
            WorkType::from_csl("article-journal"),
            WorkType::JournalArticle
        );
        let other = WorkType::from_csl("musical-score");
        assert_eq!(other.as_csl(), "musical-score");
    }

    #[test]
    fn study_kinds_come_with_the_broader_ones() {
        use StudyKind::{MetaAnalysis, RandomisedTrial, Review, SystematicReview, Trial};
        for (i, k) in StudyKind::ALL.iter().enumerate() {
            assert_eq!(*k as usize, i);
            assert_eq!(serde_json::to_value(k).unwrap(), k.as_str());
            assert_eq!(StudyKind::parse(k.as_str()), Some(*k));
            assert_eq!(StudyKind::parse(k.label()), Some(*k));
        }
        assert_eq!(StudyKind::ALL.len(), Trial as usize + 1);
        assert_eq!(
            StudyKind::parse(" Randomized-Trial "),
            Some(RandomisedTrial)
        );
        assert_eq!(StudyKind::parse("reviews"), None);

        let all = StudyKind::with_broader([Trial, SystematicReview, MetaAnalysis, Review]);
        assert_eq!(all, [MetaAnalysis, SystematicReview, Review, Trial]);
        assert_eq!(
            StudyKind::most_particular(&all),
            [MetaAnalysis, SystematicReview, Trial]
        );
        assert_eq!(StudyKind::most_particular(&[Review]), [Review]);
    }

    #[test]
    fn a_later_versions_study_kinds_are_passed_over() {
        let read = |json: &str| serde_json::from_str::<Work>(json).unwrap().study_kinds;
        assert_eq!(
            read(r#"{"study_kinds":["cohort_study","review"]}"#),
            [StudyKind::Review]
        );
        assert!(read("{}").is_empty());
    }

    #[test]
    fn work_types_read_as_words() {
        let label = |csl| WorkType::from_csl(csl).label();
        assert_eq!(label("article-journal"), "journal article");
        assert_eq!(label("chapter"), "book chapter");
        assert_eq!(label("article"), "preprint");
        assert_eq!(label("entry-encyclopedia"), "encyclopedia entry");
        assert_eq!(label("musical-score"), "musical score");
    }

    #[test]
    fn work_serialises_sparsely_with_csl_names() {
        let w = Work {
            title: Some("Attention Is All You Need".into()),
            issued: Some(PartialDate::from_year(2017)),
            issued_print: PartialDate::new(2017, Some(12), None),
            work_type: Some(WorkType::ConferencePaper),
            authors: vec![Person::new("Ashish", "Vaswani")],
            ..Work::default()
        };
        let json = serde_json::to_value(&w).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "title": "Attention Is All You Need",
                "authors": [{"given": "Ashish", "family": "Vaswani"}],
                "issued": "2017",
                "issued_print": "2017-12",
                "type": "paper-conference",
            })
        );
        assert_eq!(serde_json::from_value::<Work>(json).unwrap(), w);
        // Stored before 0.45, without a print date: it reads as none.
        let mut old = serde_json::to_value(&w).unwrap();
        old.as_object_mut().unwrap().remove("issued_print");
        let read: Work = serde_json::from_value(old).unwrap();
        assert_eq!(read.issued_print, None);
        assert_eq!(read.issued, w.issued);
    }

    #[test]
    fn tidy_abstract_drops_only_a_standalone_heading() {
        assert_eq!(
            tidy_abstract("Abstract Proteins are essential"),
            "Proteins are essential"
        );
        assert_eq!(tidy_abstract("ABSTRACT: We show"), "We show");
        assert_eq!(
            tidy_abstract("  Abstraction is useful"),
            "Abstraction is useful"
        );
        assert_eq!(tidy_abstract("We show"), "We show");
    }

    #[test]
    fn orcid_drops_the_url() {
        for raw in [
            "0000-0002-1825-0097",
            "https://orcid.org/0000-0002-1825-0097",
            "http://orcid.org/0000-0002-1825-0097",
        ] {
            assert_eq!(orcid(raw).as_deref(), Some("0000-0002-1825-0097"), "{raw}");
        }
        assert_eq!(orcid("https://orcid.org/"), None);
        assert_eq!(orcid(""), None);
    }

    #[test]
    fn person_display_name_prefers_split_names() {
        assert_eq!(
            Person::new("Ada", "Lovelace").display_name().unwrap(),
            "Ada Lovelace"
        );
        assert_eq!(Person::literal("CERN").display_name().unwrap(), "CERN");
        assert_eq!(Person::default().display_name(), None);
    }

    /// Crossref's and OpenAlex's last author of 10.1530/EC-18-0154 (2018),
    /// given `_` and family `_`, is no one; a name with a letter in any
    /// script is someone, initials included.
    #[test]
    fn a_name_without_a_letter_is_a_placeholder() {
        for placeholder in [
            Person::new("_", "_"),
            Person::literal("_ _"),
            Person::literal("- -"),
            Person::literal("... ..."),
            Person::literal(":"),
            Person::literal("0000-0002-1825-0097"),
            Person::literal("&NA;"),
            Person::literal("&NA; &NA;"),
            Person::literal(""),
            Person::default(),
        ] {
            assert!(!placeholder.is_named(), "{placeholder:?}");
        }
        for name in [
            Person::literal("J."),
            Person::new("J.", "_"),
            Person::literal("Ng"),
            Person::literal("NA"),
            Person::literal("王伟"),
            Person::new("Иван", "Иванов"),
            Person::literal("김민수"),
            Person::literal("محمد علي"),
            Person::literal("TREC Collaborative Group"),
            Person::literal("GBD 2019 Collaborators"),
        ] {
            assert!(name.is_named(), "{name:?}");
        }
    }
}
