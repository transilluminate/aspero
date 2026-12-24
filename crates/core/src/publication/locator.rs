//! Where a reference says a work is: its volume and first page, read from
//! the citation styles that give them (Vancouver, APA, Harvard, IEEE, MLA, …).

use crate::id::{is_digits, starts_with_ci};
use crate::work::PLAUSIBLE_YEARS;

use super::bibtex::bibtex_field;
use super::cited_journal::{is_link, name_word};

/// The first page of a page or range: "2545" from "2545-55" or "2545–2555".
pub fn first_page(pages: &str) -> &str {
    // Up to whatever separates the last page, a dash however a record
    // garbles it ("205???210").
    let pages = pages.trim();
    let end = pages
        .find(|c: char| !(c.is_alphanumeric() || c == '.'))
        .unwrap_or(pages.len());
    &pages[..end]
}

/// Whether two first pages are the same page: alike but for case, or a
/// supplement's mark written before the number in one and after it in the
/// other. Crossref's Thorax supplement page "53ii" is the "ii53" cited; a
/// record's "12S" is "S12". The mark is a supplement's roman number or
/// "S" only: "12a" is no "a12". A page with its mark and one without
/// ("ii53" and "53", "e123" and "123") are different pages.
pub fn same_page(a: &str, b: &str) -> bool {
    let (a, b) = (a.trim(), b.trim());
    a.eq_ignore_ascii_case(b)
        || supplement_first(a).is_some_and(|a| a.eq_ignore_ascii_case(b))
        || supplement_first(b).is_some_and(|b| b.eq_ignore_ascii_case(a))
}

/// A page with its supplement's mark after the number ("53ii", "12S"),
/// the mark put first ("ii53", "S12").
fn supplement_first(page: &str) -> Option<String> {
    let digits = page.find(|c: char| !c.is_ascii_digit())?;
    let (number, mark) = page.split_at(digits);
    let roman = (1..=4).contains(&mark.len())
        && mark
            .chars()
            .all(|c| matches!(c.to_ascii_lowercase(), 'i' | 'v' | 'x'));
    let supplement = roman || mark.eq_ignore_ascii_case("s");
    (!number.is_empty() && supplement).then(|| format!("{mark}{number}"))
}

/// Volume and first page as a reference gives them, and its pages as
/// written ("762-774", "e1117").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Locator {
    pub volume: Option<String>,
    pub page: Option<String>,
    pub pages: Option<String>,
}

/// Pages as a reference writes them, without the stop after them, nor
/// what's run on to them: a bracket's or a clause's start ("517–528(In",
/// "418-20;quiz") or a link after a stop ("21–29.https://…"). A page's
/// own letters after a stop stay ("232.e1").
fn written(pages: &str) -> Option<String> {
    let pages = pages.trim();
    let run_on = pages.char_indices().find(|&(i, c)| {
        matches!(c, '(' | '[' | ')' | ']' | ';')
            || c == '.'
                && pages[i + 1..]
                    .chars()
                    .take(3)
                    .filter(char::is_ascii_alphabetic)
                    .count()
                    == 3
    });
    let pages = &pages[..run_on.map_or(pages.len(), |(i, _)| i)];
    let pages = pages.trim_end_matches(['.', ',', ';']);
    (!pages.is_empty()).then(|| pages.to_owned())
}

/// The volume and first page in a free-text reference, from the common
/// styles: Vancouver ("2017;376(26):2545-55"), APA ("376(26), 2545–2555",
/// or without an issue "Journal Name, 146, 106274."), Harvard ("376(26),
/// pp. 2545–2555"), Nature ("Nature 530, 484 (2016)"), labelled ("vol.
/// 376, pp. 2545–2555") and a BibTeX entry's fields.
pub(crate) fn locator(text: &str) -> Locator {
    if text.trim_start().starts_with('@') {
        // BibTeX: its fields.
        let pages = bibtex_field(text, "pages");
        let page = pages.as_deref().and_then(page_number);
        return Locator {
            volume: bibtex_field(text, "volume").and_then(|v| volume_number(&v)),
            pages: page
                .is_some()
                .then(|| pages.as_deref().and_then(written))
                .flatten(),
            page,
        };
    }
    let compact = compact(text);
    let tokens: Vec<&str> = compact.split_whitespace().collect();
    if let Some((_, found)) = styled(&tokens) {
        return found;
    }
    // Chicago without pages: "Journal 94, no. 2 (2004)."
    let found = labelled(&tokens);
    if found.page.is_none()
        && let Some(pages) = chapter_pages(&tokens)
    {
        return Locator {
            page: page_number(pages),
            pages: written(pages),
            ..found
        };
    }
    Locator {
        volume: found
            .volume
            .or_else(|| dated_end(&tokens).and_then(|(_, volume)| volume)),
        ..found
    }
}

