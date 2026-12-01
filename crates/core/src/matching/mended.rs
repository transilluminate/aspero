//! A reference's text mended before it is compared with a record: the
//! breaks a printed page leaves in its words when it is read as text.
//! - A word broken at a line's end ("Com-parison", "fic- tion", "cor
//!   relation") is joined where the other side has it whole
//!   ([`rejoin_broken`]).
//! - An accent set apart from its letter ("Ramı ´rez", "Gonc¸alo",
//!   "Rodr� ıguez") is taken out, so the name reads as its letters
//!   ([`detached_accents_out`]).

use std::collections::HashSet;

use super::text::{spanned_words, words};
use crate::publication;
use crate::work::{Person, Work};

/// A reference's text as it is compared with `work`: a BibTeX entry's
/// accents read as letters (`Veli{\v{c}}kovi{\'c}`), and a page's set
/// apart from them ([`detached_accents_out`]); acronyms of the record's
/// title's words read as its words ("LLMs"); and its words broken at a
/// line's end joined where the record's title or byline has them whole
/// ([`rejoin_broken`]).
pub(super) fn claim_text(text: &str, work: &Work) -> String {
    let t = if text.trim_start().starts_with('@') {
        publication::delatex(text)
    } else {
        detached_accents_out(text).unwrap_or_else(|| text.to_owned())
    };
    let t = work
        .title
        .as_deref()
        .and_then(|title| super::acronyms::expand_acronyms(&t, title))
        .unwrap_or(t);
    let names = work.authors.iter().filter_map(Person::display_name);
    let whole = work
        .title
        .iter()
        .cloned()
        .chain(names)
        .collect::<Vec<_>>()
        .join(" ");
    rejoin_broken(&t, &whole).unwrap_or(t)
}

/// A title given apart, its words broken at a line's end joined where the
/// record's title has them whole.
pub(super) fn claimed_title(claimed: &str, work: &Work) -> String {
    work.title
        .as_deref()
        .and_then(|title| rejoin_broken(claimed, title))
        .unwrap_or_else(|| claimed.to_owned())
}

/// A record's title with a word it breaks that the citation (`cited`)
/// gives whole joined ("non-communicable" for "noncommunicable").
pub(super) fn record_title(title: String, cited: Option<&str>) -> String {
    cited
        .and_then(|c| rejoin_broken(&title, c))
        .unwrap_or(title)
}

/// Parts a broken word is read as, at most: "Oto-rhino-laryngology".
const MAX_PARTS: usize = 3;

/// `text` with each word it breaks at a line's end joined ("Com-parison",
/// "fic- tion", "Lin-ear", "cor relation"), where joined it is a word of
/// `other` (a record's title, or a reference) that `other` doesn't give
/// broken the same way: a reading's break, not a compound word ("Pre-
/// eclampsia" for "Preeclampsia" is one spelling of the other). `None`
/// when nothing is joined.
pub(super) fn rejoin_broken(text: &str, other: &str) -> Option<String> {
    let other_words = words(other);
    // Not a word markup glued to the next ("beaverCastor"): no word to
    // join to.
    let glued = |w: &str| {
        w.chars()
            .zip(w.chars().skip(1))
            .any(|(a, b)| a.is_lowercase() && b.is_uppercase())
    };
    let whole: HashSet<String> = spanned_words(other)
        .into_iter()
        .filter(|(_, span)| !glued(&other[span.clone()]))
        .map(|(w, _)| w)
        .collect();
    let spans = spanned_words(text);
    // Whether the words `from..=to` stand as one run in `other` already.
    let given = |from: usize, to: usize| {
        let run: Vec<&str> = spans[from..=to].iter().map(|(w, _)| w.as_str()).collect();
        other_words
            .windows(run.len())
            .any(|window| window.iter().map(String::as_str).eq(run.iter().copied()))
    };
    // A break between two parts: a hyphen, maybe a space after it; or one
    // space alone between two words of letters, three or more each ("cor
    // relation"), not a symbol's parts set apart ("IP 3", "p p").
    let letters = |w: &str| w.chars().count() >= 3 && w.chars().all(char::is_alphabetic);
    let broken = |i: usize| {
        let gap = &text[spans[i].1.end..spans[i + 1].1.start];
        match gap.strip_prefix(['-', '‐', '\u{ad}', '¬']) {
            Some(rest) => rest.is_empty() || rest == " " || rest == "\n",
            None => (gap == " " || gap == "\n") && letters(&spans[i].0) && letters(&spans[i + 1].0),
        }
    };
    let mut out = String::with_capacity(text.len());
    let mut copied = 0;
    let mut i = 0;
    while i < spans.len() {
        let joined_to = (i + 1..spans.len().min(i + MAX_PARTS))
            .take_while(|&j| broken(j - 1))
            .filter(|&j| {
                let joined: String = spans[i..=j].iter().map(|(w, _)| w.as_str()).collect();
                whole.contains(&joined) && !given(i, j)
            })
            .last();
        match joined_to {
            Some(j) => {
                out.push_str(&text[copied..spans[i].1.start]);
                for (_, span) in &spans[i..=j] {
                    out.push_str(&text[span.clone()]);
                }
                copied = spans[j].1.end;
                i = j + 1;
            }
            None => i += 1,
        }
    }
    (copied > 0).then(|| {
        out.push_str(&text[copied..]);
        out
    })
}

