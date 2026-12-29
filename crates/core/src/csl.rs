//! CSL-JSON items, as served by doi.org content negotiation and Crossref's
//! REST API, and used for citation export/import.
//!
//! Reading is lenient, because real producers deviate from the spec:
//! `title`/`container-title` arrive as a string or an array; Crossref's
//! "CSL" uses its own type names (`journal-article`) rather than CSL's
//! (`article-journal`); abstracts may be JATS XML. Unknown fields are
//! ignored (the raw response is kept elsewhere).

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::id::{Doi, WorkId};
use crate::work::{
    Notice, NoticeFor, NoticeKind, PartialDate, Person, Work, WorkType, orcid, tidy_abstract,
};

/// For `#[serde(deserialize_with)]`: an explicit `null` reads as the
/// default, as a missing field does under `#[serde(default)]`.
pub fn null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// One CSL-JSON item.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
#[non_exhaustive]
pub struct CslItem {
    /// The item's key in a CSL-JSON file.
    pub id: Option<Scalar>,
    #[serde(rename = "type")]
    pub item_type: Option<String>,
    pub title: Option<OneOrMany>,
    pub container_title: Option<OneOrMany>,
    #[serde(deserialize_with = "null_default")]
    pub author: Vec<CslName>,
    pub issued: Option<CslDate>,
    pub published: Option<CslDate>,
    /// Crossref's, beyond CSL: the print issue's date.
    pub published_print: Option<CslDate>,
    pub accessed: Option<CslDate>,
    pub language: Option<String>,
    pub publisher: Option<String>,
    pub volume: Option<Scalar>,
    pub issue: Option<Scalar>,
    pub page: Option<Scalar>,
    #[serde(rename = "DOI")]
    pub doi: Option<String>,
    #[serde(rename = "URL")]
    pub url: Option<String>,
    /// A string in CSL; an array in Crossref's REST API.
    #[serde(rename = "ISBN")]
    pub isbn: Option<OneOrMany>,
    #[serde(rename = "PMID")]
    pub pmid: Option<Scalar>,
    #[serde(rename = "PMCID")]
    pub pmcid: Option<String>,
    #[serde(rename = "abstract")]
    pub abstract_text: Option<String>,
    pub is_referenced_by_count: Option<u64>,
    /// How many references Crossref holds for it. Its API also says it as
    /// `references-count`, beside this (so not an alias: serde would read
    /// the two as one field given twice).
    pub reference_count: Option<u64>,
    pub references_count: Option<u64>,
    /// Crossref-registered DOIs carry their notices here (see
    /// [`CrossrefUpdate`]).
    #[serde(deserialize_with = "null_default")]
    pub updated_by: Vec<CrossrefUpdate>,
    /// And notices carry the works they update here.
    #[serde(deserialize_with = "null_default")]
    pub update_to: Vec<CrossrefUpdate>,
    /// Typed links to other works, e.g. `{"is-replaced-by": [{"id-type":
    /// "doi", "id": "10.…"}]}`; see [`relation_notices`].
    #[serde(deserialize_with = "null_default")]
    pub relation: BTreeMap<String, Vec<CrossrefRelation>>,
}

/// One target of a Crossref `relation`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct CrossrefRelation {
    pub id_type: Option<String>,
    pub id: Option<String>,
}

/// Newer versions from Crossref relations: a replacement
/// (`is-replaced-by`) or a preprint's published article (`is-preprint-of`).
pub fn relation_notices(relation: &BTreeMap<String, Vec<CrossrefRelation>>) -> Vec<Notice> {
    ["is-replaced-by", "is-preprint-of"]
        .iter()
        .filter_map(|kind| relation.get(*kind))
        .flatten()
        .filter(|r| r.id_type.as_deref() == Some("doi"))
        .filter_map(|r| r.id.as_deref()?.parse::<Doi>().ok())
        .map(|doi| {
            let mut update = Notice::new(NoticeKind::NewVersion);
            update.notice = Some(WorkId::Doi(doi));
            update.source = Some("publisher".into());
            update
        })
        .collect()
}

