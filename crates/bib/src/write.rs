//! Works written out as BibTeX entries, RIS records or CSL-JSON items,
//! for pasting into a reference manager.

use std::fmt::Write as _;

use aspero_core::{Person, Work, WorkId, WorkType};
use serde_json::{Map, Value, json};

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// A conventional BibTeX key: the first author's family name, the year
/// and the title's first word, `lecun2015deep`; a web page without
/// authors, its site's first word (`wikipedia2001gene`). Accents are
/// dropped; whatever is missing is left out, and an empty key becomes
/// `work`.
pub fn cite_key(work: &Work) -> String {
    let first = work.authors.first().map(name);
    let site = match work.work_type {
        Some(WorkType::WebPage) => work.container_title.as_deref(),
        _ => None,
    };
    let name = first
        .as_ref()
        .and_then(|n| match n {
            Name::Person { family, .. } => Some(family.as_str()),
            Name::Whole(whole) => whole.split_whitespace().next(),
        })
        .or_else(|| {
            site.and_then(|s| {
                s.split(|c: char| !c.is_alphanumeric())
                    .find(|w| !w.is_empty() && !STOP.contains(&w.to_lowercase().as_str()))
            })
        });
    let word = work.title.as_deref().and_then(|t| {
        t.split(|c: char| !c.is_alphanumeric())
            .find(|w| !w.is_empty() && !STOP.contains(&w.to_lowercase().as_str()))
    });
    let year = work.issued.map(|d| d.year().to_string());
    let key: String = [name, year.as_deref(), word]
        .into_iter()
        .flatten()
        .flat_map(|part| part.chars().map(ascii))
        .flatten()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if key.is_empty() { "work".into() } else { key }
}

/// Cite keys kept distinct across the entries of one file:
/// `lecun2015deep`, then `lecun2015deepa`, `lecun2015deepb`, ….
#[derive(Debug, Default)]
pub struct Keys(Vec<String>);

impl Keys {
    /// A key for `work` not given before.
    // Ends: only finitely many keys are taken, and the suffixes go on.
    #[allow(clippy::maybe_infinite_iter)]
    pub fn key(&mut self, work: &Work) -> String {
        let base = cite_key(work);
        let key = std::iter::once(base.clone())
            .chain(('a'..='z').map(|c| format!("{base}{c}")))
            .chain((2..).map(|n| format!("{base}-{n}")))
            .find(|k| !self.0.contains(k))
            .expect("unbounded");
        self.0.push(key.clone());
        key
    }
}

const STOP: [&str; 9] = ["a", "an", "the", "on", "of", "in", "and", "for", "to"];

/// A name as BibTeX and RIS want it: family and given names apart, or
/// whole (an organisation).
pub(crate) enum Name {
    Person {
        family: String,
        given: Option<String>,
    },
    Whole(String),
}

pub(crate) fn name(p: &Person) -> Name {
    match p.parts() {
        Some((family, given)) => Name::Person { family, given },
        None => Name::Whole(
            p.literal
                .clone()
                .or_else(|| p.given.clone())
                .unwrap_or_default(),
        ),
    }
}

/// `c` without its accent (Latin letters), or as it is.
fn ascii(c: char) -> Option<char> {
    let base = match c {
        'à'..='å' | 'ā' | 'ą' => 'a',
        'ç' | 'ć' | 'č' => 'c',
        'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
        'ì'..='ï' | 'ī' => 'i',
        'ñ' | 'ń' | 'ň' => 'n',
        'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
        'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
        'ý' | 'ÿ' => 'y',
        'ł' => 'l',
        'ś' | 'š' | 'ß' => 's',
        'ź' | 'ż' | 'ž' => 'z',
        'ř' => 'r',
        'À'..='Å' => 'A',
        'Ç' | 'Č' => 'C',
        'È'..='Ë' => 'E',
        'Ö' | 'Ø' => 'O',
        'Ü' => 'U',
        'Ł' => 'L',
        'Š' | 'Ś' => 'S',
        'Ž' => 'Z',
        _ => c,
    };
    base.is_ascii().then_some(base)
}

