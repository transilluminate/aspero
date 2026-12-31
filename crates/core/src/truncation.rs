//! Truncated words in a search: `ventilat*` for ventilation, ventilator
//! and the rest, as people who write systematic searches use it.
//!
//! A `*` truncates the word before it when that word has three letters or
//! more (digits count, but not alone) and ends there. Any other `*` is
//! text, as in a title: `HLA-B*27`, `A* search`, `C*-algebras`, a lone
//! `*`. Only the word cut short is truncated: `anti-inflam*` is `anti`
//! and `inflam*`, as sources split words at a hyphen and would find
//! nothing for the two together.
//!
//! Sources differ in what they do with one, so a source either obeys it
//! ([`Capabilities::search_truncation`](crate::Capabilities::search_truncation))
//! or refuses it with a reason
//! ([`RefusalReason::Truncation`](crate::RefusalReason::Truncation)): the
//! stem alone, hardly ever a word, is never searched for in its place.

use crate::query::{Term, TermField};

/// Fewest letters before a `*` that truncates (OpenAlex takes no fewer).
const MIN_STEM: usize = 3;

/// A stretch of a search term.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Piece<'a> {
    /// Text with no truncated word in it.
    Words(&'a str),
    /// A truncated word, without its `*`.
    Stem(&'a str),
}

/// `text` in stretches, its truncated words apart. Stretches without a
/// letter or digit are left out.
pub fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut out = Vec::new();
    let mut from = 0;
    for (star, _) in text.match_indices('*') {
        let Some(stem) = stem_before(text, star) else {
            continue;
        };
        // What joined it to the word before (a hyphen, a bracket) goes.
        let before = &text[from..stem];
        let before = before.trim_end_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace());
        if has_word(before) {
            out.push(Piece::Words(before));
        }
        out.push(Piece::Stem(&text[stem..star]));
        from = star + 1;
    }
    let rest = &text[from..];
    if has_word(rest) {
        out.push(Piece::Words(rest));
    }
    out
}

/// Whether `text` holds a truncated word.
pub fn truncates(text: &str) -> bool {
    text.match_indices('*')
        .any(|(star, _)| stem_before(text, star).is_some())
}

/// A word with a wildcard inside it (`wom?n`, `randomi*ed`), which no
/// search here obeys, without the punctuation around it. A `?` or `*`
/// between letters is hardly ever text; after fewer than three, a `*` is
/// (`A*STAR`), and so is all of a link.
pub fn wildcard_inside(text: &str) -> Option<&str> {
    text.split_whitespace()
        .filter(|word| !word.contains("://"))
        .find_map(|word| {
            let (at, _) = word.char_indices().find(|(i, c)| {
                let (before, after) = (&word[..*i], &word[i + c.len_utf8()..]);
                let inside =
                    before.ends_with(char::is_alphabetic) && after.starts_with(char::is_alphabetic);
                match c {
                    '?' => inside,
                    '*' => inside && run_before(word, *i).chars().count() >= MIN_STEM,
                    _ => false,
                }
            })?;
            let part = |c: char| c.is_alphanumeric() || matches!(c, '*' | '?' | '-' | '\'' | '’');
            let from = word[..at].trim_end_matches(part).len();
            let to = word.len() - word[at..].trim_start_matches(part).len();
            Some(word[from..to].trim_matches(|c: char| !c.is_alphanumeric() && c != '*'))
        })
}

impl Term {
    /// Whether it is words holding a truncated one. Identifiers and author
    /// ids are never words: a DOI may hold a `*`.
    pub fn truncated(&self) -> bool {
        self.is_words() && truncates(&self.value)
    }

    pub(crate) fn is_words(&self) -> bool {
        !matches!(self.field, TermField::AuthorId | TermField::Identifier)
    }
}

fn has_word(s: &str) -> bool {
    s.chars().any(char::is_alphanumeric)
}

/// The letters and digits just before `at`.
fn run_before(text: &str, at: usize) -> &str {
    let head = &text[..at];
    let start = head
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_alphanumeric())
        .last()
        .map_or(at, |(i, _)| i);
    &head[start..]
}

/// Where the word truncated by the `*` at `star` starts, if it is one.
fn stem_before(text: &str, star: usize) -> Option<usize> {
    let stem = run_before(text, star);
    let ends = text[star..]
        .trim_start_matches('*')
        .chars()
        .next()
        .is_none_or(|c| !c.is_alphanumeric() && c != '-');
    (ends && stem.chars().count() >= MIN_STEM && stem.chars().any(char::is_alphabetic))
        .then(|| star - stem.len())
}

#[cfg(test)]
mod tests {
    use super::Piece::{Stem, Words};
    use super::*;

    #[test]
    fn a_star_after_three_letters_truncates() {
        assert_eq!(pieces("ventilat*"), [Stem("ventilat")]);
        assert_eq!(
            pieces("mechanical ventilat* sedation"),
            [Words("mechanical "), Stem("ventilat"), Words(" sedation")]
        );
        assert_eq!(
            pieces("ventilat*, oxygen*/sedat*"),
            [Stem("ventilat"), Stem("oxygen"), Stem("sedat")]
        );
        assert_eq!(pieces("(naïv*)"), [Stem("naïv")]);
        assert_eq!(pieces("rat**"), [Stem("rat")]);
        // Only the last part: sources split the word at its hyphen.
        assert_eq!(pieces("anti-inflam*"), [Words("anti"), Stem("inflam")]);
        assert_eq!(pieces("DRB1*"), [Stem("DRB1")]);
    }

    #[test]
    fn any_other_star_is_text() {
        for text in [
            "HLA-B*27",
            "HLA-B*57:01 screening",
            "A* search",
            "Simple C*-algebras",
            "A*STAR",
            "p < 0.001*",
            "covid-19*",
            "ve*",
            "*ventilation",
            "sepsis",
            "What is sepsis?",
        ] {
            assert!(!truncates(text), "{text}");
            assert_eq!(pieces(text), [Words(text)]);
        }
        assert_eq!(pieces("* ("), []);
    }

    #[test]
    fn wildcards_inside_a_word_are_told_apart_from_text() {
        assert_eq!(wildcard_inside("health of wom?n"), Some("wom?n"));
        assert_eq!(wildcard_inside("randomi*ed trial"), Some("randomi*ed"));
        // The word alone, as written.
        assert_eq!(wildcard_inside("(sepsis/wom?n's?), x"), Some("wom?n's"));
        assert_eq!(wildcard_inside("“na?ve-like”"), Some("na?ve-like"));
        for text in [
            "What is sepsis?",
            "Sepsis? A review",
            "A*STAR",
            "HLA-B*27",
            "ventilat*",
            "https://example.org/a?b=c",
        ] {
            assert_eq!(wildcard_inside(text), None, "{text}");
        }
    }
}
