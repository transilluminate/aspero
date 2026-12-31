//! Finding identifiers in documents: every mention, where it is, and how it
//! was written. Which mentions matter (a citation, an aside, a reference
//! list) is the caller's call; this only says what is a valid identifier.
//!
//! Recognised anywhere: DOIs (bare, `doi:`-prefixed or as URLs, publishers'
//! article pages included: a DOI in the path, or Nature's
//! `nature.com/articles/<suffix>`), PMCIDs (`PMC…`) and NCBI Bookshelf IDs
//! (`NBK…`). Recognised only when labelled (`PMID: 123`, `ISBN 978-…`),
//! prefixed (`arXiv:…`, `pii:…`) or as a URL: everything else, since bare
//! digits, `W1` or a 40-digit hex string in prose are more often something
//! else. Elsevier's PIIs are read from ScienceDirect, Cell and Lancet
//! pages. Each mention says whether it was [`Mention::from_url`]. Mentions are cleaned like pasted input: wrapping
//! brackets, quotes and emphasis, trailing sentence punctuation and footnote
//! marks (`†`, `‡`, superscript digits) are not part of them, while brackets inside a DOI are. Markdown links and table
//! cells are split apart. A DOI or URL broken across lines, as text from
//! PDFs is, is rejoined by the rules `split_references` uses: the mention
//! then spans both lines.
//!
//! Not read, as no free source maps them to a work: JAMA Network's
//! `/fullarticle/<number>` (Crossref holds the number only in a record's
//! resource URL, which can't be filtered on, and no other source has it),
//! Oxford Academic's `/article/<vol>/<issue>/<page>/<id>` (only the page's
//! `citation_doi` says) and `OpenReview` ids. A caller holding such a page
//! reads its markup with `webpage::claim_from_page`.

use std::ops::Range;

use super::syntax::{clean_pasted, is_digits, starts_with_ci};
use super::url::Url;
use super::{IdKind, WorkId};

/// One identifier mentioned in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    pub id: WorkId,
    /// 1-based line number.
    pub line: usize,
    /// 1-based column of the mention's start, in characters.
    pub column: usize,
    /// Byte range of the mention as written, label included (`PMID:
    /// 123`), wrappers and trailing punctuation not. A link broken across
    /// lines spans both, line break included.
    pub span: Range<usize>,
    /// Written as a web address: a link with its scheme, or on a host known
    /// without one (`doi.org/…`, `nature.com/articles/…`), or a DOI in a
    /// host's path (`wiley.com/doi/10.…`). Identifier links (doi.org,
    /// PubMed, arXiv) count as much as publishers' pages: the identifier
    /// was read from an address, not written out.
    pub from_url: bool,
}

impl Mention {
    /// Another reading of a DOI broken across lines, worth a lookup if the
    /// DOI as printed doesn't exist: broken at a hyphen, the DOI without it
    /// (typesetters rarely add one inside a link, but some do); ending its
    /// line, the DOI continued by the next line's first word, as a PDF
    /// wraps a suffix anywhere (`…/HJH.0b013e` then `3282f35c67`), which
    /// reads as the DOI ending there too. `text` is the text scanned.
    pub fn alternative(&self, text: &str) -> Option<WorkId> {
        if self.id.kind() != IdKind::Doi {
            return None;
        }
        let folded = crate::fold::Folded::new(text.get(self.span.clone())?);
        let written: &str = &folded.text;
        let mut joined = String::new();
        let mut broken = false;
        let mut rest = written;
        while let Some(at) = rest.find('-') {
            let after = &rest[at + 1..];
            let gap = after.len() - after.trim_start().len();
            let at_break = after[..gap].contains('\n');
            joined.push_str(&rest[..at + usize::from(!at_break)]);
            broken |= at_break;
            rest = &after[if at_break { gap } else { 0 }..];
        }
        joined.push_str(rest);
        if !broken {
            return self
                .continued(text, written)
                .or_else(|| self.spaced(text, written))
                .or_else(|| self.hyphened(text, written));
        }
        let joined: String = joined.split_whitespace().collect::<Vec<_>>().join(" ");
        let id: WorkId = scan_clean(&joined)
            .into_iter()
            .find(|m| m.span.start == 0)?
            .id;
        (id != self.id && id.kind() == IdKind::Doi).then_some(id)
    }
}

impl Mention {
    /// The DOI `written` continued by the start of the next line, if it
    /// ends its line and that line starts with what a DOI suffix holds,
    /// not a `key:` label (`doi:`, `pdf_url:`).
    fn continued(&self, text: &str, written: &str) -> Option<WorkId> {
        let after = text.get(self.span.end..)?;
        let (rest_of_line, next) = after.split_once('\n')?;
        if !rest_of_line.trim().chars().all(|c| ".,;".contains(c)) {
            return None;
        }
        let word = next.split_whitespace().next()?;
        if crate::references::key_label(word) {
            return None;
        }
        let token = clean_pasted(word);
        let suffix = |c: char| c.is_ascii_alphanumeric() || "._;()/:-<>".contains(c);
        // The next reference's number ("21.").
        let marker = word
            .strip_suffix('.')
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()));
        if !token.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !token.chars().all(suffix)
            || marker
            || token.contains("://")
        {
            return None;
        }
        let joined = format!("{}{token}", written.trim_end_matches(['.', ',', ';']));
        let id = WorkId::parse_as(IdKind::Doi, &joined).ok()?;
        (id != self.id).then_some(id)
    }

    /// The DOI `written` continued on its line after a space, where a
    /// line break was read as one (real-1 #707, #1095): it ends in a `.`
    /// the cleaning dropped (`10.1016/j. techsoc.2021.101500`,
    /// `10.1073/pnas. 0711034104`), and the words after it hold only what
    /// a suffix does, each but the last ending in `.` too (`10.1016/j.
    /// humimm. 2012.04.026`), the first in lower case or a digit (or in
    /// capitals after capitals) and the last with a digit, as a DOI's end
    /// has. At most three words.
    fn spaced(&self, text: &str, written: &str) -> Option<WorkId> {
        let rest = text.get(self.span.end..)?.strip_prefix('.')?;
        let line = line_head(rest);
        if !line.starts_with([' ', '\t']) {
            return None;
        }
        let capitals = written.ends_with(|c: char| c.is_ascii_uppercase());
        let mut joined = format!("{written}.");
        for (k, word) in line.split_whitespace().take(3).enumerate() {
            let token = clean_pasted(word);
            let starts = |c: char| {
                c.is_ascii_lowercase()
                    || c.is_ascii_digit()
                    || (c.is_ascii_uppercase() && (k > 0 || capitals))
            };
            let suffix = |c: char| c.is_ascii_alphanumeric() || "._-()/".contains(c);
            if !token.starts_with(starts)
                || !token.chars().all(suffix)
                || crate::references::key_label(word)
            {
                return None;
            }
            joined.push_str(token);
            if token.contains(|c: char| c.is_ascii_digit()) {
                let id = WorkId::parse_as(IdKind::Doi, &joined).ok()?;
                return (id != self.id).then_some(id);
            }
            if !word.ends_with('.') {
                return None;
            }
            joined.push('.');
        }
        None
    }

    /// The DOI `written` continued on its line after a space, where a
    /// line break after a hyphen was read as one (real-2 #494,
    /// `10.1037//0022- 3514.51.6.1173`): the hyphen kept, as an ISSN's
    /// in a DOI is, and the one word after it holding only what a suffix
    /// does, a digit among it.
    fn hyphened(&self, text: &str, written: &str) -> Option<WorkId> {
        let next = text.get(self.span.end..)?;
        let line = line_head(next);
        if !written.ends_with('-') || !line.starts_with([' ', '\t']) {
            return None;
        }
        let word = line.split_whitespace().next()?;
        let token = clean_pasted(word).trim_end_matches(['.', ',', ';']);
        let suffix = |c: char| c.is_ascii_alphanumeric() || "._-()/".contains(c);
        if !token.starts_with(|c: char| c.is_ascii_alphanumeric())
            || !token.chars().all(suffix)
            || !token.contains(|c: char| c.is_ascii_digit())
            || crate::references::key_label(word)
        {
            return None;
        }
        let id = WorkId::parse_as(IdKind::Doi, &format!("{written}{token}")).ok()?;
        (id != self.id).then_some(id)
    }
}