/// `work` as a BibTeX entry under `key`, with the identifiers in `ids`
/// that BibTeX has fields for.
pub fn bibtex(work: &Work, ids: &[WorkId], key: &str) -> String {
    let entry_type = match &work.work_type {
        Some(WorkType::JournalArticle | WorkType::Review) => "article",
        Some(WorkType::ConferencePaper) => "inproceedings",
        Some(WorkType::Book) => "book",
        Some(WorkType::Chapter) => "incollection",
        Some(WorkType::Thesis) => "phdthesis",
        Some(WorkType::Report) => "techreport",
        _ => "misc",
    };
    let mut fields: Vec<(&str, String)> = Vec::new();
    let names: Vec<String> = work.authors.iter().filter_map(bibtex_name).collect();
    if !names.is_empty() {
        fields.push(("author", names.join(" and ")));
    }
    if let Some(title) = &work.title {
        fields.push(("title", escape(title)));
    }
    // A web page as BibTeX's styles print one (`@misc`, as plain and
    // natbib's know it): its address in `howpublished`, its site and when
    // it was read in `note`.
    let web = matches!(work.work_type, Some(WorkType::WebPage));
    if web && let Some(url) = &work.url {
        let url = url.replace('%', "\\%").replace('#', "\\#");
        fields.push(("howpublished", format!("\\url{{{url}}}")));
    }
    if let Some(container) = &work.container_title {
        match entry_type {
            "article" => fields.push(("journal", escape(container))),
            "inproceedings" | "incollection" => fields.push(("booktitle", escape(container))),
            _ => {}
        }
    }
    if let Some(date) = work.issued {
        fields.push(("year", date.year().to_string()));
    }
    for (name, value) in [("volume", &work.volume), ("number", &work.issue)] {
        if let Some(v) = value {
            fields.push((name, escape(v)));
        }
    }
    if let Some(page) = &work.page {
        fields.push(("pages", escape(&page.replace(['-', '–', '—'], "--"))));
    }
    if let Some(publisher) = &work.publisher {
        let name = match entry_type {
            "phdthesis" => "school",
            "techreport" => "institution",
            _ => "publisher",
        };
        fields.push((name, escape(publisher)));
    }
    for id in ids {
        match id {
            WorkId::Doi(doi) => fields.push(("doi", verbatim(&doi.to_string()))),
            WorkId::Isbn(isbn) => fields.push(("isbn", isbn.to_string())),
            WorkId::Pmid(pmid) => fields.push(("pmid", pmid.to_string())),
            WorkId::Arxiv(arxiv) => {
                fields.push(("eprint", arxiv.to_string()));
                fields.push(("archiveprefix", "arXiv".into()));
            }
            _ => {}
        }
    }
    if web {
        let site = work.container_title.as_deref().map(escape);
        let accessed = work.accessed.map(|d| format!("Accessed {d}"));
        let note: Vec<String> = [site, accessed].into_iter().flatten().collect();
        if !note.is_empty() {
            fields.push(("note", note.join(". ")));
        }
    } else {
        if let Some(url) = &work.url {
            fields.push(("url", verbatim(url)));
        }
        if let Some(accessed) = work.accessed {
            fields.push(("urldate", accessed.to_string()));
        }
    }
    if let Some(language) = &work.language {
        fields.push(("language", escape(language)));
    }
    // One of each field: the first identifier of a kind wins.
    let mut seen = Vec::new();
    fields.retain(|(name, _)| {
        let new = !seen.contains(name);
        seen.push(*name);
        new
    });

    let mut out = format!("@{entry_type}{{{key},\n");
    for (name, value) in fields {
        let _ = writeln!(out, "  {name} = {{{value}}},");
    }
    if let Some(month) = work.issued.and_then(|d| d.month()) {
        let _ = writeln!(out, "  month = {},", MONTHS[usize::from(month) - 1]);
    }
    out.push_str("}\n");
    out
}

