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

/// The Latin letter a Cyrillic or Greek one at byte `at` of `s` stands
/// for, if it's one that looks the same and the word it's in has a Latin
/// letter too: a slip of a keyboard or an OCR, "Perоzo" with a Cyrillic
/// "о" (real-2 #540). A word all Cyrillic or Greek is as written.
pub(super) fn latin_twin(s: &str, at: usize, c: char) -> Option<char> {
    let twin = match c {
        'а' => 'a',
        'е' => 'e',
        'о' | 'ο' => 'o',
        'р' | 'ρ' => 'p',
        'с' => 'c',
        'у' => 'y',
        'х' | 'χ' => 'x',
        'і' | 'ι' => 'i',
        'ј' => 'j',
        'ѕ' => 's',
        'А' | 'Α' => 'A',
        'В' | 'Β' => 'B',
        'Е' | 'Ε' => 'E',
        'К' | 'Κ' => 'K',
        'М' | 'Μ' => 'M',
        'Н' | 'Η' => 'H',
        'О' | 'Ο' => 'O',
        'Р' | 'Ρ' => 'P',
        'С' => 'C',
        'Т' | 'Τ' => 'T',
        'Х' | 'Χ' => 'X',
        'І' | 'Ι' => 'I',
        'Ј' => 'J',
        'Ѕ' => 'S',
        'Ζ' => 'Z',
        'Ν' => 'N',
        _ => return None,
    };
    let word = |c: &char| c.is_alphabetic();
    let latin = s[..at]
        .chars()
        .rev()
        .take_while(word)
        .any(|c| c.is_ascii_alphabetic())
        || s[at + c.len_utf8()..]
            .chars()
            .take_while(word)
            .any(|c| c.is_ascii_alphabetic());
    latin.then_some(twin)
}

/// `s` with its [`latin_twin`]s for the letters that have one.
pub(super) fn with_latin_twins(s: &str) -> std::borrow::Cow<'_, str> {
    if s.is_ascii() {
        return std::borrow::Cow::Borrowed(s);
    }
    let twins: Vec<(usize, char)> = s
        .char_indices()
        .filter_map(|(at, c)| latin_twin(s, at, c).map(|t| (at, t)))
        .collect();
    if twins.is_empty() {
        return std::borrow::Cow::Borrowed(s);
    }
    s.char_indices()
        .map(|(at, c)| twins.iter().find(|(t, _)| *t == at).map_or(c, |&(_, t)| t))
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
