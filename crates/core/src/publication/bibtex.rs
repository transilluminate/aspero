//! A BibTeX entry pasted as a reference: its fields, and its accents read as
//! letters.

/// BibTeX's accents and special letters as the letters they mark, the
/// accent dropped (names and titles are compared folded):
/// `Micha{\"e}l` is "Michael", `Veli{\v{c}}kovi{\'c}` "Velickovic",
/// `Tr{\k{e}}bacz` "Trebacz", `\ss` "ss", `\&` "&". Braces stay.
pub(crate) fn delatex(text: &str) -> String {
    const ACCENTS: &str = "\"'`^~=.vkcuHrdbt";
    const LETTERS: &[(&str, &str)] = &[
        ("ss", "ss"),
        ("aa", "a"),
        ("AA", "A"),
        ("ae", "ae"),
        ("AE", "AE"),
        ("oe", "oe"),
        ("OE", "OE"),
        ("o", "o"),
        ("O", "O"),
        ("l", "l"),
        ("L", "L"),
        ("i", "i"),
        ("j", "j"),
    ];
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        // A letter's group, its braces dropped too: `{\"e}`, `{\v{c}}`.
        if chars[i] == '{' && chars.get(i + 1) == Some(&'\\') {
            let mut depth = 0usize;
            let close = (i..chars.len().min(i + 12)).find(|&j| {
                match chars[j] {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                depth == 0
            });
            if let Some(close) = close {
                let inner: String = chars[i + 1..close].iter().collect();
                let letter = delatex(&inner);
                if !letter.contains(['\\', '{', '}']) && letter.chars().count() <= 2 {
                    out.push_str(&letter);
                    i = close + 1;
                    continue;
                }
            }
        }
        if chars[i] != '\\' || i + 1 >= chars.len() {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let next = chars[i + 1];
        let word: String = chars[i + 1..]
            .iter()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        if let Some((_, letter)) = LETTERS.iter().find(|(name, _)| *name == word) {
            out.push_str(letter);
            i += 1 + word.len();
        } else if ACCENTS.contains(next) && (!next.is_ascii_alphabetic() || word.len() == 1) {
            // The accent, then its letter: bare or in braces.
            i += 2;
            while chars.get(i) == Some(&' ') {
                i += 1;
            }
            if chars.get(i) == Some(&'{') {
                i += 1;
                while let Some(&c) = chars.get(i) {
                    i += 1;
                    if c == '}' {
                        break;
                    }
                    out.push(c);
                }
            } else if let Some(&c) = chars.get(i) {
                out.push(c);
                i += 1;
            }
        } else if !next.is_ascii_alphabetic() {
            // An escaped character: `\&`, `\%`.
            out.push(next);
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// `text` without LaTeX's formatting, what it formats kept:
/// `\textit{Escherichia coli}` and `{\it Escherichia coli}` name the
/// species alone, and `H$_2$O` is `H2O`, as records write it. Only these
/// commands: another's name may be all that says what was meant.
pub fn unformatted(text: &str) -> std::borrow::Cow<'_, str> {
    /// What each formats is in braces after it.
    const WRAPPING: &[&str] = &[
        "emph",
        "enquote",
        "ensuremath",
        "mathbf",
        "mathit",
        "mathrm",
        "mathsf",
        "mbox",
        "mkbibemph",
        "mkbibitalic",
        "text",
        "textbf",
        "textit",
        "textmd",
        "textnormal",
        "textrm",
        "textsc",
        "textsf",
        "textsl",
        "textsubscript",
        "textsuperscript",
        "texttt",
        "textup",
        "uline",
        "underline",
    ];
    /// Each formats the rest of its group.
    const SWITCHES: &[&str] = &[
        "bf",
        "bfseries",
        "em",
        "it",
        "itshape",
        "normalfont",
        "protect",
        "rm",
        "sc",
        "scshape",
        "sf",
        "sl",
        "slshape",
        "tt",
        "upshape",
    ];
    /// The longest script in dollars read, in bytes.
    const SCRIPT: usize = 24;
    if !text.contains(['\\', '$']) {
        return text.into();
    }
    let mut out = String::with_capacity(text.len());
    // For each group open, whether its braces are a command's, dropped.
    let mut groups: Vec<bool> = Vec::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        match c {
            '\\' => {
                let len = after.bytes().take_while(u8::is_ascii_alphabetic).count();
                let (word, next) = after.split_at(len);
                if WRAPPING.contains(&word)
                    && let Some(inside) = next.trim_start().strip_prefix('{')
                {
                    groups.push(true);
                    rest = inside;
                    continue;
                }
                if SWITCHES.contains(&word) {
                    rest = next.trim_start();
                    continue;
                }
                // Another command, or an escaped character: as it is.
                let escaped = if len == 0 { after.chars().next() } else { None };
                let taken = 1 + len + escaped.map_or(0, char::len_utf8);
                out.push_str(&rest[..taken]);
                rest = &rest[taken..];
                continue;
            }
            '$' if after.starts_with(['_', '^']) => {
                let end = after.bytes().take(SCRIPT).position(|b| b == b'$');
                if let Some(end) = end
                    && !after[..end].contains('\\')
                {
                    out.extend(after[..end].chars().filter(|c| !"_^{}".contains(*c)));
                    rest = &after[end + 1..];
                    continue;
                }
                out.push(c);
            }
            '{' => {
                groups.push(false);
                out.push(c);
            }
            '}' if groups.pop() == Some(true) => {}
            c => out.push(c),
        }
        rest = after;
    }
    out.into()
}

/// The journal a pasted BibTeX entry gives, under BibLaTeX's name for the
/// field too.
pub(crate) fn bibtex_journal(text: &str) -> Option<String> {
    bibtex_field(text, "journal").or_else(|| bibtex_field(text, "journaltitle"))
}

/// A field of a BibTeX entry pasted as a reference (`@article{key, journal
/// = {Nature}, …}`), its braces and formatting dropped and its accents read
/// ([`unformatted`], [`delatex`]): `None` if the text isn't one or lacks the field.
pub(crate) fn bibtex_field(text: &str, name: &str) -> Option<String> {
    let text = text.trim_start();
    if !text.starts_with('@') {
        return None;
    }
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find(name) {
        let at = from + found;
        from = at + name.len();
        // The whole field name ("title", not "booktitle"), then "=".
        let whole = !lower[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
        let Some(rest) = lower[from..].trim_start().strip_prefix('=') else {
            continue;
        };
        if !whole {
            continue;
        }
        let start = text.len() - rest.trim_start().len();
        let close = match text[start..].chars().next()? {
            '{' => '}',
            '"' => '"',
            _ => {
                // A bare number: `year = 2020`.
                let bare: String = text[start..]
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .collect();
                return (!bare.is_empty()).then_some(bare);
            }
        };
        let mut depth = 0usize;
        let mut value = String::new();
        for c in delatex(&unformatted(&text[start + 1..])).chars() {
            match c {
                c if c == close && depth == 0 => {
                    let value = value.split_whitespace().collect::<Vec<_>>().join(" ");
                    return (!value.is_empty()).then_some(value);
                }
                '{' => depth += 1,
                '}' => depth = depth.saturating_sub(1),
                c => value.push(c),
            }
        }
        return None;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatting_is_dropped_and_what_it_formats_kept() {
        for (written, plain) in [
            (
                r"The \textit{Escherichia coli} genome",
                "The Escherichia coli genome",
            ),
            (
                r"The {\it Escherichia coli} genome",
                "The {Escherichia coli} genome",
            ),
            (r"\emph{A \textbf{b} {C}} d", "A b {C} d"),
            (r"H$_2$O, CO$_{2}$ and Ca$^{2+}$", "H2O, CO2 and Ca2+"),
            // Anything else is as it was.
            (
                r"The $\beta$ of \foo{x}, \'e \& \$5",
                r"The $\beta$ of \foo{x}, \'e \& \$5",
            ),
            (r"\textit without braces", r"\textit without braces"),
            (r"\italic{x} } {", r"\italic{x} } {"),
            ("é \\", "é \\"),
            ("$_2 on its own, €", "$_2 on its own, €"),
        ] {
            assert_eq!(unformatted(written), plain, "{written}");
        }
    }

    #[test]
    fn a_pasted_entrys_title_is_read_without_its_formatting() {
        let entry = r"@article{x, title = {The \textit{E. coli} {\em lac} operon}, year = 2001}";
        assert_eq!(
            bibtex_field(entry, "title").as_deref(),
            Some("The E. coli lac operon")
        );
        assert_eq!(bibtex_field(entry, "year").as_deref(), Some("2001"));
        for name in ["journal", "journaltitle"] {
            let entry = format!("@article{{x, title = {{T}}, {name} = {{The Lancet}}}}");
            assert_eq!(bibtex_journal(&entry).as_deref(), Some("The Lancet"));
        }
    }
}