fn bibtex_name(p: &Person) -> Option<String> {
    match name(p) {
        Name::Person { .. } => p.inverted().map(|n| escape(&n)),
        Name::Whole(whole) if whole.is_empty() => None,
        // Braced, so an organisation stays one name.
        Name::Whole(whole) => Some(format!("{{{}}}", escape(&whole))),
    }
}

/// Text made safe inside a braced BibTeX field.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\textbackslash{}"),
            // Bare, LaTeX reads `~` as a non-breaking space and stops at `^`.
            '~' => out.push_str("\\textasciitilde{}"),
            '^' => out.push_str("\\textasciicircum{}"),
            '&' | '%' | '$' | '#' | '_' | '{' | '}' => {
                out.push('\\');
                out.push(c);
            }
            _ => out.push(c),
        }
    }
    out
}

/// A DOI or URL for a field the `url` and `doi` packages print verbatim:
/// kept as written, except `{`, `}` and `#`, percent-encoded. An unbalanced
/// brace would end the field early, and `#` breaks styles that pass the
/// value through a macro (SICI DOIs such as `…CO;2-#`). doi.org resolves
/// the encoded forms; the reader decodes them in a `doi` field.
pub(crate) fn verbatim(text: &str) -> String {
    text.replace('{', "%7B")
        .replace('}', "%7D")
        .replace('#', "%23")
}

/// `work` as an RIS record, with the identifiers in `ids` that RIS has
/// tags for.
pub fn ris(work: &Work, ids: &[WorkId]) -> String {
    let ty = match &work.work_type {
        Some(WorkType::JournalArticle | WorkType::Review) => "JOUR",
        Some(WorkType::ConferencePaper) => "CPAPER",
        Some(WorkType::Preprint) => "UNPB",
        Some(WorkType::Book) => "BOOK",
        Some(WorkType::Chapter) => "CHAP",
        Some(WorkType::Thesis) => "THES",
        Some(WorkType::Report) => "RPRT",
        Some(WorkType::Dataset) => "DATA",
        Some(WorkType::Software) => "COMP",
        Some(WorkType::WebPage) => "ELEC",
        _ => "GEN",
    };
    let mut out = String::new();
    let mut line = |tag: &str, value: &str| {
        let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
        let _ = writeln!(out, "{tag}  - {value}");
    };
    line("TY", ty);
    for name in work.authors.iter().filter_map(Person::inverted) {
        if !name.is_empty() {
            line("AU", &name);
        }
    }
    if let Some(title) = &work.title {
        line("TI", title);
    }
    if let Some(container) = &work.container_title {
        line("T2", container);
    }
    if let Some(date) = work.issued {
        line("PY", &date.year().to_string());
        if let Some(month) = date.month() {
            let day = date.day().map(|d| format!("{d:02}")).unwrap_or_default();
            line("DA", &format!("{}/{month:02}/{day}/", date.year()));
        }
    }
    if let Some(v) = &work.volume {
        line("VL", v);
    }
    if let Some(v) = &work.issue {
        line("IS", v);
    }
    if let Some(page) = &work.page {
        match page.split_once(['-', '–', '—']) {
            Some((start, end)) => {
                line("SP", start.trim());
                line("EP", end.trim_start_matches(['-', '–']).trim());
            }
            None => line("SP", page),
        }
    }
    if let Some(publisher) = &work.publisher {
        line("PB", publisher);
    }
    for id in ids {
        match id {
            WorkId::Doi(doi) => line("DO", &doi.to_string()),
            WorkId::Isbn(isbn) => line("SN", &isbn.to_string()),
            WorkId::Arxiv(arxiv) if work.url.is_none() => {
                line("UR", &format!("https://arxiv.org/abs/{arxiv}"));
            }
            _ => {}
        }
    }
    if let Some(url) = &work.url {
        line("UR", url);
    }
    if let Some(accessed) = work.accessed {
        line("Y2", &ris_date(accessed));
    }
    if let Some(language) = &work.language {
        line("LA", language);
    }
    line("ER", "");
    out
}

/// A date as RIS writes it: `2026/11/16/`, `2026/11//`, `2026///`.
fn ris_date(d: aspero_core::PartialDate) -> String {
    let two = |n: Option<u8>| n.map(|n| format!("{n:02}")).unwrap_or_default();
    format!("{}/{}/{}/", d.year(), two(d.month()), two(d.day()))
}