/// Whether a free-text reference gives an issue with its volume, as a
/// journal's article is cited: Vancouver's "2019;23(5):159-175", APA's
/// "22(2), 3–16", Chicago's "94, no. 2". A book series' volume
/// ("Lecture Notes in Computer Science, vol. 9351") has none.
pub(crate) fn cites_issue(text: &str) -> bool {
    if text.trim_start().starts_with('@') {
        return bibtex_field(text, "number").is_some() && bibtex_field(text, "volume").is_some();
    }
    let compact = compact(text);
    let tokens: Vec<&str> = compact.split_whitespace().collect();
    let Some((i, _)) = styled(&tokens) else {
        return false;
    };
    let token = tokens[i];
    let head = token.split(':').next().unwrap_or(token);
    let head = head.rsplit(';').next().unwrap_or(head);
    let bracketed = head.split_once('(').is_some_and(|(_, rest)| {
        let issue = rest.split(')').next().unwrap_or("");
        !issue.is_empty() && issue.len() <= 8 && !bracketed_year(rest.trim_end_matches([',', '.']))
    });
    bracketed || tokens.get(i + 1).is_some_and(|t| is_label(t, &["no"]))
}

/// Whether a free-text reference gives its volume as a journal's is
/// given, unlabelled before its pages: APA's "Crop Physiology, 35, 1–14",
/// Vancouver's "2015;35:1-14", Harvard's "34, pp. 65–82". A book series'
/// volume is labelled ("Lecture Notes in Computer Science, vol. 9351, pp.
/// 234–241"), as is a book's own ("Volume 58").
pub(crate) fn cites_journal_place(text: &str) -> bool {
    let compact = compact(text);
    let tokens: Vec<&str> = compact.split_whitespace().collect();
    !text.trim_start().starts_with('@') && styled(&tokens).is_some()
}

/// The reference with the spaces that styles put around their separators
/// dropped, so each locator is one token: "2014; 370 : 1402" →
/// "2014;370:1402", "376 (9734)" → "376(9734)". Full-width forms, as
/// Chinese and Japanese text sets its punctuation ("2020， 391： 122001"),
/// are read as their ASCII.
pub(super) fn compact(text: &str) -> String {
    let text = dated_years(text);
    let mut compact = String::with_capacity(text.len());
    for c in text.chars().map(half_width) {
        if c.is_whitespace() && compact.ends_with([';', ':']) {
            continue;
        }
        if c == '(' && compact.trim_end().ends_with(|p: char| p.is_ascii_digit()) {
            let trimmed = compact.trim_end().len();
            compact.truncate(trimmed);
        }
        if matches!(c, ';' | ':') {
            let trimmed = compact.trim_end().len();
            compact.truncate(trimmed);
        }
        // A page label run into its page: "pp.58-63", "p.054433".
        if c.is_ascii_digit() {
            let label = compact
                .rsplit(char::is_whitespace)
                .next()
                .is_some_and(|t| t == "pp." || t == "p.");
            if label {
                compact.push(' ');
            }
        }
        compact.push(c);
    }
    compact
}

/// The reference with a bracketed date's month, season or day dropped
/// for its year, as Chicago dates an issue: "(August, 2007)", "(Aug.
/// 2007)", "(Fall 2007)", "(August 15, 2007)" → "(2007)", so each style
/// finds the bracketed year it looks for.
fn dated_years(text: &str) -> std::borrow::Cow<'_, str> {
    let mut out = String::new();
    let mut rest = text;
    let mut changed = false;
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        let Some(close) = after
            .find([')', '('])
            .filter(|&c| after[c..].starts_with(')'))
        else {
            out.push_str(&rest[..=open]);
            rest = after;
            continue;
        };
        let words: Vec<&str> = after[..close]
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|w| !w.is_empty())
            .collect();
        let dated = words.len() > 1
            && words.last().is_some_and(|y| is_year(y))
            && words[..words.len() - 1].iter().all(|w| {
                let w = w.trim_end_matches('.');
                is_month(w)
                    || ["spring", "summer", "fall", "autumn", "winter"]
                        .iter()
                        .any(|s| s.eq_ignore_ascii_case(w))
                    || w.parse::<u8>().is_ok_and(|d| (1..=31).contains(&d))
            });
        out.push_str(&rest[..=open]);
        if dated {
            out.push_str(words[words.len() - 1]);
            changed = true;
        } else {
            out.push_str(&after[..close]);
        }
        rest = &after[close..];
    }
    if !changed {
        return std::borrow::Cow::Borrowed(text);
    }
    out.push_str(rest);
    std::borrow::Cow::Owned(out)
}