/// The start of `rest`'s first line: more than the few words an
/// identifier may go on in, and no more, as a line may be a whole file.
fn line_head(rest: &str) -> &str {
    const HEAD: usize = 1000;
    let mut end = rest.len().min(HEAD);
    while !rest.is_char_boundary(end) {
        end -= 1;
    }
    rest[..end].split('\n').next().unwrap_or_default()
}

/// Columns, 1-based and in characters, of mentions in order: counted on
/// from the last on the same line, as a line may be a whole file.
#[derive(Default)]
struct Columns {
    line_start: usize,
    /// How far is counted, and the characters before it on the line.
    at: usize,
    chars: usize,
}

impl Columns {
    fn of(&mut self, text: &str, line_start: usize, start: usize) -> usize {
        if line_start != self.line_start || start < self.at {
            (self.line_start, self.at, self.chars) = (line_start, line_start, 0);
        }
        self.chars += text[self.at..start].chars().count();
        self.at = start;
        self.chars + 1
    }
}

/// An arXiv identifier written with its label that no paper can have:
/// `arXiv:` and a new-style number its month doesn't allow
/// ("arXiv:1201.11701", five digits in 2012; "arXiv:2513.01234", a
/// thirteenth month). [`scan`] doesn't read it, so a citation giving one
/// would otherwise count as giving no identifier. The first such, as
/// written; `None` when every labelled one reads (or there is none).
pub fn unreadable_arxiv(text: &str) -> Option<&str> {
    let lower = text.to_ascii_lowercase();
    lower.match_indices("arxiv:").find_map(|(at, label)| {
        let rest = text.get(at + label.len()..)?.trim_start();
        let token = clean_pasted(rest.split_whitespace().next()?);
        let (yymm, seq) = token.split_once('.')?;
        let seq = seq.split(['v', 'V']).next().unwrap_or(seq);
        let shaped =
            yymm.len() == 4 && is_digits(yymm) && (4..=5).contains(&seq.len()) && is_digits(seq);
        (shaped && WorkId::parse_as(IdKind::Arxiv, token).is_err()).then_some(token)
    })
}

/// Every identifier mentioned in `text`, in order, repeats included. Text
/// from PDFs is cleaned first (ligatures, invisible characters, look-alike
/// dashes and quotes); spans point into `text` as given.
pub fn scan(text: &str) -> Vec<Mention> {
    let folded = crate::fold::Folded::new(text);
    let mut columns = Columns::default();
    located(&folded.text)
        .into_iter()
        .map(|(mut m, line_start)| {
            let mut span = folded.original(&m.span);
            // A soft hyphen ending its line is cleaned to `-` to mend a
            // word broken there; ending a mention not continued on the next
            // line, it marks no hyphen in it (`10.1097/HJH.0b013e\u{AD}`).
            if text[..span.end].ends_with('\u{AD}')
                && folded.text[..m.span.end].ends_with('-')
                && let Some(id) = scan_clean(&folded.text[m.span.start..m.span.end - 1])
                    .into_iter()
                    .find(|n| n.span.start == 0)
                    .map(|n| n.id)
            {
                m.id = id;
                span.end -= '\u{AD}'.len_utf8();
            }
            // After the line break as written, which cleaning may have
            // made `\n` from another.
            let line_start = match line_start {
                0 => 0,
                at => folded.original(&(at - 1..at)).end,
            };
            Mention {
                line: m.line,
                column: columns.of(text, line_start, span.start),
                span,
                ..m
            }
        })
        .collect()
}

/// [`scan`] of text already cleaned.
fn scan_clean(text: &str) -> Vec<Mention> {
    let mut columns = Columns::default();
    located(text)
        .into_iter()
        .map(|(m, line_start)| Mention {
            column: columns.of(text, line_start, m.span.start),
            ..m
        })
        .collect()
}

/// [`scan_clean`], each mention with where its line starts and its
/// column not yet counted.
fn located(text: &str) -> Vec<(Mention, usize)> {
    let bytes = text.as_bytes();
    let mut raw = Vec::new();
    let mut broken = Vec::new();
    find(text, &mut raw, &mut broken);
    if !broken.is_empty() {
        raw.extend(broken.iter().filter_map(|b| mend(text, b)));
        raw.sort_by_key(|(_, span)| span.start);
    }
    let starts: Vec<usize> = raw.iter().map(|(_, span)| span.start).collect();
    let mut found = Vec::with_capacity(raw.len());
    // Where a mention continued onto the next line ends: nothing before it
    // there is scanned again.
    let mut resume = 0;
    // The line at `counted` and where it starts.
    let (mut line, mut line_start, mut counted) = (1, 0, 0);
    // Where the last line looked at ends.
    let mut line_end = 0;
    for (k, (mut id, mut span)) in raw.into_iter().enumerate() {
        if span.start < resume {
            continue;
        }
        let gap = &bytes[counted..span.start];
        if let Some(i) = memrchr(b'\n', gap) {
            line += newlines(gap);
            line_start = counted + i + 1;
        }
        counted = span.start;
        if line_end < span.end {
            line_end = memchr(b'\n', &bytes[span.end..]).map_or(text.len(), |i| span.end + i);
        }
        let last = starts.get(k + 1).is_none_or(|&next| next > line_end);
        if last && line_end < text.len() {
            let next_start = line_end + 1;
            let next_end =
                memchr(b'\n', &bytes[next_start..]).map_or(text.len(), |i| next_start + i);
            if let Some((joined, end)) = rejoin(
                text,
                &span,
                line_end,
                next_start,
                &text[next_start..next_end],
            ) && joined != id
                && joined.kind() == id.kind()
            {
                id = joined;
                span.end = end;
                resume = end;
            }
        }
        // A mention mended or rejoined across lines covers what starts the
        // next.
        resume = resume.max(span.end);
        let from_url = written_as_url(&text[span.clone()]);
        found.push((
            Mention {
                id,
                line,
                column: 0,
                span,
                from_url,
            },
            line_start,
        ));
    }
    found
}