/// The item types of CSL 1.0.2.
const CSL_TYPES: [&str; 45] = [
    "article",
    "article-journal",
    "article-magazine",
    "article-newspaper",
    "bill",
    "book",
    "broadcast",
    "chapter",
    "classic",
    "collection",
    "dataset",
    "document",
    "entry",
    "entry-dictionary",
    "entry-encyclopedia",
    "event",
    "figure",
    "graphic",
    "hearing",
    "interview",
    "legal_case",
    "legislation",
    "manuscript",
    "map",
    "motion_picture",
    "musical_score",
    "pamphlet",
    "paper-conference",
    "patent",
    "performance",
    "periodical",
    "personal_communication",
    "post",
    "post-weblog",
    "regulation",
    "report",
    "review",
    "review-book",
    "software",
    "song",
    "speech",
    "standard",
    "thesis",
    "treaty",
    "webpage",
];

/// Whether `work` is an arXiv preprint that an index lists as a journal
/// ("arXiv (Cornell University)"), or with no journal at all.
pub(crate) fn on_arxiv(work: &Work, ids: &[WorkId]) -> bool {
    ids.iter().any(|id| matches!(id, WorkId::Arxiv(_)))
        && work
            .container_title
            .as_deref()
            .is_none_or(|c| c.to_lowercase().contains("arxiv"))
}

/// `work` as a CSL-JSON item with `id`, as Zotero exports them (and
/// [`crate::parse_csl_json`] reads them): the identifiers in `ids` that
/// CSL has variables for (the first of each kind), and an arXiv preprint's
/// repository and number.
pub fn csl_item(work: &Work, ids: &[WorkId], id: &str) -> Map<String, Value> {
    let mut item = Map::new();
    let mut put = |key: &str, value: Option<Value>| {
        if let Some(v) = value {
            item.insert(key.into(), v);
        }
    };
    put("id", Some(json!(id)));
    let kind = match &work.work_type {
        Some(WorkType::Other(t)) if CSL_TYPES.contains(&t.as_str()) => t.as_str(),
        Some(WorkType::Other(_)) | None => "document",
        Some(t) => t.as_csl(),
    };
    put("type", Some(json!(kind)));
    put("title", work.title.as_ref().map(|t| json!(t)));
    let authors: Vec<Value> = work
        .authors
        .iter()
        .filter_map(|p| match name(p) {
            Name::Person { family, given } => Some(json!({"family": family, "given": given})),
            Name::Whole(whole) if whole.is_empty() => None,
            Name::Whole(whole) => Some(json!({"literal": whole})),
        })
        .collect();
    put("author", (!authors.is_empty()).then(|| json!(authors)));
    let date = |d: aspero_core::PartialDate| {
        let parts: Vec<i64> = [
            Some(i64::from(d.year())),
            d.month().map(i64::from),
            d.day().map(i64::from),
        ]
        .into_iter()
        .map_while(|p| p)
        .collect();
        json!({"date-parts": [parts]})
    };
    put("issued", work.issued.map(date));
    let text = |v: &Option<String>| v.as_ref().map(|v| json!(v));
    put("container-title", text(&work.container_title));
    put("volume", text(&work.volume));
    put("issue", text(&work.issue));
    put("page", text(&work.page));
    put("publisher", text(&work.publisher));
    put("URL", text(&work.url));
    put("accessed", work.accessed.map(date));
    put("language", text(&work.language));
    let preprint = on_arxiv(work, ids) || matches!(work.work_type, Some(WorkType::Preprint));
    for id in ids {
        let (key, value) = match id {
            WorkId::Doi(doi) => ("DOI", doi.to_string()),
            WorkId::Isbn(isbn) => ("ISBN", isbn.to_string()),
            WorkId::Pmid(pmid) => ("PMID", pmid.to_string()),
            WorkId::Pmcid(pmcid) => ("PMCID", pmcid.to_string()),
            // A preprint's repository and number, as styles print them.
            WorkId::Arxiv(arxiv) if preprint && !item.contains_key("number") => {
                item.entry("publisher").or_insert(json!("arXiv"));
                item.entry("URL")
                    .or_insert(json!(format!("https://arxiv.org/abs/{arxiv}")));
                ("number", format!("arXiv:{arxiv}"))
            }
            _ => continue,
        };
        item.entry(key).or_insert(json!(value));
    }
    item
}