/// A full-width form as its ASCII ("，" → ","), and the ideographic
/// space as a space.
fn half_width(c: char) -> char {
    match c {
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        '\u{3000}' => ' ',
        _ => c,
    }
}

/// A volume without the supplement a record writes in it: "31" of "31
/// Suppl 1".
pub(crate) fn without_supplement(volume: &str) -> &str {
    let at = volume
        .split_once(' ')
        .filter(|(_, rest)| starts_with_ci(rest.trim_start_matches('('), "suppl"))
        .map_or(volume, |(number, _)| number);
    at.trim()
}

/// PubMed's supplement, at the token `i`, "1:S71-S77" of "2017;31 Suppl
/// 1:S71-S77" or "Suppl:S71" of "2017;31 Suppl:S71": the index of the
/// token the volume ends, and the volume.
fn supplement(tokens: &[&str], i: usize) -> Option<(usize, String)> {
    let (head, _) = tokens[i].split_once(':')?;
    let label = |t: &str| {
        let t = t.trim_end_matches('.');
        t.eq_ignore_ascii_case("suppl") || t.eq_ignore_ascii_case("supplement")
    };
    let at = if label(head) {
        i.checked_sub(1)?
    } else if i > 0 && head.len() <= 3 && label(tokens[i - 1]) {
        i.checked_sub(2)?
    } else {
        return None;
    };
    let volume = tokens[at].rsplit(';').next()?;
    volume_number(volume).map(|volume| (at, volume))
}