/// A link mention at the end of its line (`span`, the line ending at
/// `line_end`) continued at the start of the next: the whole identifier and
/// where the continuation ends.
fn rejoin(
    text: &str,
    span: &Range<usize>,
    line_end: usize,
    next_start: usize,
    next: &str,
) -> Option<(WorkId, usize)> {
    // What the cleaning dropped after the mention (a `.` before the
    // break), if nothing else follows it on the line.
    let tail = text[span.end..line_end].trim_end();
    if tail.chars().count() > 1 || tail.contains(char::is_whitespace) {
        return None;
    }
    let raw = &text[span.start..span.end + tail.len()];
    if !crate::references::link_continues(raw, next) {
        return None;
    }
    let indent = next.len() - next.trim_start().len();
    let token = next.split_whitespace().next()?;
    let joined = format!("{raw}{token}");
    let mut mentions = Vec::new();
    find(&joined, &mut mentions, &mut Vec::new());
    let (id, within) = mentions
        .into_iter()
        .find(|(_, s)| s.start == 0 && s.end > raw.len())?;
    Some((id, next_start + indent + within.end - raw.len()))
}

/// Identifiers in `text`, with byte ranges, line by line: a label
/// before a line break doesn't apply after it.
///
/// Most pieces of a text are words, which can't be identifiers: only a
/// piece with a digit, `/` or `:` (bytes `/` to `:`, found a chunk at a
/// time) is parsed, and the piece before it is read as a label only then.
fn find(text: &str, found: &mut Vec<(WorkId, Range<usize>)>, broken: &mut Vec<Broken>) {
    let bytes = text.as_bytes();
    // The last piece parsed: where it ends, and the label it was.
    let mut last: Option<(usize, Option<(IdKind, usize)>)> = None;
    let mut at = 0;
    while let Some(hit) = next_hit(bytes, at) {
        let start = piece_start(text, hit + 1);
        let Some((piece, class)) = (Pieces { text, at: start }).next() else {
            break;
        };
        at = piece.end;
        if class & SOLID == 0 {
            // Punctuation only: nothing if it cleans away, else neither a
            // label nor an identifier.
            if !clean_pasted(&text[piece.clone()]).is_empty() {
                last = Some((piece.end, None));
            }
            continue;
        }
        let label = label_before(text, start, last);
        // A number: neither a label nor, unlabelled, an identifier.
        if label.is_none() && class & (LINK | ALPHA) == 0 {
            last = Some((piece.end, None));
            continue;
        }
        let cleaned = clean_pasted(&text[piece.clone()]);
        let start = offset(text, cleaned);
        let span = start..start + cleaned.len();
        if let Some(kind) = IdKind::from_label(cleaned) {
            last = Some((piece.end, Some((kind, start))));
            continue;
        }
        last = Some((piece.end, None));
        // A piece with its own prefix (`doi:…`) is its own label: one
        // before it (`doi, doi:10.…`) isn't part of the mention.
        let label = label.filter(|_| !prefixed(cleaned));
        let labelled =
            label.and_then(|(kind, at)| Some((WorkId::parse_as(kind, cleaned).ok()?, at)));
        if let Some((id, at)) = labelled {
            found.push((id, at..span.end));
        } else if could_be_unlabelled(cleaned)
            && let Some(id) = unlabelled(cleaned)
        {
            found.push((id, span));
        } else if cleaned.ends_with('/') {
            broken.push(Broken {
                from: label.map_or(span.start, |(_, at)| at),
                cleaned: span,
                label: label.map(|(kind, _)| kind),
            });
        }
    }
}

/// A piece ending in `/` that isn't an identifier, maybe because the line
/// broke after it (`https://doi.org/10.1017/` then the suffix): where it
/// starts, label included, its cleaned bytes and its label.
struct Broken {
    from: usize,
    cleaned: Range<usize>,
    label: Option<IdKind>,
}

/// The identifier a [`Broken`] piece makes with what follows it: the
/// start of the next line when it ends its line, or the pieces after it
/// when a copy spaced the link out at its punctuation (`https:// doi.
/// org/ 10. 1183/ 23120 541. 00489- 2021`, as Preview copies PDFs).
fn mend(text: &str, broken: &Broken) -> Option<(WorkId, Range<usize>)> {
    let bytes = text.as_bytes();
    let end = broken.cleaned.end;
    let line_end = memchr(b'\n', &bytes[end..]).map_or(text.len(), |i| end + i);
    if !text[end..line_end].trim().is_empty() {
        return mend_spaced(text, broken, line_end);
    }
    if line_end == text.len() {
        return None;
    }
    let next_start = line_end + 1;
    let next_end = memchr(b'\n', &bytes[next_start..]).map_or(text.len(), |i| next_start + i);
    let next = &text[next_start..next_end];
    let raw = &text[broken.cleaned.clone()];
    if !crate::references::link_continues(raw, next) {
        return None;
    }
    let indent = next.len() - next.trim_start().len();
    let joined = format!("{raw}{}", next.split_whitespace().next()?);
    let (id, len) = parse_mended(broken, &joined, raw.len())?;
    Some((id, broken.from..next_start + indent + len - raw.len()))
}

/// [`mend`] of a link spaced out within its line: each piece joins the
/// last after `/`, `-`, `_` or `:`, after `.` if it starts in lower case
/// or a digit, and after a piece of digits if digits; the longest join
/// ending in a piece with a digit that is an identifier wins.
fn mend_spaced(text: &str, broken: &Broken, line_end: usize) -> Option<(WorkId, Range<usize>)> {
    let raw = &text[broken.cleaned.clone()];
    if !(["http", "doi", "dx.", "www."]
        .iter()
        .any(|p| starts_with_ci(raw, p))
        || raw.starts_with("10."))
    {
        return None;
    }
    let mut joined = raw.to_owned();
    // Per piece joined that has a digit (as an identifier's end does, and
    // a word after a link doesn't): the joined length and where it ends in
    // `text`.
    let mut ends: Vec<(usize, usize)> = Vec::new();
    let mut at = broken.cleaned.end;
    let mut last = raw;
    loop {
        let rest = &text[at..line_end];
        let token = rest.trim_start();
        if rest.len() - token.len() != 1 {
            break;
        }
        let token = token.split_whitespace().next().unwrap_or_default();
        let Some(first) = token.chars().next() else {
            break;
        };
        let joins = match last.chars().next_back() {
            Some('/' | '-' | '_' | ':') => first.is_alphanumeric(),
            Some('.') => first.is_lowercase() || first.is_ascii_digit(),
            _ => is_digits(last) && first.is_ascii_digit(),
        };
        if !joins {
            break;
        }
        joined.push_str(token);
        at += 1 + token.len();
        if token.bytes().any(|b| b.is_ascii_digit()) {
            ends.push((joined.len(), at));
        }
        last = token;
    }
    ends.into_iter().rev().find_map(|(len, end)| {
        let (id, cleaned) = parse_mended(broken, &joined[..len], raw.len())?;
        Some((id, broken.from..end - (len - cleaned)))
    })
}

