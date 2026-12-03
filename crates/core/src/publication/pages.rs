//! A page range's last page, to tell a citation that ends where the work
//! does from one that ends elsewhere ([`other_end`]).

use crate::work::PLAUSIBLE_YEARS;

/// The last pages of a cited range and the work's, when they differ: as
/// numbers, with the first page's letter where it has one ("L279").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ends {
    /// The citation's last page, abbreviation expanded ("436-50": "450").
    pub cited: String,
    /// The work's.
    pub record: String,
}

/// "it ends 444, not 450": the work's last page, then the citation's.
impl std::fmt::Display for Ends {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "it ends {}, not {}", self.record, self.cited)
    }
}

/// The last pages of `cited` and `record` (both ranges starting on the same
/// page), when they differ: "436-450" against "436-444". An abbreviated
/// end page is the whole number ("436-44" is 444, "198-02" 202), any dash
/// a range's ("2940–52", "205???210"), a supplement's or section's mark no
/// difference ("L263-280", "M146–M156"), and a Cell-style record's online
/// pages after its print range set aside ("226-232.e1" ends 232).
///
/// None where either has no last page to compare: a single page, an
/// online page or article number ("e1117"), more pages after the range
/// ("418-20; quiz 421", "2940-52; discussion 2952", "1113-8, 1123"),
/// or a range that runs backwards.
pub fn other_end(cited: &str, record: &str) -> Option<Ends> {
    let (cited, record) = (range(cited)?, range(record)?);
    (cited.first == record.first && cited.last != record.last).then(|| Ends {
        cited: cited.end(),
        record: record.end(),
    })
}

/// Whether `text` continues the `pages` read from it with more pages: a
/// split range ("1113-8, 1123", read as "1113-8"), a quiz's or a
/// discussion's ("418-20; quiz 421", "1024-40; discussion 1040-1"). Then
/// the range read isn't where the citation ends. A year after the pages
/// ("pp. 436-444, 2015") is no more pages.
pub fn more_pages_after(pages: &str, text: &str) -> bool {
    let Some(at) = text.find(pages) else {
        return false;
    };
    let after = text[at + pages.len()..].trim_start();
    let Some(after) = after.strip_prefix([',', ';']) else {
        return false;
    };
    let after = after.trim_start();
    let word = after
        .find(|c: char| !c.is_alphabetic())
        .unwrap_or(after.len());
    let (word, number) = (&after[..word], after[word..].trim_start());
    let digits = number
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(number.len());
    if digits == 0 {
        return false;
    }
    if word.is_empty() {
        !number[..digits]
            .parse::<i16>()
            .is_ok_and(|year| PLAUSIBLE_YEARS.contains(&year))
    } else {
        PAGES_AFTER.iter().any(|w| word.eq_ignore_ascii_case(w))
    }
}

/// Pages an article's range may be followed by, named: "; quiz 421".
const PAGES_AFTER: [&str; 4] = ["quiz", "discussion", "erratum", "suppl"];

/// A range's first and last page numbers, and the letters before its
/// first ("L" of "L263-L279").
struct Range {
    mark: String,
    first: u64,
    last: u64,
}

impl Range {
    /// The last page as written out: "279", "L279".
    fn end(&self) -> String {
        format!("{}{}", self.mark, self.last)
    }
}

/// Dashes, as written and as records garble them ("205???210").
fn is_dash(c: char) -> bool {
    matches!(c, '-' | '–' | '—' | '‒' | '−' | '‐' | '‑' | '―' | '?')
}

fn range(pages: &str) -> Option<Range> {
    let pages = pages.trim();
    let pages = ["pp.", "pp", "p.", "pages"]
        .iter()
        .find_map(|label| {
            pages
                .get(..label.len())
                .filter(|head| head.eq_ignore_ascii_case(label))
                .map(|_| &pages[label.len()..])
        })
        .unwrap_or(pages)
        .trim_start();
    let (mark, first, rest) = page(pages)?;
    // An online page or article number ("e1117", "e1-e10"): not printed
    // pages.
    if mark.eq_ignore_ascii_case("e") {
        return None;
    }
    let rest = rest.trim_start();
    let dashes = rest.len() - rest.trim_start_matches(is_dash).len();
    if dashes == 0 {
        return None;
    }
    let (last_mark, last, rest) = page(rest[dashes..].trim_start())?;
    if !(last_mark.is_empty() || last_mark.eq_ignore_ascii_case(mark)) {
        return None;
    }
    if !ended(rest) {
        return None;
    }
    let number = |digits: &str| digits.parse::<u64>().ok();
    let (start, end) = (number(first)?, number(last)?);
    let end = if last.len() < first.len() {
        // "436-44": the first page's leading digits, carried a place over
        // where that would end before the start ("198-02" is 202).
        let expanded = number(&format!("{}{last}", &first[..first.len() - last.len()]))?;
        if expanded < start {
            expanded + 10u64.checked_pow(u32::try_from(last.len()).ok()?)?
        } else {
            expanded
        }
    } else {
        end
    };
    (end >= start).then(|| Range {
        mark: mark.to_owned(),
        first: start,
        last: end,
    })
}