/// The styled locator among a compacted reference's tokens, with the index
/// of the token it starts at: what comes before it is the journal. The
/// first, but one told by its page range alone ("521:436-444") only where
/// there's no other: a title may hold as much ("Genesis 1:26-28").
pub(super) fn styled(tokens: &[&str]) -> Option<(usize, Locator)> {
    let mut ranged_only = None;
    let at = |volume: String, page: String, pages: &str| Locator {
        volume: Some(volume),
        page: Some(page),
        pages: written(pages),
    };
    for (i, token) in tokens.iter().enumerate() {
        let token = token.trim_end_matches(['.', ',']);
        // Vancouver: [year;]volume[(issue)]:page[-end], with a year, issue
        // or page range to tell it from a time of day ("at 10:30").
        // MLA: volume.issue (year): page[-end], "77.4 (2005): 1321-1373".
        if let Some((head, pages)) = token.split_once(':') {
            let volume = head.rsplit(';').next().unwrap_or(head);
            // GB/T 7714's "Journal, 2020, 391: 122001": the year and its
            // comma before.
            let dated = i > 0 && tokens[i - 1].strip_suffix(',').is_some_and(is_year);
            if let Some((at_volume, volume)) = supplement(tokens, i)
                && let Some(page) = page_number(pages)
            {
                return Some((at_volume, at(volume, page, pages)));
            }
            let surely = head.contains([';', '(']) || dated;
            if (surely || pages.contains(['-', '–', '—']))
                && let (Some(volume), Some(page)) = (
                    volume_number(volume).or_else(|| mla_volume(volume)),
                    page_number(pages),
                )
            {
                let found = (i, at(volume, page, pages));
                if surely {
                    return Some(found);
                }
                ranged_only.get_or_insert(found);
                continue;
            }
        }
        // Harvard labels the pages: "Cell, 144(5), pp. 646-674".
        let labelled_page = is_page_label(tokens.get(i + 1).copied().unwrap_or(""));
        let page_at = if labelled_page { i + 2 } else { i + 1 };
        // Chicago: "Journal 94, no. 2 (2004): 317-321", the issue labelled,
        // the year bracketed before the pages.
        if tokens[i].ends_with(',')
            && let Some(volume) = volume_number(token)
            && tokens.get(i + 1).is_some_and(|t| is_label(t, &["no"]))
            && let Some((head, pages)) = tokens.get(i + 2).and_then(|t| t.split_once(':'))
            && head.split_once('(').is_some_and(|(_, y)| bracketed_year(y))
            && let Some(page) = page_number(pages)
        {
            return Some((i, at(volume, page, pages)));
        }
        // APA: volume(issue), page[–end]
        if tokens[i].ends_with(',')
            && token.contains('(')
            && let Some(volume) = volume_number(token)
            && let Some(page) = tokens.get(page_at).and_then(|p| page_number(p))
        {
            return Some((i, at(volume, page, tokens[page_at])));
        }
        // Running headers, Elsevier's "47 (2016) 797–804" and Nature's
        // "521, 436–444 (2015)": a year in brackets tells them apart.
        let next_page = tokens.get(i + 1).map(|p| p.trim_end_matches(['.', ',']));
        if let Some((volume, year)) = token.split_once('(')
            && bracketed_year(year)
            && let (Some(volume), Some(page)) = (
                volume_number(volume),
                next_page.filter(|p| ranged(p)).and_then(page_number),
            )
        {
            return Some((i, at(volume, page, next_page.unwrap_or_default())));
        }
        // Nature's single page, "Nature 530, 484 (2016)", only right after
        // the journal's word, abbreviated or not ("J. Org. Chem. 101, 6301
        // (1994)"), set off by a comma or not ("J. Phys. Chem. B, 114, 910
        // (2008)"). Physics glues a journal's series letter to its volume:
        // "Phys. Rev. D86, 052001 (2011)".
        let journal_word = |t: &str| {
            let t = t.strip_suffix(',').unwrap_or(t);
            name_word(t.strip_suffix('.').unwrap_or(t))
        };
        if tokens[i].ends_with(',')
            && let Some(volume) = volume_number(token).or_else(|| {
                (i > 0 && name_word(tokens[i - 1].strip_suffix('.').unwrap_or(tokens[i - 1])))
                    .then(|| series_volume(token))
                    .flatten()
            })
            && let Some((pages, year)) = next_page.and_then(|p| p.split_once('('))
            && bracketed_year(year)
            && (ranged(pages) || (i > 0 && journal_word(tokens[i - 1])))
            && let Some(page) = page_number(pages)
        {
            return Some((i, at(volume, page, pages)));
        }
        // ACS: "Mahal, Yarema & Bertozzi. Science 1997, 276, 1125-1128.",
        // the year between the journal and its volume, each with a comma,
        // and no title (as ACS cites a journal's article). Only right after
        // the journal's word, its byline and name all capitalised words
        // (or "et al.", "and", "&"), and with the pages ranged, or ending
        // the reference, or followed by its link.
        let untitled = || {
            tokens[..i].iter().all(|t| {
                t.starts_with(|c: char| c.is_uppercase())
                    || matches!(*t, "&" | "and" | "et" | "al." | "al.,")
            })
        };
        if tokens[i].ends_with(',')
            && is_year(token)
            && i > 0
            && untitled()
            && name_word(tokens[i - 1].strip_suffix('.').unwrap_or(tokens[i - 1]))
            && let Some(volume) = tokens
                .get(i + 1)
                .and_then(|v| v.strip_suffix(','))
                .and_then(volume_number)
                .filter(|v| !is_year(v))
            && let Some(raw) = tokens.get(i + 2)
            && let Some(page) = page_number(raw)
            && (ranged(raw)
                || tokens
                    .get(i + 3)
                    .is_none_or(|t| starts_with_ci(t, "doi") || starts_with_ci(t, "http")))
        {
            return Some((i, at(volume, page, raw)));
        }
        // APA without an issue: "Journal Name, 146, 106274." Bare numbers
        // after commas are common, so only right after a word and its
        // comma (the journal), not a year, and with the page ending the
        // reference or followed by its link, or labelled ("pp.").
        if tokens[i].ends_with(',')
            && let Some(volume) = volume_number(token).filter(|v| !is_year(v))
            && i > 0
            && tokens[i - 1]
                .strip_suffix(',')
                .is_some_and(|w| !w.is_empty() && w.chars().all(char::is_alphabetic))
            && let Some(page) = tokens.get(page_at).and_then(|p| page_number(p))
            && (labelled_page
                || tokens[page_at].ends_with('.')
                || tokens
                    .get(page_at + 1)
                    .is_none_or(|t| starts_with_ci(t, "doi") || starts_with_ci(t, "http")))
        {
            return Some((i, at(volume, page, tokens[page_at])));
        }
    }
    ranged_only
}

/// A chapter's pages in Chicago's edited book: the first range after its
/// editors, set off by a comma or a stop ("In The Book, edited by A.
/// Editor, 659–79. Oxford: OUP, 2004.", wild-2 #613).
fn chapter_pages<'a>(tokens: &[&'a str]) -> Option<&'a str> {
    let edited = tokens
        .windows(2)
        .position(|w| w[0] == "edited" && w[1] == "by")?;
    if !tokens[..edited].contains(&"In") {
        return None;
    }
    tokens[edited + 2..]
        .iter()
        .find(|t| t.ends_with([',', '.']) && ranged(t) && page_number(t).is_some())
        .copied()
}