/// The identifier in a mended link and its length once cleaned, if
/// cleaning leaves its start and adds to the broken piece.
fn parse_mended(broken: &Broken, joined: &str, raw: usize) -> Option<(WorkId, usize)> {
    let cleaned = clean_pasted(joined);
    if offset(joined, cleaned) != 0 || cleaned.len() <= raw {
        return None;
    }
    let id = match broken.label {
        Some(kind) => WorkId::parse_as(kind, cleaned).ok()?,
        None if could_be_unlabelled(cleaned) => unlabelled(cleaned)?,
        None => return None,
    };
    Some((id, cleaned.len()))
}

/// The label the piece starting at `start` follows, if any: the last
/// piece before it on its line that doesn't clean away, if a label. `last`
/// is the last piece parsed, which every piece with a hit was.
fn label_before(
    text: &str,
    start: usize,
    last: Option<(usize, Option<(IdKind, usize)>)>,
) -> Option<(IdKind, usize)> {
    let bytes = text.as_bytes();
    let mut end = start;
    loop {
        // Back over what separates pieces, not past the line's start.
        while end > 0 {
            let (c, len) = char_before(text, end);
            if c == '\n' {
                return None;
            }
            let space = if c.is_ascii() {
                CLASSES[c as usize] & SPACE != 0
            } else {
                c.is_whitespace()
            };
            if !space {
                break;
            }
            end -= len;
        }
        if end == 0 {
            return None;
        }
        if let Some((last_end, label)) = last
            && last_end == end
        {
            return label;
        }
        let start = piece_start(text, end);
        let class = bytes[start..end].iter().fold(0, |class, &b| {
            class | if b < 0x80 { CLASSES[b as usize] } else { SOLID }
        });
        let cleaned = clean_pasted(&text[start..end]);
        if class & SOLID == 0 {
            if cleaned.is_empty() {
                end = start;
                continue;
            }
            return None;
        }
        return IdKind::from_label(cleaned).map(|kind| (kind, offset(text, cleaned)));
    }
}

/// Where the piece with its last byte before `end` starts.
fn piece_start(text: &str, end: usize) -> usize {
    let bytes = text.as_bytes();
    let mut at = end;
    while at > 0 {
        // A link's text ends at its `]`, before the target's `(`.
        if at < end && bytes[at] == b'(' && bytes[at - 1] == b']' {
            break;
        }
        let (c, len) = char_before(text, at);
        let space = if c.is_ascii() {
            CLASSES[c as usize] & SPACE != 0
        } else {
            c.is_whitespace()
        };
        if space {
            break;
        }
        at -= len;
    }
    at
}

/// The character ending at byte `at`, and its length.
fn char_before(text: &str, at: usize) -> (char, usize) {
    let c = text[..at].chars().next_back().unwrap_or_default();
    (c, c.len_utf8())
}

/// The first byte at or after `from` from `/` to `:`: a digit, `/` or `:`.
fn next_hit(bytes: &[u8], from: usize) -> Option<usize> {
    const CHUNK: usize = 32;
    let hit = |b: u8| b.wrapping_sub(b'/') <= b':' - b'/';
    let mut at = from;
    while let Some(chunk) = bytes.get(at..at + CHUNK) {
        // No early exit within a chunk, so it vectorises.
        if chunk.iter().fold(0, |any, &b| any | u8::from(hit(b))) != 0 {
            break;
        }
        at += CHUNK;
    }
    bytes
        .get(at..)?
        .iter()
        .position(|&b| hit(b))
        .map(|i| at + i)
}

// The `bytecount` crate would be a dependency for a count on short slices.
#[allow(clippy::naive_bytecount)]
fn newlines(bytes: &[u8]) -> usize {
    bytes.iter().filter(|&&b| b == b'\n').count()
}

fn memchr(needle: u8, bytes: &[u8]) -> Option<usize> {
    bytes.iter().position(|&b| b == needle)
}

fn memrchr(needle: u8, bytes: &[u8]) -> Option<usize> {
    bytes.iter().rposition(|&b| b == needle)
}

/// Byte classes of a piece.
const DIGIT: u8 = 1;
/// `/` or `:`, in every URL, DOI and prefixed identifier.
const LINK: u8 = 2;
const ALPHA: u8 = 4;
/// Not what [`clean_pasted`] can strip: the piece won't clean away.
const SOLID: u8 = 8;
/// Separates pieces.
const SPACE: u8 = 16;
/// `]`, which ends a piece before `(`.
const CLOSE: u8 = 32;

/// [`SPACE`], [`DIGIT`], … per ASCII byte.
const CLASSES: [u8; 128] = {
    let mut classes = [SOLID; 128];
    let strippable = b"([{<*_\"'`>.,;:)]}";
    let mut i = 0;
    while i < strippable.len() {
        classes[strippable[i] as usize] = 0;
        i += 1;
    }
    let mut b = 0;
    while b < 128 {
        #[allow(clippy::cast_possible_truncation)] // b < 128
        let c = b as u8;
        if c.is_ascii_digit() {
            classes[b] |= DIGIT;
        } else if c.is_ascii_alphabetic() {
            classes[b] |= ALPHA;
        } else if c == b'/' || c == b':' {
            classes[b] |= LINK;
        } else if c == b'|' || matches!(c, b'\t' | b'\n' | 0x0B | 0x0C | b'\r' | b' ') {
            classes[b] = SPACE;
        } else if c == b']' {
            classes[b] |= CLOSE;
        }
        b += 1;
    }
    classes
};

/// Whitespace-separated pieces of a text from `at`, also split at
/// Markdown table bars and between a link's text and its target
/// (`[text](url)`), each with the classes of its bytes.
struct Pieces<'a> {
    text: &'a str,
    at: usize,
}

impl Iterator for Pieces<'_> {
    type Item = (Range<usize>, u8);

    fn next(&mut self) -> Option<Self::Item> {
        let bytes = self.text.as_bytes();
        let mut start = None;
        let mut class = 0;
        while let Some(&b) = bytes.get(self.at) {
            let i = self.at;
            let (len, c) = if b < 0x80 {
                (1, CLASSES[b as usize])
            } else {
                let c = self.text[i..].chars().next().unwrap_or_default();
                let solid = if c.is_whitespace() { SPACE } else { SOLID };
                (c.len_utf8(), solid)
            };
            self.at += len;
            if c & (SPACE | CLOSE) == 0 {
                start.get_or_insert(i);
                class |= c;
                continue;
            }
            // A link's text keeps its `]`, so its brackets stay balanced.
            let link = c & CLOSE != 0 && bytes.get(i + 1) == Some(&b'(');
            if c & SPACE != 0 || link {
                let end = if link { i + 1 } else { i };
                if let Some(start) = start {
                    return Some((start..end, class));
                }
            } else {
                start.get_or_insert(i);
                class |= c;
            }
        }
        start.map(|start| (start..bytes.len(), class))
    }
}

/// Whether [`unlabelled`] could find an identifier in a cleaned piece:
/// URLs and DOIs have a `/`, prefixed identifiers a known prefix before a
/// `:`, and of the rest only PMCIDs and Bookshelf IDs are recognised.
fn could_be_unlabelled(piece: &str) -> bool {
    piece.contains('/')
        || prefixed(piece)
        || ["pmc", "nbk"].iter().any(|p| starts_with_ci(piece, p))
}