/// A page: its leading letters ("L", "ii", "S"), its number, and what
/// follows, past a supplement's mark after the number ("53ii", "12S").
fn page(text: &str) -> Option<(&str, &str, &str)> {
    let letters = text
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    if letters > 4 {
        return None;
    }
    let (mark, rest) = text.split_at(letters);
    let digits = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    if digits == 0 || digits > 8 {
        return None;
    }
    let (number, rest) = rest.split_at(digits);
    let suffix = rest
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(rest.len());
    let supplement = (1..=4).contains(&suffix)
        && (rest[..suffix].eq_ignore_ascii_case("s")
            || rest[..suffix]
                .chars()
                .all(|c| matches!(c.to_ascii_lowercase(), 'i' | 'v' | 'x')));
    let rest = if supplement { &rest[suffix..] } else { rest };
    Some((mark, number, rest))
}

/// Whether what follows a range's last page ends it: nothing but a stop,
/// a Cell-style record's online pages (".e1"), or words a reader left
/// on it ("(In", ".https…") — not more pages ("; quiz 421", ", 1123",
/// "; discussion 2952").
fn ended(rest: &str) -> bool {
    let rest = rest.trim().trim_end_matches(['.', ',', ';', ')', ']']);
    if rest.is_empty() {
        return true;
    }
    let lower = rest.to_ascii_lowercase();
    if lower
        .strip_prefix(".e")
        .is_some_and(|e| e.starts_with(|c: char| c.is_ascii_digit()))
    {
        return true;
    }
    if rest.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        // "12a": another page, not this one ended.
        return false;
    }
    !(lower.contains(|c: char| c.is_ascii_digit()) || PAGES_AFTER.iter().any(|w| lower.contains(w)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ends(cited: &str, record: &str) -> Option<(String, String)> {
        other_end(cited, record).map(|e| (e.cited, e.record))
    }

    fn differ(cited: &str, record: &str, c: &str, r: &str) {
        assert_eq!(
            ends(cited, record),
            Some((c.to_owned(), r.to_owned())),
            "{cited} / {record}"
        );
    }

    #[test]
    fn abbreviated_end_pages_are_the_whole_number() {
        for (cited, record) in [
            ("436-44", "436-444"),
            ("1352-60", "1352-1360"),
            ("2545-55", "2545–2555"),
            ("198-02", "198-202"),
            ("2940–52", "2940-2952"),
            ("pp. 436–444", "436-444"),
            ("436--444", "436-444"),
            ("205???210", "205-210"),
            ("M146-56", "M146-M156"),
            ("L263–L279", "L263-279"),
            ("ii53-60", "ii53-ii60"),
            ("53ii-60ii", "53ii-60ii"),
        ] {
            assert_eq!(ends(cited, record), None, "{cited} / {record}");
        }
    }

    #[test]
    fn a_different_last_page_is_told() {
        let ends = other_end("436-50", "436-444").map(|e| e.to_string());
        assert_eq!(ends.as_deref(), Some("it ends 444, not 450"));
        differ("436-450", "436-444", "450", "444");
        differ("436-50", "436-444", "450", "444");
        differ("2940–2952", "2940-2953", "2952", "2953");
        differ("463–8", "463-478", "468", "478");
        differ("L263–L280", "L263-L279", "L280", "L279");
        differ("M146–M156", "M146-M157", "M156", "M157");
    }

    #[test]
    fn pages_after_the_range_are_seen_in_the_text() {
        let after = |pages, text| more_pages_after(pages, text);
        assert!(after("1113-8", "Ann X. 2010;9(4):1113-8, 1123."));
        assert!(after("418-20", "J Y. 2012;5:418-20; quiz 421."));
        assert!(after(
            "1024-40",
            "Respir Care. 2006;51(9):1024-40; discussion 1040-1."
        ));
        assert!(!after("436-444", "Nature, vol. 521, pp. 436-444, 2015."));
        assert!(!after(
            "436-44",
            "Nature. 2015;521:436-44. doi:10.1038/nature14539"
        ));
        assert!(!after(
            "436–444",
            "Nature, 521, 436–444, https://doi.org/10.1038/nature14539"
        ));
        assert!(!after("436-44", "elsewhere"));
    }

    #[test]
    fn online_pages_and_article_numbers_are_set_aside() {
        // A Cell-style record's online pages after its print range.
        assert_eq!(ends("226-32", "226-232.e1"), None);
        differ("226-30", "226-232.e5", "230", "232");
        // Online pages and article numbers: nothing to compare.
        assert_eq!(ends("e1117", "e1117"), None);
        assert_eq!(ends("e1-e10", "e1-e12"), None);
        assert_eq!(ends("106274", "106274"), None);
    }

    #[test]
    fn without_a_last_page_there_is_nothing_to_compare() {
        assert_eq!(ends("436", "436-444"), None);
        assert_eq!(ends("436-444", "436"), None);
        // More pages after the range: its last page isn't the article's.
        assert_eq!(ends("418-20;quiz", "418-421"), None);
        assert_eq!(ends("1024-40; discussion 1040-1", "1024-1041"), None);
        assert_eq!(ends("2940-52; discussion 2952", "2940-2953"), None);
        assert_eq!(ends("1113-8, 1123", "1113-1123"), None);
        assert_eq!(ends("21–29.https://doi.org/10.1/x", "21-30"), None);
        // A range that runs backwards, or starts elsewhere.
        assert_eq!(ends("450-436", "450-460"), None);
        assert_eq!(ends("437-450", "436-444"), None);
        // Words a reader left on the range.
        differ("517–528(In", "517-530", "528", "530");
    }
}