/// Volume and page labelled as such: "vol. 376, pp. 2545–2555".
fn labelled(tokens: &[&str]) -> Locator {
    let mut found = Locator::default();
    for (i, token) in tokens.iter().enumerate() {
        let label = token.trim_end_matches(['.', ',']).to_ascii_lowercase();
        let next = || tokens.get(i + 1).copied();
        match label.trim_end_matches('.') {
            "vol" | "volume" if found.volume.is_none() => {
                found.volume = next().and_then(|v| volume_number(v.trim_end_matches([',', '.'])));
            }
            "pp" | "p" | "pages" | "page" if found.page.is_none() => {
                found.page = next().and_then(page_number);
                found.pages = found.page.as_ref().and(next()).and_then(written);
            }
            // IEEE's article number, where the page would be: "Art. no. 615".
            "art" if found.page.is_none() && next().is_some_and(|n| is_label(n, &["no"])) => {
                let raw = tokens.get(i + 2).copied();
                found.page = raw.and_then(page_number);
                found.pages = found.page.as_ref().and(raw).and_then(written);
            }
            _ => {}
        }
    }
    found
}

/// "pp." or "p.", before a page.
fn is_page_label(t: &str) -> bool {
    is_label(t, &["pp", "p"])
}

/// A label, one of `labels`, as written: "no.", "Vol.", "pp.,".
pub(super) fn is_label(t: &str, labels: &[&str]) -> bool {
    let t = t.trim_end_matches(['.', ',']);
    labels.iter().any(|l| l.eq_ignore_ascii_case(t))
}

/// Chicago's end, a bracketed year after the journal (and its volume and
/// issue), its links aside: "Journal 94, no. 2 (2004).", "Mind 133
/// (2024).", "eClinicalMedicine (2010).". Where the journal ends, and the
/// volume given.
pub(super) fn dated_end(tokens: &[&str]) -> Option<(usize, Option<String>)> {
    let mut end = tokens.len();
    while end > 0 && is_link(tokens[end - 1]) {
        end -= 1;
    }
    let (number, year) = tokens[..end]
        .last()?
        .trim_end_matches(['.', ','])
        .split_once('(')?;
    if !bracketed_year(year) {
        return None;
    }
    if number.is_empty() {
        return Some((end - 1, None));
    }
    // The volume before a labelled issue: "94, no. 2 (2004)".
    if end >= 3 && is_label(tokens[end - 2], &["no"]) {
        let volume = tokens[end - 3].strip_suffix(',').and_then(volume_number)?;
        return Some((end - 3, Some(volume)));
    }
    // Right after the journal's word: "Psychological Science 5 (1994)".
    let journal = end >= 2 && name_word(tokens[end - 2].trim_end_matches('.'));
    journal.then(|| (end - 1, volume_number(number)))
}

pub(super) fn is_year(w: &str) -> bool {
    w.len() == 4 && w.parse().is_ok_and(|y| PLAUSIBLE_YEARS.contains(&y))
}

pub(crate) fn is_month(w: &str) -> bool {
    const MONTHS: &[&str] = &[
        "jan",
        "feb",
        "mar",
        "apr",
        "may",
        "jun",
        "jul",
        "aug",
        "sep",
        "sept",
        "oct",
        "nov",
        "dec",
        "january",
        "february",
        "march",
        "april",
        "june",
        "july",
        "august",
        "september",
        "october",
        "november",
        "december",
    ];
    MONTHS.iter().any(|m| m.eq_ignore_ascii_case(w))
}

/// "2016)": a year, its bracket closed.
pub(super) fn bracketed_year(s: &str) -> bool {
    s.strip_suffix(')')
        .and_then(|y| y.parse().ok())
        .is_some_and(|y| PLAUSIBLE_YEARS.contains(&y))
}

/// A page range: "797–804".
pub(super) fn ranged(pages: &str) -> bool {
    pages.contains(['-', '–', '—'])
}

/// MLA's volume and issue before the bracketed year: "77.4(2005)" → "77".
fn mla_volume(s: &str) -> Option<String> {
    let (numbers, year) = s.split_once('(')?;
    let (volume, issue) = numbers.split_once('.')?;
    (bracketed_year(year) && is_digits(issue) && issue.len() <= 6)
        .then(|| volume_number(volume))
        .flatten()
}

/// A physics journal's volume with its series' letter ("D83" of "Phys.
/// Rev. D83"): the number.
fn series_volume(s: &str) -> Option<String> {
    let number = s.strip_prefix(|c: char| c.is_ascii_uppercase())?;
    volume_number(number)
}

