//! A PDF reader's slips inside words, read past when text is compared:
//! accents set beside their letters ("Hy¨vonsalo"), initials run into a
//! family name (`RossiF`).

/// Accents a PDF's reader set apart from their letters, as spacing
/// characters: "Hy¨vonsalo", "Bergst¨rom" (real-1 #1032), the diaeresis
/// beside the letter it belongs over, not on it.
const LOOSE_ACCENTS: &[char] = &['\u{A8}', '\u{2C6}', '\u{2C7}', '\u{2DA}', '\u{2DC}'];

/// Whether `c`, at byte `at` of `s`, is a [`LOOSE_ACCENTS`] accent between
/// two letters: part of the word, as its letter's accent is.
pub(super) fn loose_accent(s: &str, at: usize, c: char) -> bool {
    LOOSE_ACCENTS.contains(&c)
        && s[..at].chars().next_back().is_some_and(char::is_alphabetic)
        && s[at + c.len_utf8()..]
            .chars()
            .next()
            .is_some_and(char::is_alphabetic)
}

/// `s` without its [`loose_accent`]s.
pub(super) fn without_loose_accents(s: &str) -> std::borrow::Cow<'_, str> {
    if !s.contains(LOOSE_ACCENTS) {
        return std::borrow::Cow::Borrowed(s);
    }
    s.char_indices()
        .filter(|&(at, c)| !loose_accent(s, at, c))
        .map(|(_, c)| c)
        .collect()
}

/// How many capitals end `written`, a name with initials run into it
/// (`RossiF`, `LeeKW`, `ChenXY`): one to three ASCII capitals after a
/// lowercase letter, the word before them capitalised and at least two
/// letters long.
pub(super) fn glued_initials(written: &str) -> Option<usize> {
    let n = written.len()
        - written
            .trim_end_matches(|c: char| c.is_ascii_uppercase())
            .len();
    let stem = &written[..written.len() - n];
    ((1..=3).contains(&n)
        && stem.chars().count() >= 2
        && stem.starts_with(char::is_uppercase)
        && stem.chars().skip(1).all(char::is_lowercase))
    .then_some(n)
}