/// An identifier written without a separate label: any kind when prefixed
/// or a URL; otherwise only kinds whose shape can't be mistaken.
fn unlabelled(piece: &str) -> Option<WorkId> {
    let explicit = Url::parse(piece).is_some() || prefixed(piece);
    match piece.parse::<WorkId>() {
        Ok(id) if explicit || matches!(id.kind(), IdKind::Doi | IdKind::Pmcid | IdKind::Nbk) => {
            Some(id)
        }
        Ok(_) => None,
        // A DOI inside something else, e.g. `doi.org/10.…` without a
        // scheme on an unknown host, or `see:10.…`.
        Err(_) => {
            let at = piece.find("10.")?;
            let before = piece[..at].chars().next_back();
            if before.is_some_and(char::is_alphanumeric) {
                return None;
            }
            // In an address's query, one value of several, encoded
            // ("?id=10.1371%2Fjournal…&type=printable"). Elsewhere an "&"
            // or "#" may be the DOI's own.
            if piece[..at].contains('?') {
                let value = piece[at..].split(['&', '#']).next().unwrap_or_default();
                let value = percent_encoding::percent_decode_str(value)
                    .decode_utf8()
                    .ok()?;
                return WorkId::parse_as(IdKind::Doi, &value).ok();
            }
            WorkId::parse_as(IdKind::Doi, &piece[at..]).ok()
        }
    }
}

/// Whether a piece starts with a kind's prefix or label before a `:`.
fn prefixed(piece: &str) -> bool {
    piece.split_once(':').is_some_and(|(head, _)| {
        IdKind::from_prefix(head).is_some() || IdKind::from_label(head).is_some()
    })
}

/// Whether a mention as written (see [`Mention::from_url`]) is a web
/// address, after any label (`DOI: https://doi.org/…`).
fn written_as_url(written: &str) -> bool {
    let s = match written.find(|c: char| c == ':' || c.is_whitespace()) {
        Some(at)
            if IdKind::from_label(&written[..at])
                .or_else(|| IdKind::from_prefix(&written[..at]))
                .is_some() =>
        {
            written[at..].trim_start_matches(':').trim_start()
        }
        _ => written,
    };
    if Url::parse(s).is_some() {
        return true;
    }
    // A DOI on a host given without its scheme.
    s.find("/10.").is_some_and(|at| {
        let host = s[..at].split('/').next().unwrap_or_default();
        host.contains('.') && !host.contains(':') && !host.starts_with("10.")
    })
}