/// One entry of Crossref's `updated-by` (or `update-to`, where the DOI is
/// the updated work's): a notice about the work, e.g.
/// `{"DOI": "10.1016/…", "type": "retraction", "source":
/// "retraction-watch", "updated": {"date-parts": [[2010, 2, 6]]}}`. The
/// same shape appears in Crossref's REST API and its CSL via doi.org.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CrossrefUpdate {
    #[serde(rename = "DOI")]
    pub doi: Option<String>,
    #[serde(rename = "type")]
    pub update_type: Option<String>,
    pub source: Option<String>,
    pub updated: Option<CslDate>,
}

impl CrossrefUpdate {
    pub fn to_notice(&self) -> Option<Notice> {
        let mut update = Notice::new(NoticeKind::parse(self.update_type.as_deref()?));
        update.notice = self
            .doi
            .as_deref()
            .and_then(|d| d.parse::<Doi>().ok())
            .map(WorkId::Doi);
        update.date = self.updated.as_ref().and_then(CslDate::to_partial);
        update.source.clone_from(&self.source);
        Some(update)
    }

    pub fn to_notice_for(&self) -> Option<NoticeFor> {
        let kind = NoticeKind::parse(self.update_type.as_deref()?);
        let work = WorkId::Doi(self.doi.as_deref()?.parse::<Doi>().ok()?);
        let mut update = NoticeFor::new(kind, work);
        update.date = self.updated.as_ref().and_then(CslDate::to_partial);
        update.source.clone_from(&self.source);
        Some(update)
    }
}

/// A string, or an array of strings of which the first is used.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

impl OneOrMany {
    pub fn first(&self) -> Option<&str> {
        match self {
            OneOrMany::One(s) => Some(s),
            OneOrMany::Many(v) => v.first().map(String::as_str),
        }
    }

    /// Every string, one or many.
    pub fn all(&self) -> &[String] {
        match self {
            OneOrMany::One(s) => std::slice::from_ref(s),
            OneOrMany::Many(v) => v,
        }
    }
}

/// CSL allows numbers or strings for volume, issue and page.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum Scalar {
    Text(String),
    Number(i64),
}