/// `works` as a CSL-JSON array, each item keyed as [`Keys`] keys BibTeX
/// entries.
pub fn csl_json(works: &[(&Work, &[WorkId])]) -> String {
    let mut keys = Keys::default();
    let items: Vec<Value> = works
        .iter()
        .map(|(work, ids)| Value::Object(csl_item(work, ids, &keys.key(work))))
        .collect();
    serde_json::to_string_pretty(&items).expect("JSON values serialise")
}

#[cfg(test)]
mod tests {
    use aspero_core::PartialDate;

    use super::*;

    fn lecun() -> (Work, Vec<WorkId>) {
        let mut w = Work::default();
        w.title = Some("Deep learning: 100% of it & more".into());
        w.authors = vec![
            Person::new("Yann", "LeCun"),
            Person::new("Yoshua", "Bengio"),
            Person::literal("Google Brain Team"),
        ];
        w.issued = PartialDate::new(2015, Some(5), Some(27));
        w.work_type = Some(WorkType::JournalArticle);
        w.container_title = Some("Nature".into());
        w.volume = Some("521".into());
        w.issue = Some("7553".into());
        w.page = Some("436-444".into());
        let ids = vec![
            "doi:10.1038/nature14539".parse().unwrap(),
            "pmid:26017442".parse().unwrap(),
        ];
        (w, ids)
    }