/// Accents a page's text may set apart from their letters, as spacing
/// marks, or as a replacement character where the font's was lost.
const DETACHED: &[char] = &[
    '\u{b4}', '\u{a8}', '\u{b8}', '\u{2d8}', '`', '\u{2c6}', '\u{2dc}', '\u{2c7}', '\u{2da}',
    '\u{2dd}', '\u{2d9}', '\u{2db}', '\u{fffd}',
];

/// `text` with each accent set apart from its letter taken out, and the
/// word it broke joined: "Ramı ´rez" reads "Ramirez", "Gonc¸alo"
/// "Goncalo", "Ma ¨ kela ¨" "Makela", "Rodr� ıguez" "Rodriguez".
/// A dotless "ı" beside one is the "i" the accent sat on. Only between a
/// letter and a small letter, or after a word's last letter; a quote
/// opened with two grave accents isn't one. `None` when there is none.
pub(super) fn detached_accents_out(text: &str) -> Option<String> {
    if !text.contains(DETACHED) {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut changed = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if DETACHED.contains(&c) {
            // The letter before it, a space between at most.
            let before = {
                let mut back = out.chars().rev();
                match back.next() {
                    Some(' ') => back.next(),
                    last => last,
                }
            };
            let after_at = if chars.get(i + 1) == Some(&' ') {
                i + 2
            } else {
                i + 1
            };
            let after = chars.get(after_at).copied();
            let marks_next = |c: Option<char>| c.is_some_and(|c| DETACHED.contains(&c));
            let letter_before = before.is_some_and(char::is_alphabetic);
            // Not an apostrophe set so ("women´s", "don´t").
            let apostrophe = matches!(c, '\u{b4}' | '`')
                && !out.ends_with(' ')
                && after_at == i + 1
                && matches!(after, Some('s' | 't'))
                && !chars.get(i + 2).is_some_and(|c| c.is_alphabetic());
            let small_after = after.is_some_and(char::is_lowercase) && !apostrophe;
            let word_end = after.is_none_or(|c| matches!(c, ',' | '.' | ';' | ')' | ' '));
            if letter_before
                && !marks_next(chars.get(i + 1).copied())
                && !matches!(chars.get(i.wrapping_sub(1)), Some('`'))
                && !apostrophe
                && (small_after || (word_end && c != '`'))
            {
                if out.ends_with(' ') {
                    out.pop();
                }
                if out.ends_with('ı') {
                    out.pop();
                    out.push('i');
                }
                changed = true;
                if small_after {
                    i = after_at;
                    if chars[i] == 'ı' {
                        out.push('i');
                        i += 1;
                    }
                } else {
                    i += 1;
                }
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    changed.then_some(out)
}