impl Scalar {
    pub fn text(&self) -> String {
        match self {
            Scalar::Text(s) => s.clone(),
            Scalar::Number(n) => n.to_string(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct CslName {
    pub family: Option<String>,
    pub given: Option<String>,
    pub literal: Option<String>,
    /// An organisation, in Crossref's REST API.
    pub name: Option<String>,
    #[serde(rename = "ORCID")]
    pub orcid: Option<String>,
}

/// `{"date-parts": [[2015, 5, 27]]}`; parts may be missing, null or strings.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct CslDate {
    #[serde(deserialize_with = "null_default")]
    pub date_parts: Vec<Vec<Option<serde_json::Value>>>,
}

impl CslDate {
    pub fn to_partial(&self) -> Option<PartialDate> {
        let parts = self.date_parts.first()?;
        let get = |i: usize| -> Option<i64> {
            match parts.get(i)?.as_ref()? {
                serde_json::Value::Number(n) => n.as_i64(),
                serde_json::Value::String(s) => s.trim().parse().ok(),
                _ => None,
            }
        };
        let year = i16::try_from(get(0)?).ok()?;
        let month = get(1).and_then(|m| u8::try_from(m).ok());
        let day = month.and(get(2)).and_then(|d| u8::try_from(d).ok());
        PartialDate::new(year, month, day)
            .or_else(|| PartialDate::new(year, month, None))
            .or(Some(PartialDate::from_year(year)))
    }
}

impl CslName {
    fn person(&self) -> Option<Person> {
        let mut person = Person::default();
        match (&self.family, self.literal.as_ref().or(self.name.as_ref())) {
            (Some(family), _) => {
                person.family = Some(family.clone());
                person.given.clone_from(&self.given);
            }
            (None, Some(literal)) => person.literal = Some(literal.clone()),
            (None, None) => person.literal = Some(self.given.clone()?),
        }
        person.orcid = self.orcid.as_deref().and_then(orcid);
        Some(person).filter(Person::is_named)
    }
}

/// CSL type names, plus Crossref's own vocabulary (which its "CSL" uses).
pub fn work_type(name: &str) -> WorkType {
    match name {
        "journal-article" => WorkType::JournalArticle,
        "proceedings-article" => WorkType::ConferencePaper,
        "posted-content" => WorkType::Preprint,
        "book-chapter" | "book-section" | "book-part" | "reference-entry" => WorkType::Chapter,
        "monograph" | "edited-book" | "reference-book" | "book-set" => WorkType::Book,
        "dissertation" => WorkType::Thesis,
        "report-component" => WorkType::Report,
        "database" => WorkType::Dataset,
        csl => WorkType::from_csl(csl),
    }
}

/// Plain text from a JATS/HTML fragment: tags dropped (inline ones such
/// as `<i>` and `<sub>` without a trace, others as a space), entities
/// decoded (`&amp;`, `&#8211;`, `&#x2013;`, …) and whitespace collapsed.
/// A `<` that doesn't open a tag (`age < 65`) is text.
pub fn strip_markup(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['<', '&']) {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        if rest.starts_with('<') {
            if let Some((len, inline)) = tag(rest) {
                if !inline {
                    out.push(' ');
                }
                rest = &rest[len..];
            } else {
                out.push('<');
                rest = &rest[1..];
            }
        } else if let Some((len, c)) = entity(rest) {
            out.push(c);
            rest = &rest[len..];
        } else {
            out.push('&');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A title or name as plain text: [`strip_markup`] if it has any markup,
/// else as it is.
pub fn plain_text(text: String) -> String {
    if text.contains(['<', '&']) {
        strip_markup(&text)
    } else {
        text
    }
}

/// The tag `s` starts with, if it is one: its length and whether it is
/// inline (styling within a word or sentence).
fn tag(s: &str) -> Option<(usize, bool)> {
    const INLINE: &[&str] = &[
        "a",
        "b",
        "bold",
        "em",
        "font",
        "i",
        "inline-formula",
        "italic",
        "math",
        "mi",
        "mn",
        "mo",
        "monospace",
        "mrow",
        "msub",
        "msup",
        "named-content",
        "sc",
        "scp",
        "small",
        "span",
        "strong",
        "styled-content",
        "sub",
        "sup",
        "tt",
        "u",
        "underline",
    ];
    let inner = s.strip_prefix('<')?;
    let name_start = inner.trim_start_matches('/');
    if !name_start.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    let end = inner.find('>')?;
    if inner[..end].contains('<') {
        return None;
    }
    let name = name_start
        .split(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .next()
        .unwrap_or_default();
    // Without a namespace prefix: `jats:italic`, `mml:mi`.
    let name = name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase();
    Some((end + 2, INLINE.contains(&name.as_str())))
}

/// The entity `s` starts with, if it is one: its length and character.
fn entity(s: &str) -> Option<(usize, char)> {
    let end = s.bytes().take(12).position(|b| b == b';')?;
    let name = &s[1..end];
    let c = if let Some(hex) = name.strip_prefix("#x").or_else(|| name.strip_prefix("#X")) {
        char::from_u32(u32::from_str_radix(hex, 16).ok()?)?
    } else if let Some(dec) = name.strip_prefix('#') {
        char::from_u32(dec.parse().ok()?)?
    } else {
        match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            "nbsp" => ' ',
            "ndash" => '\u{2013}',
            "mdash" => '\u{2014}',
            "hellip" => '\u{2026}',
            "lsquo" => '\u{2018}',
            "rsquo" => '\u{2019}',
            "ldquo" => '\u{201C}',
            "rdquo" => '\u{201D}',
            _ => return None,
        }
    };
    Some((end + 1, c))
}

impl CslItem {
    pub fn to_work(&self) -> Work {
        let first = |t: &Option<OneOrMany>| t.as_ref().and_then(|t| t.first()).map(str::to_owned);
        let mut work = Work {
            title: first(&self.title).map(plain_text),
            authors: self.author.iter().filter_map(CslName::person).collect(),
            issued: self
                .issued
                .as_ref()
                .and_then(CslDate::to_partial)
                .or_else(|| self.published.as_ref().and_then(CslDate::to_partial)),
            issued_print: self.published_print.as_ref().and_then(CslDate::to_partial),
            work_type: self.item_type.as_deref().map(work_type),
            container_title: first(&self.container_title).map(plain_text),
            publisher: self.publisher.clone(),
            volume: self.volume.as_ref().map(Scalar::text),
            issue: self.issue.as_ref().map(Scalar::text),
            page: self.page.as_ref().map(Scalar::text),
            abstract_source: None,
            abstract_text: self
                .abstract_text
                .as_deref()
                .map(|a| tidy_abstract(&strip_markup(a)))
                .filter(|a| !a.is_empty()),
            url: self.url.clone(),
            cited_by_count: self.is_referenced_by_count,
            references_count: self
                .reference_count
                .or(self.references_count)
                .filter(|&n| n > 0),
            notices: self
                .updated_by
                .iter()
                .filter_map(CrossrefUpdate::to_notice)
                .chain(relation_notices(&self.relation))
                .collect(),
            notice_for: self
                .update_to
                .iter()
                .filter_map(CrossrefUpdate::to_notice_for)
                .collect(),
            other_years: Vec::new(),
            open_access: None,
            accessed: self.accessed.as_ref().and_then(CslDate::to_partial),
            language: self.language.clone(),
            study_kinds: Vec::new(),
        };
        work.type_as_notice();
        work
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(json: serde_json::Value) -> CslItem {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn reads_crossref_flavoured_csl() {
        let w = item(serde_json::json!({
            "type": "journal-article",
            "title": "Deep learning",
            "container-title": "Nature",
            "author": [{"given": "Yann", "family": "LeCun", "sequence": "first"}],
            "issued": {"date-parts": [[2015, 5, 27]]},
            "published-print": {"date-parts": [[2015, 5, 28]]},
            "volume": "521", "page": "436-444",
            "is-referenced-by-count": 79265,
            "reference-count": 103
        }))
        .to_work();
        assert_eq!(w.work_type, Some(WorkType::JournalArticle));
        assert_eq!(w.issued.unwrap().to_string(), "2015-05-27");
        assert_eq!(w.issued_print.unwrap().to_string(), "2015-05-28");
        assert_eq!(w.authors[0].display_name().as_deref(), Some("Yann LeCun"));
        assert_eq!(w.cited_by_count, Some(79265));
        assert_eq!(w.references_count, Some(103));
        // Its other name; 0, no references deposited, reads as unknown.
        let count = |v| item(v).to_work().references_count;
        assert_eq!(count(serde_json::json!({"references-count": 7})), Some(7));
        assert_eq!(count(serde_json::json!({"reference-count": 0})), None);
        // Crossref gives both.
        let both = serde_json::json!({"reference-count": 5, "references-count": 5});
        assert_eq!(count(both), Some(5));
    }

    #[test]
    fn dates_keep_their_precision_and_tolerate_nulls() {
        let date = |v: serde_json::Value| {
            serde_json::from_value::<CslDate>(v)
                .unwrap()
                .to_partial()
                .map(|d| d.to_string())
        };
        assert_eq!(
            date(serde_json::json!({"date-parts": [[2015, 5, 27]]})).unwrap(),
            "2015-05-27"
        );
        assert_eq!(
            date(serde_json::json!({"date-parts": [[2017, 4]]})).unwrap(),
            "2017-04"
        );
        assert_eq!(
            date(serde_json::json!({"date-parts": [[2017, 2, 31]]})).unwrap(),
            "2017-02"
        );
        assert_eq!(date(serde_json::json!({"date-parts": [[null]]})), None);
        assert_eq!(date(serde_json::json!({})), None);
    }

    #[test]
    fn organisational_and_orcid_authors() {
        let author = |v: serde_json::Value| {
            serde_json::from_value::<CslName>(v)
                .unwrap()
                .person()
                .unwrap()
        };
        // Crossref's REST API names organisations `name`, not `literal`.
        for org in [
            serde_json::json!({"name": "ATLAS Collaboration"}),
            serde_json::json!({"literal": "ATLAS Collaboration"}),
        ] {
            let org = author(org);
            assert_eq!(org.literal.as_deref(), Some("ATLAS Collaboration"));
        }
        let p = author(serde_json::json!({
            "given": "Ada", "family": "Lovelace", "ORCID": "http://orcid.org/0000-0002-1825-0097"
        }));
        assert_eq!(p.display_name().as_deref(), Some("Ada Lovelace"));
        assert_eq!(p.orcid.as_deref(), Some("0000-0002-1825-0097"));
        assert_eq!(
            author(serde_json::json!({"given": "Plato"}))
                .literal
                .as_deref(),
            Some("Plato")
        );
    }

    /// 10.1530/EC-18-0154 (2018), minimised: Crossref lists a placeholder
    /// as its last author.
    #[test]
    fn a_placeholder_author_is_dropped() {
        let item: CslItem = serde_json::from_value(serde_json::json!({
            "title": "Society for Endocrinology clinical guidance",
            "author": [
                {"given": "Stephanie E", "family": "Baldeweg"},
                {"given": "J.", "family": "Wass"},
                {"given": "_", "family": "_"},
                {"name": "- -"},
            ],
        }))
        .unwrap();
        let names: Vec<_> = item
            .to_work()
            .authors
            .iter()
            .filter_map(Person::display_name)
            .collect();
        assert_eq!(names, ["Stephanie E Baldeweg", "J. Wass"]);
    }

    #[test]
    fn crossref_types_map_to_csl() {
        for (crossref, expected) in [
            ("reference-entry", WorkType::Chapter),
            ("book-set", WorkType::Book),
            ("report-component", WorkType::Report),
            ("database", WorkType::Dataset),
            ("peer-review", WorkType::Other("peer-review".into())),
        ] {
            assert_eq!(work_type(crossref), expected, "{crossref}");
        }
    }

    #[test]
    fn reads_retraction_watch_notices() {
        let w = item(serde_json::json!({
            "title": "RETRACTED: Ileal-lymphoid-nodular hyperplasia",
            "updated-by": [
                {"DOI": "10.1016/s0140-6736(04)15715-2", "type": "correction", "source": "retraction-watch",
                 "updated": {"date-parts": [[2004, 3, 6]]}},
                {"DOI": "10.1016/s0140-6736(10)60175-4", "type": "retraction", "source": "retraction-watch",
                 "updated": {"date-parts": [[2010, 2, 6]]}}
            ]
        }))
        .to_work();
        assert_eq!(w.notices.len(), 2);
        let r = w.retraction().unwrap();
        assert_eq!(r.kind, NoticeKind::Retraction);
        assert_eq!(r.date.unwrap().to_string(), "2010-02-06");
        assert_eq!(
            r.notice.as_ref().unwrap().to_string(),
            "doi:10.1016/s0140-6736(10)60175-4"
        );
        assert_eq!(r.source.as_deref(), Some("retraction-watch"));
    }

    #[test]
    fn newer_versions_from_notices_and_relations() {
        // Cochrane deposits a new version as a notice on the old one.
        let w = item(serde_json::json!({
            "updated-by": [{"DOI": "10.1002/14651858.cd000567.pub7", "type": "new_version",
                            "source": "publisher", "updated": {"date-parts": [[2018, 8, 3]]}}]
        }))
        .to_work();
        assert_eq!(w.notices[0].kind, NoticeKind::NewVersion);
        assert_eq!(
            w.newer_version().unwrap().to_string(),
            "doi:10.1002/14651858.cd000567.pub7"
        );
        // Preprint servers link the published article as a relation.
        let w = item(serde_json::json!({
            "relation": {
                "is-preprint-of": [{"id-type": "doi", "id": "10.1038/s41586-021-03819-2", "asserted-by": "subject"}],
                "has-review": [{"id-type": "doi", "id": "10.3410/f.1"}]
            }
        }))
        .to_work();
        assert_eq!(w.notices.len(), 1);
        assert_eq!(
            w.newer_version().unwrap().to_string(),
            "doi:10.1038/s41586-021-03819-2"
        );
    }

    #[test]
    fn a_notice_names_the_work_it_updates() {
        let w = item(serde_json::json!({
            "title": "Correction to: 2026 AHA/ACC/... Guideline for ... Acute Pulmonary Embolism",
            "update-to": [{"DOI": "10.1161/cir.0000000000001415", "type": "correction",
                           "source": "publisher", "updated": {"date-parts": [[2026, 7, 13]]}}]
        }))
        .to_work();
        assert!(w.notices.is_empty());
        assert_eq!(
            w.work_type.unwrap().as_csl(),
            "erratum",
            "a notice, not an article"
        );
        let [target] = &w.notice_for[..] else {
            panic!()
        };
        assert_eq!(target.kind, NoticeKind::Correction);
        assert_eq!(target.work.to_string(), "doi:10.1161/cir.0000000000001415");
        assert_eq!(target.date.unwrap().to_string(), "2026-07-13");
        assert_eq!(target.source.as_deref(), Some("publisher"));
    }

    #[test]
    fn markup_becomes_plain_text() {
        for (markup, plain) in [
            ("Anesthesia &amp; Analgesia", "Anesthesia & Analgesia"),
            ("H<sub>2</sub>O and <i>E. coli</i>", "H2O and E. coli"),
            (
                "<jats:italic>In vivo</jats:italic> imaging",
                "In vivo imaging",
            ),
            (
                "<jats:title>Abstract</jats:title><jats:p>Text.</jats:p>",
                "Abstract Text.",
            ),
            ("Age < 65 &amp; > 18", "Age < 65 & > 18"),
            (
                "1990&#8211;2000 &#x2013; &ndash; caf&eacute; R&D",
                "1990\u{2013}2000 \u{2013} \u{2013} caf&eacute; R&D",
            ),
            ("<b>Bold</b> <unclosed", "Bold <unclosed"),
        ] {
            assert_eq!(strip_markup(markup), plain, "{markup:?}");
        }
        assert_eq!(plain_text("No  markup ".into()), "No  markup ");
    }

    #[test]
    fn tolerates_arrays_numbers_strings_and_markup() {
        let w = item(serde_json::json!({
            "type": "article",
            "title": ["Attention Is All You Need", "ignored"],
            "container-title": [],
            "issued": {"date-parts": [["2017"]]},
            "volume": 30,
            "author": [{"literal": "Google Brain"}],
            "abstract": "<jats:title>Abstract</jats:title><jats:p>The dominant &amp; best.</jats:p>"
        }))
        .to_work();
        assert_eq!(w.title.as_deref(), Some("Attention Is All You Need"));
        assert_eq!(w.container_title, None);
        assert_eq!(w.issued.unwrap().year(), 2017);
        assert_eq!(w.volume.as_deref(), Some("30"));
        assert_eq!(w.work_type, Some(WorkType::Preprint));
        assert_eq!(w.abstract_text.as_deref(), Some("The dominant & best."));
    }
}