/// "376" or "376(26)": the volume number.
pub(super) fn volume_number(s: &str) -> Option<String> {
    let volume = s.split('(').next().unwrap_or(s);
    (volume.len() <= 6 && is_digits(volume)).then(|| volume.to_owned())
}

/// "2545-55", "e1234", "S12" or "R3" (a letter for a section or
/// supplement: Nucleic Acids Research's "D1", a review's "R3"), or a
/// supplement's roman number ("ii5", Annals of Oncology's): the first page.
pub(super) fn page_number(s: &str) -> Option<String> {
    let page = first_page(s.trim_end_matches(['.', ',', ';']));
    let roman = page
        .find(|c: char| !matches!(c, 'i' | 'v' | 'x'))
        .filter(|&n| (2..=4).contains(&n))
        .map(|n| &page[n..]);
    let digits = roman.unwrap_or_else(|| {
        page.strip_prefix(|c: char| c.is_ascii_alphabetic())
            .unwrap_or(page)
    });
    (digits.len() <= 8 && is_digits(digits)).then(|| page.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The volume and first page found, the pages as written aside.
    fn placed(text: &str) -> Locator {
        Locator {
            pages: None,
            ..locator(text)
        }
    }

    #[test]
    fn a_supplement_is_not_the_volume_nor_a_title_the_place() {
        for (text, volume, page) in [
            (
                "Castillo R. A study. J Orthop Trauma. 2017;31 Suppl 1:S71-S77.",
                "31",
                "s71",
            ),
            (
                "Peccatori F. Guidelines. Ann Oncol. 2010 May;21 Suppl 5:v100-4.",
                "21",
                "v100",
            ),
            ("Lee A. A study. Chest. 2012;141 Suppl:e24.", "141", "e24"),
            (
                "Smith J. Genesis 1:26-28 and the image of God. J Theol. 2001;52(1):1-20.",
                "52",
                "1",
            ),
            (
                "Roe J. Stroke in England, 2015: 10-year follow-up. Lancet. 2016;388:100-10.",
                "388",
                "100",
            ),
            ("LeCun Y. Deep learning. Nature 521:436-444.", "521", "436"),
        ] {
            let found = placed(text);
            assert_eq!(found.volume.as_deref(), Some(volume), "{text}");
            assert_eq!(found.page.as_deref(), Some(page), "{text}");
        }
        for (volume, alone) in [
            ("31 Suppl 1", "31"),
            ("31 (Suppl 2)", "31"),
            ("B 12", "B 12"),
        ] {
            assert_eq!(without_supplement(volume), alone);
        }
    }

    #[test]
    fn the_pages_are_read_as_written() {
        // #169: the range beside the first page, for a cited-vs-found table.
        for (text, pages) in [
            ("Seymour CW, et al. JAMA. 2016;315(8):762-774.", "762-774"),
            (
                "Meyer, G. (2014). Fibrinolysis. NEJM, 370(15), 1402–1411.",
                "1402–1411",
            ),
            (
                "Hanahan, D. (2011) 'Hallmarks of cancer', Cell, 144(5), pp. 646-674.",
                "646-674",
            ),
            ("Nature, vol. 521, pp. 436-444, 2015", "436-444"),
            ("Injury, Int. J. Care Injured 47 (2016) 797–804", "797–804"),
            (
                "Silver, D. et al. Mastering the game of Go. Nature 530, 484 (2016).",
                "484",
            ),
            ("JAMA. 2014;311(11):e1117.", "e1117"),
            // Not what's run on to them (pages-end side findings).
            ("Int J Surg. 2014;12(5):517–528(In press).", "517–528"),
            (
                "Nurs Educ. 2019;44(1):21–29.https://doi.org/10.1/x",
                "21–29",
            ),
            ("AJN. 2008;108(4):418-20;quiz 421.", "418-20"),
            ("Rev. 2020;12:1–29;updated 2021.", "1–29"),
            ("J Surg. 2019;220(1):226-232.e1.", "226-232.e1"),
            // Chicago's issue dated by month or season, not only year.
            (
                "Chang, C.C. \"Adult Intussusception.\" Journal of Gastroenterology 22, no. 11 (August, 2007): 1767–1771.",
                "1767–1771",
            ),
            (
                "Smith, J. \"A Title.\" Journal of Things 22, no. 11 (Aug. 2007): 1767–71.",
                "1767–71",
            ),
            (
                "Smith, J. \"A Title.\" Journal of Things 22, no. 3 (Fall 2007): 17–30.",
                "17–30",
            ),
            (
                "@article{x, volume = {521}, pages = {436--444}}",
                "436--444",
            ),
        ] {
            assert_eq!(locator(text).pages.as_deref(), Some(pages), "{text}");
        }
        assert_eq!(locator("Smith J. Title. Publisher, 2010.").pages, None);
        // The volume, not the issue, before a month's date (real-1 #978).
        let chicago = "Journal of Gastroenterology 22, no. 11 (August, 2007): 1767–1771.";
        assert_eq!(locator(chicago).volume.as_deref(), Some("22"));
        assert_eq!(locator(chicago).page.as_deref(), Some("1767"));
        // A chapter's pages after its book's editors (wild-2 #613).
        let chapter =
            "Smith, J. \"A Chapter.\" In The Book, edited by A. Editor, 659–79. Oxford: OUP, 2004.";
        assert_eq!(locator(chapter).pages.as_deref(), Some("659–79"));
        assert_eq!(locator(chapter).page.as_deref(), Some("659"));
        assert_eq!(locator(chapter).volume, None);
        // Not without the "In" before the editors.
        let edited = "Essays, edited by A. Editor, 1990-2000. Oxford: OUP.";
        assert_eq!(locator(edited).pages, None);
        // A bracket that isn't a date is left as it is.
        assert_eq!(
            dated_years("Smith (in press) 2007"),
            "Smith (in press) 2007"
        );
    }

    #[test]
    fn locators_from_common_styles() {
        let loc = |v: &str, p: &str| Locator {
            volume: Some(v.into()),
            page: Some(p.into()),
            pages: None,
        };
        assert_eq!(
            placed("Daum RS et al. N Engl J Med 2017;376:2545"),
            loc("376", "2545")
        );
        assert_eq!(
            placed("N Engl J Med. 2014;370(15):1402-11."),
            loc("370", "1402")
        );
        assert_eq!(placed("Lancet. 2010; 376 (9734): 23-32"), loc("376", "23"));
        assert_eq!(
            placed("Meyer, G. (2014). Fibrinolysis. NEJM, 370(15), 1402–1411."),
            loc("370", "1402")
        );
        assert_eq!(
            placed("Nature, vol. 521, pp. 436-444, 2015"),
            loc("521", "436")
        );
        assert_eq!(placed("JAMA. 2014;311(11):e1117."), loc("311", "e1117"));
        assert_eq!(placed("Nature 521:436–444 (2015)"), loc("521", "436"));
        assert_eq!(
            placed("Injury, Int. J. Care Injured 47 (2016) 797–804"),
            loc("47", "797")
        );
        assert_eq!(placed("Nature 521, 436–444 (2015)"), loc("521", "436"));
        // Red team (#102): Nature's single page, Harvard's "pp.", BibTeX.
        assert_eq!(
            placed("Silver, D. et al. Mastering the game of Go. Nature 530, 484 (2016)."),
            loc("530", "484")
        );
        assert_eq!(
            placed("Hanahan, D. (2011) 'Hallmarks of cancer', Cell, 144(5), pp. 646-674."),
            loc("144", "646")
        );
        assert_eq!(
            placed("LeCun, Y. (2015) 'Deep learning', Nature, 521, pp. 436-444."),
            loc("521", "436")
        );
        assert_eq!(
            placed(
                "@article{j, author = {Jumper, John}, title = {Highly accurate {AlphaFold}}, \
                 journal = {Nature}, year = {2021}, volume = {597}, pages = {583--589}}"
            ),
            loc("597", "583")
        );
        // A bracketed year without a page range: no place.
        assert_eq!(placed("Smith 47 (2016) 797 patients"), Locator::default());
        assert_eq!(
            placed("Vaswani 2017. doi:10.48550/arXiv.1706.03762 at 10:30"),
            Locator::default()
        );
        // APA without an issue (#80): a journal, its comma, then numbers.
        assert_eq!(
            placed(
                "Ragusa, A. (2021). Plasticenta. Environmental Science & Technology, 146, 106274."
            ),
            loc("146", "106274")
        );
        assert_eq!(
            placed("Smith, J. (2020). Title. Nature, 521, 436-444. https://doi.org/10.1/x"),
            loc("521", "436")
        );
        // Bare numbers elsewhere are not a place.
        for text in [
            "Smith, J. (2020). Title. Publisher, 2010, 12.",
            "We saw 12, 34 and 56, 78, 90 patients.",
            "Smith, J. (2020). Title. Journal, 146, 106274 and more",
        ] {
            assert_eq!(placed(text), Locator::default(), "{text}");
        }
    }

    #[test]
    fn a_supplement_mark_may_follow_the_page_number() {
        for (a, b) in [
            ("ii53", "53ii"),
            ("53ii", "ii53"),
            ("S12", "12S"),
            ("s12", "12S"),
            ("iv7", "7iv"),
            ("e1117", "E1117"),
            ("1402", "1402"),
        ] {
            assert!(same_page(a, b), "{a} {b}");
        }
        for (a, b) in [
            ("ii53", "53"),
            ("53ii", "53"),
            ("e123", "123"),
            ("123e", "e123"),
            ("12a", "a12"),
            ("ii53", "iii53"),
            ("S12", "12"),
            ("53ii", "54ii"),
            ("ii", "ii"),
        ] {
            assert_eq!(same_page(a, b), a.eq_ignore_ascii_case(b), "{a} {b}");
        }
    }

    /// Title-less references (real-1 #556, #561, #667–#673, #940, #945):
    /// physics' series letter glued to the volume, its comma after the
    /// journal, and GB/T 7714's year before the volume, its punctuation
    /// full-width. Invented places.
    #[test]
    fn untitled_physics_and_chinese_references_give_their_place() {
        let loc = |v: &str, p: &str| (Some(v.to_owned()), Some(p.to_owned()));
        let placed = |text: &str| {
            let found = locator(text);
            (found.volume, found.page)
        };
        for (text, place) in [
            (
                "[3] A. Smith et al., Phys. Rev. D84, 072006 (2012).",
                loc("84", "072006"),
            ),
            (
                "[4] B. Jones et al., Nucl. Instrum. Meth. A822, 152 (2017).",
                loc("822", "152"),
            ),
            (
                "[5] C. Lee et.al., J. Phys. Chem. B., 113, 803 (2009)",
                loc("113", "803"),
            ),
            (
                "[6] D. Wu, Biochim. Biophys. Acta – Biomembranes, 1667, 63 (2005)",
                loc("1667", "63"),
            ),
            (
                "［9］ Li Q， Wang D， et al. J Hazard Mater， 2021， 424： 127147",
                loc("424", "127147"),
            ),
            (
                "［10］ Zhao Y， Chen K. Environ Sci Technol， 2023， 57（27）： 12401",
                loc("57", "12401"),
            ),
            (
                "［15］ Sun R， Hu Y. Int J Environ Res Public Health， 2009， 6 （3）： 98",
                loc("6", "98"),
            ),
        ] {
            assert_eq!(placed(text), place, "{text}");
        }
        // A letter and number not after a journal's word, a time of day
        // after a year without its comma, no bracketed year: no place.
        for text in [
            "Smith J, see D86, 052001 (2011).",
            "Meeting, 2021 at 10:30",
            "Phys. Rev. D86, 052001.",
        ] {
            assert_eq!(placed(text), (None, None), "{text}");
        }
    }

    /// ACS (wild-5 #579–#589): the year between the journal and the volume.
    #[test]
    fn acs_references_give_their_place_after_the_year() {
        let loc = |v: &str, p: &str| (Some(v.to_owned()), Some(p.to_owned()));
        let placed = |text: &str| {
            let found = locator(text);
            (found.volume, found.page)
        };
        for (text, place) in [
            (
                "Mahal, Yarema & Bertozzi. Science 1997, 276, 1125-1128.",
                loc("276", "1125"),
            ),
            (
                "Agard, Prescher & Bertozzi. J. Am. Chem. Soc. 2004, 126, 15046-15047.",
                loc("126", "15046"),
            ),
            (
                "Baskin et al. PNAS 2007, 104, 16793-16797.",
                loc("104", "16793"),
            ),
            // A single page, ending the reference.
            (
                "Blackman, Royzen & Fox, JACS 2008, 130, 13518",
                loc("130", "13518"),
            ),
            (
                "Fox. Org. Lett. 2008, 10, 2001. doi:10.1/x",
                loc("10", "2001"),
            ),
        ] {
            assert_eq!(placed(text), place, "{text}");
        }
        // Not after a word with a comma (a publisher's), nor numbers that
        // run on, nor a year where the volume would be; nor after a title.
        for text in [
            "Saliba, M. et al. Rubidium incorporation. Science 2016, 354, 206–209.",
            "Smith J. Title. Oxford, 2010, 12, 34-56.",
            "Smith J. Science 2004, 12, 34 patients were seen.",
            "Smith J. Science 2004, 2005, 34-56.",
        ] {
            assert_eq!(placed(text), (None, None), "{text}");
        }
    }
}