    #[test]
    fn bibtex_entries() {
        let (w, ids) = lecun();
        assert_eq!(cite_key(&w), "lecun2015deep");
        assert_eq!(
            bibtex(&w, &ids, &cite_key(&w)),
            "@article{lecun2015deep,
  author = {LeCun, Yann and Bengio, Yoshua and {Google Brain Team}},
  title = {Deep learning: 100\\% of it \\& more},
  journal = {Nature},
  year = {2015},
  volume = {521},
  number = {7553},
  pages = {436--444},
  doi = {10.1038/nature14539},
  pmid = {26017442},
  month = may,
}
"
        );
    }

    #[test]
    fn bibtex_tilde_caret_and_verbatim_braces() {
        let mut w = Work::default();
        w.title = Some("Mortality at ~30 days, x^2".into());
        w.url = Some("https://example.org/a{b#c".into());
        let ids: Vec<WorkId> = vec![
            "doi:10.1002/(SICI)1097-0258(1998)17:8<857::AID>3.0.CO;2-#{"
                .parse()
                .unwrap(),
        ];
        let out = bibtex(&w, &ids, "k");
        assert!(
            out.contains(
                "title = {Mortality at \\textasciitilde{}30 days, x\\textasciicircum{}2},"
            )
        );
        assert!(
            out.contains("doi = {10.1002/(sici)1097-0258(1998)17:8<857::aid>3.0.co;2-%23%7B},"),
            "{out}"
        );
        assert!(out.contains("url = {https://example.org/a%7Bb%23c},"));
        // The entry still parses, and the DOI reads back as it was.
        let entries = crate::parse(&out).unwrap();
        assert_eq!(entries[0].claim.ids[0], ids[0]);
    }

    #[test]
    fn ris_records() {
        let (w, ids) = lecun();
        assert_eq!(
            ris(&w, &ids),
            "TY  - JOUR
AU  - LeCun, Yann
AU  - Bengio, Yoshua
AU  - Google Brain Team
TI  - Deep learning: 100% of it & more
T2  - Nature
PY  - 2015
DA  - 2015/05/27/
VL  - 521
IS  - 7553
SP  - 436
EP  - 444
DO  - 10.1038/nature14539
ER  -\x20
"
        );
    }

    #[test]
    fn written_entries_read_back() {
        let (w, ids) = lecun();
        let entries = crate::parse(&bibtex(&w, &ids, "k")).unwrap();
        assert_eq!(entries[0].claim.ids, ids);
        assert_eq!(entries[0].claim.authors[0], "LeCun, Yann");
        let entries = crate::parse_ris(&ris(&w, &ids)).unwrap();
        assert_eq!(entries[0].claim.page.as_deref(), Some("436-444"));
        assert_eq!(entries[0].claim.ids, ids[..1]);
    }

    #[test]
    fn csl_json_reads_back_as_written() {
        let (mut w, mut ids) = lecun();
        w.publisher = Some("Springer Nature".into());
        w.url = Some("https://www.nature.com/articles/nature14539".into());
        ids.push("pmcid:PMC1234567".parse().unwrap());
        ids.push("isbn:9780262035613".parse().unwrap());
        let mut book = Work::default();
        book.title = Some("Deep learning".into());
        book.work_type = Some(WorkType::Book);
        book.authors = vec![Person::new("Ian", "Goodfellow")];
        book.issued = Some(PartialDate::from_year(2016));
        let none: &[WorkId] = &[];
        let json = csl_json(&[(&w, &ids), (&book, none)]);

        // As the reader of CSL-JSON files sees it.
        let entries = crate::parse_csl_json(&json).unwrap();
        assert_eq!(entries[0].key, "lecun2015deep");
        assert_eq!(entries[0].entry_type, "article-journal");
        let claim = &entries[0].claim;
        assert_eq!(claim.title, w.title);
        assert_eq!(
            claim.authors,
            ["LeCun, Yann", "Bengio, Yoshua", "Google Brain Team"]
        );
        assert_eq!(claim.year, Some(2015));
        assert_eq!(claim.container, w.container_title);
        assert_eq!((&claim.volume, &claim.page), (&w.volume, &w.page));
        let mut read = claim.ids.clone();
        let mut written = ids.clone();
        read.sort_by_key(ToString::to_string);
        written.sort_by_key(ToString::to_string);
        assert_eq!(read, written);
        assert_eq!(entries[1].key, "goodfellow2016deep");
        assert_eq!(entries[1].entry_type, "book");

        // And every field, as a work again.
        let items: Vec<aspero_core::csl::CslItem> = serde_json::from_str(&json).unwrap();
        for (item, original) in items.iter().zip([&w, &book]) {
            let back = item.to_work();
            assert_eq!(back.title, original.title);
            assert_eq!(back.authors, original.authors);
            assert_eq!(back.issued, original.issued);
            assert_eq!(back.work_type, original.work_type);
            assert_eq!(back.container_title, original.container_title);
            assert_eq!(back.volume, original.volume);
            assert_eq!(back.issue, original.issue);
            assert_eq!(back.page, original.page);
            assert_eq!(back.publisher, original.publisher);
            assert_eq!(back.url, original.url);
        }
    }

    #[test]
    fn csl_json_types_are_csl_types() {
        let kind = |t: Option<WorkType>, ids: &[WorkId]| {
            let mut w = Work::default();
            w.work_type = t;
            csl_item(&w, ids, "k")["type"].as_str().unwrap().to_owned()
        };
        assert_eq!(kind(None, &[]), "document");
        assert_eq!(
            kind(Some(WorkType::Other("retraction".into())), &[]),
            "document"
        );
        assert_eq!(
            kind(Some(WorkType::Other("webpage".into())), &[]),
            "webpage"
        );
        assert_eq!(kind(Some(WorkType::Preprint), &[]), "article");
        let arxiv: WorkId = "arXiv:1706.03762".parse().unwrap();
        let mut w = Work::default();
        w.work_type = Some(WorkType::Preprint);
        let item = csl_item(&w, &[arxiv], "k");
        assert_eq!(item["number"], "arXiv:1706.03762");
        assert_eq!(item["publisher"], "arXiv");
        assert_eq!(item["URL"], "https://arxiv.org/abs/1706.03762");
    }

    /// A web page, as `WebPage::to_work` makes it: Wikipedia's article,
    /// read on 2026-11-16.
    fn wikipedia() -> Work {
        let mut w = Work::default();
        w.title = Some("Gene Hackman".into());
        w.work_type = Some(WorkType::WebPage);
        w.container_title = Some("Wikipedia".into());
        w.url = Some("https://en.wikipedia.org/wiki/Gene_Hackman".into());
        w.issued = PartialDate::new(2001, Some(9), Some(13));
        w.accessed = PartialDate::new(2026, Some(11), Some(16));
        w.language = Some("en".into());
        w
    }

    #[test]
    fn web_pages_write_as_web_citations() {
        let w = wikipedia();
        assert_eq!(
            bibtex(&w, &[], &cite_key(&w)),
            "@misc{wikipedia2001gene,
  title = {Gene Hackman},
  howpublished = {\\url{https://en.wikipedia.org/wiki/Gene_Hackman}},
  year = {2001},
  note = {Wikipedia. Accessed 2026-11-16},
  language = {en},
  month = sep,
}
"
        );
        assert_eq!(
            ris(&w, &[]),
            "TY  - ELEC
TI  - Gene Hackman
T2  - Wikipedia
PY  - 2001
DA  - 2001/09/13/
UR  - https://en.wikipedia.org/wiki/Gene_Hackman
Y2  - 2026/11/16/
LA  - en
ER  -\x20
"
        );
        // As Zotero imports a Web Page item: `webpage`, the site as
        // `container-title` (its Website Title), `accessed`.
        let json: Value = serde_json::from_str(&csl_json(&[(&w, &[])])).unwrap();
        assert_eq!(
            json,
            json!([{
                "id": "wikipedia2001gene",
                "type": "webpage",
                "title": "Gene Hackman",
                "issued": {"date-parts": [[2001, 9, 13]]},
                "container-title": "Wikipedia",
                "URL": "https://en.wikipedia.org/wiki/Gene_Hackman",
                "accessed": {"date-parts": [[2026, 11, 16]]},
                "language": "en"
            }])
        );
        // And reads back as written.
        let items: Vec<aspero_core::csl::CslItem> =
            serde_json::from_str(&csl_json(&[(&w, &[])])).unwrap();
        assert_eq!(items[0].to_work(), w);
        // A `%` or `#` in the address is escaped inside `\url`.
        let mut odd = wikipedia();
        odd.url = Some("https://example.org/a%20b#c".into());
        assert!(bibtex(&odd, &[], "k").contains("{\\url{https://example.org/a\\%20b\\#c}}"));
    }

    #[test]
    fn whole_names_are_split_unless_an_organisation() {
        let split = |s: &str| bibtex_name(&Person::literal(s)).unwrap();
        assert_eq!(split("Yann LeCun"), "LeCun, Yann");
        assert_eq!(split("Geoffrey E. Hinton"), "Hinton, Geoffrey E.");
        assert_eq!(split("Vincent van Gogh"), "van Gogh, Vincent");
        assert_eq!(split("Łukasz Kaiser"), "Kaiser, Łukasz");
        assert_eq!(
            split("World Health Organization"),
            "{World Health Organization}"
        );
        assert_eq!(split("NICE"), "{NICE}");
        assert_eq!(
            split("The RECOVERY Collaborative Group"),
            "{The RECOVERY Collaborative Group}"
        );
        assert_eq!(split("Google Brain Team"), "{Google Brain Team}");
    }

    #[test]
    fn keys_stay_distinct() {
        let (w, _) = lecun();
        let mut keys = Keys::default();
        let three: Vec<String> = (0..3).map(|_| keys.key(&w)).collect();
        assert_eq!(three, ["lecun2015deep", "lecun2015deepa", "lecun2015deepb"]);
    }

    #[test]
    fn keys_drop_accents_and_stop_words() {
        let mut w = Work::default();
        w.authors = vec![Person::new("Kurt", "Gödel")];
        w.title = Some("On the theory".into());
        assert_eq!(cite_key(&w), "godeltheory");
        assert_eq!(cite_key(&Work::default()), "work");
    }
}