/// Byte offset of `part`, a subslice of `whole`.
fn offset(whole: &str, part: &str) -> usize {
    part.as_ptr() as usize - whole.as_ptr() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arxiv_numbers_no_month_allows_are_unreadable() {
        // Five digits in 2012, four in 2015, a thirteenth month.
        assert_eq!(
            unreadable_arxiv("Scaling of Congestion. arXiv:1201.11701."),
            Some("1201.11701")
        );
        assert_eq!(unreadable_arxiv("arXiv: 1503.0123v2"), Some("1503.0123v2"));
        assert_eq!(unreadable_arxiv("ARXIV:2513.01234"), Some("2513.01234"));
        // Real ones, and labels without a number, aren't.
        assert_eq!(
            unreadable_arxiv("arXiv:1706.03762v5; arXiv:2404.16014"),
            None
        );
        assert_eq!(unreadable_arxiv("arXiv: preprint, 2024"), None);
        assert_eq!(unreadable_arxiv("hep-th/9901001"), None);
        assert!(scan("arXiv:1201.11701").is_empty());
    }

    /// The first implementation of `scan_line`, for comparison, with the
    /// rule since added.
    fn reference_scan_line(line: &str) -> Vec<(WorkId, Range<usize>)> {
        let mut found = Vec::new();
        let mut label: Option<(IdKind, usize)> = None;
        for piece in reference_pieces(line) {
            let cleaned = clean_pasted(&line[piece.clone()]);
            if cleaned.is_empty() {
                continue;
            }
            let start = offset(line, cleaned);
            let span = start..start + cleaned.len();
            if let Some(kind) = IdKind::from_label(cleaned) {
                label = Some((kind, start));
                continue;
            }
            // A piece with its own prefix is its own label.
            let labelled = label
                .take()
                .filter(|_| !prefixed(cleaned))
                .and_then(|(kind, at)| Some((WorkId::parse_as(kind, cleaned).ok()?, at)));
            if let Some((id, at)) = labelled {
                found.push((id, at..span.end));
            } else if let Some(id) = unlabelled(cleaned) {
                found.push((id, span));
            }
        }
        found
    }

    fn reference_pieces(line: &str) -> Vec<Range<usize>> {
        let mut out = Vec::new();
        let mut start: Option<usize> = None;
        let mut chars = line.char_indices().peekable();
        while let Some((i, c)) = chars.next() {
            let link = c == ']' && chars.peek().is_some_and(|&(_, next)| next == '(');
            if c.is_whitespace() || c == '|' || link {
                let end = if link { i + 1 } else { i };
                out.extend(start.take().map(|s| s..end));
            } else {
                start.get_or_insert(i);
            }
        }
        out.extend(start.map(|s| s..line.len()));
        out
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(4000))]

        #[test]
        fn texts_scan_as_the_reference_does(
            parts in proptest::collection::vec(proptest::sample::select(vec![
                " ", "  ", "\t", "\n", "\r\n", "|", "](", "]", "(", ")", "[", "*", "_", "\"", "'", "`",
                ".", ",", ";", ":", "/", "-", "<", ">", "{", "}", "\u{85}", "\u{2028}",
                "é", "\u{1F600}", "0", "1", "9", "10.", "10.1056/NEJMoa1302097",
                "1234", "a", "x", "W", "PMID", "pmid", "PMCID", "PMC", "NBK", "doi",
                "DOI", "arXiv", "ISBN", "ISBN-13", "isbn10", "978-0-262-03561-3",
                "1706.03762", "https://", "http://", "doi.org/", "www.", "arxiv.org/abs/",
                "pubmed.ncbi.nlm.nih.gov/", "s2:", "corpusid:", "openalex:", "info:doi/",
                "hep-th/9901001", "0123456789abcdef0123456789abcdef01234567",
                "nature.com/articles/", "nature14539", "sciencedirect.com/science/article/pii/",
                "thelancet.com/journals/lancet/article/PII", "S0140-6736(20)30183-5", "pii:",
            ]), 0..40),
        ) {
            let text = parts.concat();
            let mut found = Vec::new();
            find(&text, &mut found, &mut Vec::new());
            let mut want = Vec::new();
            let mut at = 0;
            for line in text.split('\n') {
                want.extend(
                    reference_scan_line(line)
                        .into_iter()
                        .map(|(id, span)| (id, at + span.start..at + span.end)),
                );
                at += line.len() + 1;
            }
            proptest::prop_assert_eq!(found, want, "{:?}", text);
        }
    }

    /// (id, text as written) per mention.
    fn found(text: &str) -> Vec<(String, &str)> {
        scan(text)
            .into_iter()
            .map(|m| (m.id.to_string(), &text[m.span]))
            .collect()
    }

    #[test]
    fn footnote_marks_ending_a_mention_are_not_part_of_it() {
        // wild-6 #414, minimised.
        assert_eq!(
            found("Alshammari et al. ICSE 2021. https://doi.org/10.1109/ICSE43902.2021.00140†"),
            [(
                "doi:10.1109/icse43902.2021.00140".into(),
                "https://doi.org/10.1109/ICSE43902.2021.00140"
            )]
        );
        assert_eq!(
            found("PMID: 29565522‡; arXiv:1706.03762v5¹"),
            [
                ("pmid:29565522".into(), "PMID: 29565522"),
                ("arxiv:1706.03762v5".into(), "arXiv:1706.03762v5"),
            ]
        );
    }

    #[test]
    fn prose_punctuation_and_wrappers_are_not_part_of_a_mention() {
        assert_eq!(
            found("as shown (doi:10.1056/NEJMoa1302097). Then *10.1001/jama.2014.2135*, and"),
            [
                (
                    "doi:10.1056/nejmoa1302097".into(),
                    "doi:10.1056/NEJMoa1302097"
                ),
                (
                    "doi:10.1001/jama.2014.2135".into(),
                    "10.1001/jama.2014.2135"
                ),
            ]
        );
    }

    #[test]
    fn links_broken_across_lines_are_rejoined() {
        let text = "3. Wakefield AJ. Lancet. 1998;351:637-641.\n   https://doi.org/10.1016/S0140-\n   6736(97)11096-0\nnext";
        assert_eq!(
            found(text),
            [(
                "doi:10.1016/s0140-6736(97)11096-0".into(),
                "https://doi.org/10.1016/S0140-\n   6736(97)11096-0"
            )]
        );
        let m = &scan(text)[0];
        assert_eq!((m.line, m.column), (2, 4));
        assert_eq!(
            found("doi:10.1016/j.cell.\r\n2020.01.001."),
            [(
                "doi:10.1016/j.cell.2020.01.001".into(),
                "doi:10.1016/j.cell.\r\n2020.01.001"
            )]
        );
        assert_eq!(
            found("DOI: 10.1016/j.ce\nll.2021.02.003 and PMID: 30252312"),
            [
                (
                    "doi:10.1016/j.cell.2021.02.003".into(),
                    "DOI: 10.1016/j.ce\nll.2021.02.003"
                ),
                ("pmid:30252312".into(), "PMID: 30252312"),
            ]
        );
    }

    #[test]
    fn pdf_look_alikes_are_cleaned_but_spans_are_as_written() {
        let text = "ﬁnding: doi:10.1038/s41586\u{2013}020\u{AD}-2649-2";
        let m = &scan(text)[0];
        assert_eq!(m.id.to_string(), "doi:10.1038/s41586-020-2649-2");
        assert_eq!(
            &text[m.span.clone()],
            "doi:10.1038/s41586\u{2013}020\u{AD}-2649-2"
        );
        assert_eq!(m.column, 9);
    }

    #[test]
    fn links_broken_after_a_slash_are_mended() {
        let text =
            "Disaster Med. 2015;30:1-9. http://dx.doi.org/10.1017/\n   S1049023X15004653.\nnext";
        assert_eq!(
            found(text),
            [(
                "doi:10.1017/s1049023x15004653".into(),
                "http://dx.doi.org/10.1017/\n   S1049023X15004653"
            )]
        );
        assert_eq!((scan(text)[0].line, scan(text)[0].column), (1, 28));
        assert_eq!(
            found("DOI: 10.1017/\nS1049023X15004653 and PMC6716493"),
            [
                (
                    "doi:10.1017/s1049023x15004653".into(),
                    "DOI: 10.1017/\nS1049023X15004653"
                ),
                ("pmcid:PMC6716493".into(), "PMC6716493"),
            ]
        );
        // Not at the end of its line, or nothing to mend it with: nothing.
        assert!(found("https://doi.org/10.1017/ and S1049023X15004653").is_empty());
        assert!(found("https://doi.org/10.1017/\n\nS1049023X15004653").is_empty());
    }

    #[test]
    fn links_spaced_out_at_their_punctuation_are_mended() {
        // Dogfood: Preview's copy of a PDF's DOI link.
        let text =
            "Eur Respir J. 2021. https:// doi. org/ 10. 1183/ 23120 541. 00489- 2021. Accessed";
        assert_eq!(
            found(text),
            [(
                "doi:10.1183/23120541.00489-2021".into(),
                "https:// doi. org/ 10. 1183/ 23120 541. 00489- 2021"
            )]
        );
        assert_eq!(
            found("see https:// dx. doi. org/ 10. 1056/ NEJMoa1302097 and 2019"),
            [(
                "doi:10.1056/nejmoa1302097".into(),
                "https:// dx. doi. org/ 10. 1056/ NEJMoa1302097"
            )]
        );
        // Prose with a slash, or a link whole: as before.
        assert!(found("and/ or 10 people").is_empty());
        assert_eq!(
            found("https://doi.org/10.1056/NEJMoa1302097 2019")[0].1,
            "https://doi.org/10.1056/NEJMoa1302097"
        );
    }

    #[test]
    fn dois_wrapped_mid_suffix_have_the_joined_alternative() {
        // #39: Vancouver lists from journal PDFs.
        // A continuation alone on its line is joined outright; followed by
        // more words, it's an alternative reading.
        let text = "J Hypertens 2008;26:403-11. https://doi.org/10.1097/HJH.0b013e\n3282f35c67 Epub\n\
            19. Next. Circulation 2019;139:e56-528. https://doi.org/10.1161/CIR.000000000\n0000659 (2019)\n\
            20. Last. doi:10.1038/nature14539.\n21. Smith J.";
        let alternatives: Vec<_> = scan(text)
            .iter()
            .map(|m| m.alternative(text).map(|a| a.to_string()))
            .collect();
        assert_eq!(
            alternatives,
            [
                Some("doi:10.1097/hjh.0b013e3282f35c67".into()),
                Some("doi:10.1161/cir.0000000000000659".into()),
                // The next reference's number doesn't continue it.
                None,
            ]
        );
    }

    /// real-1 #131, #707, #1095, #1136: a line break inside a DOI read as
    /// a space, after a `.` (invented DOIs).
    #[test]
    fn dois_split_by_a_space_after_a_dot_have_the_joined_alternative() {
        let alternative = |text: &str| {
            let m = &scan(text)[0];
            m.alternative(text).map(|id| id.to_string())
        };
        for (text, joined) in [
            (
                "Soc. 72:1. doi: 10.1016/j. techsoc.2021.10216",
                "doi:10.1016/j.techsoc.2021.10216",
            ),
            (
                "(doi:10.1073/pnas. 0711034104)",
                "doi:10.1073/pnas.0711034104",
            ),
            (
                "(doi:10.1103/PhysRevE. 68.026114)",
                "doi:10.1103/physreve.68.026114",
            ),
            (
                "DOI: 10.1016/j. humimm. 2012.04.026.",
                "doi:10.1016/j.humimm.2012.04.026",
            ),
            (
                "https://doi.org/10.1097/01. brs.0000251751.20508.85.",
                "doi:10.1097/01.brs.0000251751.20508.85",
            ),
        ] {
            assert_eq!(alternative(text).as_deref(), Some(joined), "{text}");
        }
        // A sentence after the DOI, a word without a digit, the next
        // reference or a label: none.
        for text in [
            "doi:10.1016/j.cell.2020.01.001. Epub 2020 Jan 5.",
            "doi:10.1016/j.cell.2020.01.001. See also 12.",
            "doi:10.1016/j.cell.2020.01.001. 2020;5:12",
            "doi:10.1016/j.cell.2020.01.001.\n21. Smith J.",
            "doi:10.1016/j.cell.2020.01.001. PMID: 31",
            "doi:10.1016/j.cell.2020.01.001 2020",
        ] {
            assert_eq!(alternative(text), None, "{text}");
        }
    }

    #[test]
    fn dois_split_by_a_space_after_a_hyphen_have_the_joined_alternative() {
        // real-2 #494: an ISSN's hyphen ending the line, read as a space.
        let text = "J Pers Soc Psychol. 1986;51(6):1173-1182. https://doi.org/10.1037//0022- 3514.51.6.1173";
        let m = &scan(text)[0];
        assert_eq!(
            m.alternative(text).map(|id| id.to_string()).as_deref(),
            Some("doi:10.1037//0022-3514.51.6.1173")
        );
        // A word with no digit, or a label, after it: none.
        for text in ["doi:10.1037/abc- See also", "doi:10.1037/abc- PMID: 31"] {
            assert!(
                scan(text).iter().all(|m| m.alternative(text).is_none()),
                "{text}"
            );
        }
    }

    #[test]
    fn dois_broken_at_a_hyphen_have_an_alternative() {
        let text = "see https://doi.org/10.1038/nat-\n   ure14539 and doi:10.1/x";
        let m = &scan(text)[0];
        assert_eq!(m.id.to_string(), "doi:10.1038/nat-ure14539");
        assert_eq!(
            m.alternative(text).map(|id| id.to_string()).as_deref(),
            Some("doi:10.1038/nature14539")
        );
        // Not broken at a hyphen, or not broken at all: none.
        let text = "doi:10.1016/j.cell.\n2020.01.001 doi:10.1038/s41586-020-2649-2";
        assert!(scan(text).iter().all(|m| m.alternative(text).is_none()));
    }

    /// Found by fuzzing: a soft hyphen ending a DOI's line, the next not
    /// continuing it, was read as a hyphen ending the DOI.
    #[test]
    fn soft_hyphens_ending_a_mention_are_not_part_of_it() {
        let text = "doi:10.1097/HJH.0b013e\u{AD}\n18. Smith A";
        assert_eq!(
            found(text),
            [("doi:10.1097/hjh.0b013e".into(), "doi:10.1097/HJH.0b013e")]
        );
        // Continued on the next line, the DOI is mended as before.
        let text = "doi:10.1097/HJH.0b013e\u{AD}\n3282f35c67";
        let m = &scan(text)[0];
        assert_eq!(m.id.to_string(), "doi:10.1097/hjh.0b013e-3282f35c67");
        assert_eq!(
            m.alternative(text).map(|id| id.to_string()).as_deref(),
            Some("doi:10.1097/hjh.0b013e3282f35c67")
        );
    }

    /// Each mention once walked its whole line, several times over: a
    /// minified file of 40,000 took minutes.
    #[test]
    fn a_long_line_of_mentions_is_read_promptly() {
        let one = "é doi:10.1038/nature14539, ";
        let text = one.repeat(40_000);
        let started = std::time::Instant::now();
        let mentions = scan(&text);
        for m in &mentions {
            m.alternative(&text);
        }
        let took = started.elapsed();
        assert!(took.as_secs() < 10, "took {took:?}");
        assert_eq!(mentions.len(), 40_000);
        let width = one.chars().count();
        assert!((mentions.iter().enumerate()).all(|(i, m)| m.column == i * width + 3));
    }

    #[test]
    fn links_ending_their_line_stay_whole() {
        assert_eq!(
            found("see doi:10.1038/nature14539.\nNature reviewed it, PMC6716493"),
            [
                ("doi:10.1038/nature14539".into(), "doi:10.1038/nature14539"),
                ("pmcid:PMC6716493".into(), "PMC6716493"),
            ]
        );
        assert_eq!(
            found("https://doi.org/10.1234/x.y-z\narXiv:1706.03762 https://pubmed.ncbi.nlm.nih.gov/31452104/").len(),
            3,
            "a link starting the next line is another"
        );
        assert_eq!(
            found("DOI: 10.1056/NEJMoa1302097.\n18. Smith A")[0].1,
            "DOI: 10.1056/NEJMoa1302097",
            "the next reference's number doesn't continue it"
        );
        assert_eq!(
            found("https://pubmed.ncbi.nlm.nih.gov/31452104/\nincidence")[0].1,
            "https://pubmed.ncbi.nlm.nih.gov/31452104/",
            "a word that leaves the id as it was doesn't continue it"
        );
        assert_eq!(
            found("https://pubmed.ncbi.nlm.nih.gov/31452104/\n10.1001/jama.2014.2135").len(),
            2,
            "a continuation that turns one kind into another is another mention"
        );
        for next in [
            "meta-analysis",
            "10.1001/jama.2014.2135",
            "10.5 mg",
            "www.example.com",
        ] {
            let text = format!("doi:10.1016/S0140-6736(10)60835-5\n{next}");
            assert_eq!(found(&text)[0].1, "doi:10.1016/S0140-6736(10)60835-5");
        }
        for next in ["2015 was a good year", "2015. A good year"] {
            let text = format!("doi:10.1038/nature14539\n{next}");
            assert_eq!(found(&text)[0].1, "doi:10.1038/nature14539");
        }
    }

    /// A user's tool: in Markdown frontmatter, a DOI ending its line read
    /// on into the next key (`…315909pdf_url`), or had it as its
    /// alternative (`…kel163adoi`).
    #[test]
    fn a_key_label_starting_the_next_line_never_continues_a_doi() {
        for next in [
            "pdf_url: https://gut.bmj.com/x.pdf",
            "doi: 10.1/x",
            "PMID: 1",
            "url:",
        ] {
            let text = format!("doi: 10.1136/gutjnl-2017-315909\n{next}");
            let m = &scan(&text)[0];
            assert_eq!(m.id.to_string(), "doi:10.1136/gutjnl-2017-315909", "{next}");
            assert_eq!(&text[m.span.clone()], "doi: 10.1136/gutjnl-2017-315909");
            assert_eq!(m.alternative(&text), None, "{next}");
        }
        let text = "url: https://doi.org/10.1093/rheumatology/kel163a\ndoi: 10.1093/x\n";
        assert_eq!(scan(text)[0].alternative(text), None);
        // Broken after a slash or a hyphen, the same.
        for written in ["doi: 10.1136/", "https://doi.org/10.1136/gutjnl-"] {
            let text = format!("{written}\npdf_url: https://gut.bmj.com/x.pdf");
            assert!(
                scan(&text)
                    .iter()
                    .all(|m| !m.id.to_string().contains("pdf_url")),
                "{written}"
            );
        }
        // A word that isn't a label still continues it, as a PDF wraps it.
        let text = "https://doi.org/10.1097/HJH.0b013e\n3282f35c67";
        assert_eq!(
            scan(text)[0].id.to_string(),
            "doi:10.1097/hjh.0b013e3282f35c67"
        );
    }

    #[test]
    fn brackets_inside_a_doi_stay() {
        assert_eq!(
            found("Lancet (10.1016/S0140-6736(10)60835-5)."),
            [(
                "doi:10.1016/s0140-6736(10)60835-5".into(),
                "10.1016/S0140-6736(10)60835-5"
            )]
        );
    }

    #[test]
    fn labels_join_their_values() {
        assert_eq!(
            // The last isn't a DOI: registrant codes have four digits or more.
            found("PMID: 30252312; ISBN 978-0-262-03561-3, doi: 10.1/abcd"),
            [
                ("pmid:30252312".into(), "PMID: 30252312"),
                ("isbn:9780262035613".into(), "ISBN 978-0-262-03561-3"),
            ]
        );
        assert_eq!(
            found("DOI: 10.1056/NEJMoa1302097"),
            [(
                "doi:10.1056/nejmoa1302097".into(),
                "DOI: 10.1056/NEJMoa1302097"
            )]
        );
    }

    #[test]
    fn a_prefixed_id_after_a_label_is_its_own_mention() {
        assert_eq!(
            found("doi, doi:10.1056/NEJMoa1302097 and see PMID pmid:30252312"),
            [
                (
                    "doi:10.1056/nejmoa1302097".into(),
                    "doi:10.1056/NEJMoa1302097"
                ),
                ("pmid:30252312".into(), "pmid:30252312"),
            ]
        );
    }

    #[test]
    fn markdown_links_and_tables() {
        assert_eq!(
            found("[PEITHO](https://doi.org/10.1056/NEJMoa1302097) |PMC6716493| [[NBK526056]]"),
            [
                (
                    "doi:10.1056/nejmoa1302097".into(),
                    "https://doi.org/10.1056/NEJMoa1302097"
                ),
                ("pmcid:PMC6716493".into(), "PMC6716493"),
                ("nbk:NBK526056".into(), "NBK526056"),
            ]
        );
    }

    #[test]
    fn ambiguous_shapes_need_a_prefix_or_url() {
        assert!(found("In 1706.03762 cases, W1 and 31452104 patients; p 2017.1234").is_empty());
        assert_eq!(
            found("arXiv:1706.03762v5 and https://pubmed.ncbi.nlm.nih.gov/31452104/"),
            [
                ("arxiv:1706.03762v5".into(), "arXiv:1706.03762v5"),
                (
                    "pmid:31452104".into(),
                    "https://pubmed.ncbi.nlm.nih.gov/31452104/"
                ),
            ]
        );
    }

    #[test]
    fn publishers_article_pages_are_read_as_their_identifiers() {
        let text = "Deep learning https://www.nature.com/articles/nature14539.\n\
            Solar cookers: <https://www.sciencedirect.com/science/article/pii/S2772940026000032>\n\
            [Huang](https://www.thelancet.com/journals/lancet/article/PIIS0140-6736(20)30183-5/fulltext)\n\
            Cell: www.cell.com/cell/fulltext/S0092-8674(20)30229-4, and\n\
            onlinelibrary.wiley.com/doi/10.1111/anae.15000 or arxiv.org/pdf/1706.03762v2\n\
            not https://www.nature.com/subjects/machine-learning nor \
            https://www.sciencedirect.com/journal/the-lancet nor nature.com/articles?type=article";
        assert_eq!(
            found(text),
            [
                (
                    "doi:10.1038/nature14539".into(),
                    "https://www.nature.com/articles/nature14539"
                ),
                (
                    "pii:S2772940026000032".into(),
                    "https://www.sciencedirect.com/science/article/pii/S2772940026000032"
                ),
                (
                    "pii:S0140673620301835".into(),
                    "https://www.thelancet.com/journals/lancet/article/PIIS0140-6736(20)30183-5/fulltext"
                ),
                (
                    "pii:S0092867420302294".into(),
                    "www.cell.com/cell/fulltext/S0092-8674(20)30229-4"
                ),
                (
                    "doi:10.1111/anae.15000".into(),
                    "onlinelibrary.wiley.com/doi/10.1111/anae.15000"
                ),
                ("arxiv:1706.03762v2".into(), "arxiv.org/pdf/1706.03762v2"),
            ]
        );
        assert!(scan(text).iter().all(|m| m.from_url));
    }

    #[test]
    fn a_doi_in_an_addresss_query_ends_with_its_value() {
        for (text, doi) in [
            (
                "https://journals.plos.org/plosone/article/file?id=10.1371/journal.pone.0000001&type=printable",
                "doi:10.1371/journal.pone.0000001",
            ),
            (
                "https://example.org/get?doi=10.1371%2Fjournal.pone.0000001#abstract",
                "doi:10.1371/journal.pone.0000001",
            ),
            // Outside one, the DOI's own.
            ("see:10.1002/a&b#c", "doi:10.1002/a&b#c"),
        ] {
            let ids: Vec<String> = scan(text).iter().map(|m| m.id.to_string()).collect();
            assert_eq!(ids, [doi], "{text}");
        }
    }

    #[test]
    fn mentions_say_whether_they_were_written_as_addresses() {
        let text = "doi:10.1056/NEJMoa1302097 DOI: https://doi.org/10.1056/NEJMoa1302097 \
            10.1001/jama.2014.2135 PMID: 31452104 https://pubmed.ncbi.nlm.nih.gov/31452104/ \
            pii:S0140-6736(20)30183-5 info:doi/10.1145/3368089 see:10.1145/3368089 \
            doi.org/10.1145/3368089 PMC6716493 arXiv:1706.03762";
        let read: Vec<(String, bool)> = scan(text)
            .into_iter()
            .map(|m| (text[m.span].to_owned(), m.from_url))
            .collect();
        let want = [
            ("doi:10.1056/NEJMoa1302097", false),
            ("DOI: https://doi.org/10.1056/NEJMoa1302097", true),
            ("10.1001/jama.2014.2135", false),
            ("PMID: 31452104", false),
            ("https://pubmed.ncbi.nlm.nih.gov/31452104/", true),
            ("pii:S0140-6736(20)30183-5", false),
            ("info:doi/10.1145/3368089", false),
            ("see:10.1145/3368089", false),
            ("doi.org/10.1145/3368089", true),
            ("PMC6716493", false),
            ("arXiv:1706.03762", false),
        ];
        let want: Vec<(String, bool)> = want.iter().map(|&(t, u)| (t.to_owned(), u)).collect();
        assert_eq!(read, want);
        // Mended across a line break, still an address.
        let text = "http://dx.doi.org/10.1017/\n   S1049023X15004653.";
        assert!(scan(text)[0].from_url);
    }

    #[test]
    fn lines_columns_and_spans_locate_each_mention() {
        let text = "Title\r\n  café 10.1234/abcd\nsee PMC1";
        let m = scan(text);
        assert_eq!((m[0].line, m[0].column), (2, 8), "columns count characters");
        assert_eq!(&text[m[0].span.clone()], "10.1234/abcd");
        assert_eq!((m[1].line, m[1].column), (3, 5));
        assert_eq!(&text[m[1].span.clone()], "PMC1");
    }
}
