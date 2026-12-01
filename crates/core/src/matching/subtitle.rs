//! Another work under one heading: a reference giving a record's main
//! title, then a subtitle of its own ("Prognosis and prognostic research:
//! application and impact …" for "…: what, why, and how?"); or another
//! number of a numbered series ("RFC 7159" for RFC 8259).

use super::Claim;
use super::authors::near;
use super::text::{Normalised, content_words, normalise, words};
use super::titles::{main_title, unmarked};

/// Whether `text` gives `title`'s main title, two words or more, then a
/// colon and a subtitle of its own whose words are none of the title's
/// subtitle's
/// (two content words or more): another paper of a series ("Prognosis and
/// prognostic research: …"), or another work under one heading
/// ("Communities of practice: …"). Not the record's whole title given,
/// nor a main title alone.
pub(super) fn other_subtitle(text: &Normalised, title: &str) -> bool {
    let title = unmarked(title);
    let main = main_title(title);
    let Some(subtitle) = title
        .get(main.len()..)
        .and_then(|rest| rest.find(char::is_alphanumeric).map(|at| &rest[at..]))
    else {
        return false;
    };
    let own = content_words(subtitle);
    let main = words(main);
    let whole = normalise(title);
    if own.len() < 2 || main.len() < 2 || text.words.join(" ").contains(&whole) {
        return false;
    }
    let n = main.len();
    text.words
        .windows(n)
        .enumerate()
        .filter(|(_, run)| *run == main.as_slice())
        .any(|(at, _)| {
            let end = at + n;
            let Some(next) = text.spans.get(end) else {
                return false;
            };
            // A subtitle given: a colon after the main title (a dash may
            // stand before the journal: "… negation reflex — Psychosis").
            let gap = &text.raw[text.spans[end - 1].end..next.start];
            if !gap.trim().starts_with(':') {
                return false;
            }
            // Its words, to the sentence's end.
            let mut stop = end + 1;
            while stop < text.words.len() && !text.linked[stop] && text.one_sentence(stop - 1, stop)
            {
                stop += 1;
            }
            // Words, not an identifier or a year (": 2406.14737").
            let cited: Vec<String> = content_words(&text.words[end..stop].join(" "))
                .into_iter()
                .filter(|w| w.chars().any(char::is_alphabetic))
                .collect();
            !cited.is_empty()
                && cited
                    .iter()
                    .all(|w| !own.iter().any(|o| o == w || near(o, w)))
        })
}

/// Whether the claim cites a Request for Comments by its number ("RFC
/// 7159", ".../html/rfc7159") and the record is another of them: RFCs
/// obsoleted by a later one keep their title (RFC 8259 is "The JavaScript
/// Object Notation (JSON) Data Interchange Format", as 7159 and 7158 are).
pub(super) fn other_number(claim: &Claim, record: &crate::record::SourceRecord) -> bool {
    let number = |s: &str| -> Option<String> {
        let at = s.find("rfc")? + 3;
        let digits: String = s[at..]
            .trim_start_matches([' ', '-'])
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        (!digits.is_empty()).then_some(digits)
    };
    let Some(own) = record.ids.iter().find_map(|id| {
        id.to_string()
            .strip_prefix("doi:10.17487/")
            .and_then(number)
    }) else {
        return false;
    };
    let text = claim
        .text
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let mut cited = Vec::new();
    let mut rest = text.as_str();
    while let Some(at) = rest.find("rfc") {
        if let Some(n) = number(&rest[at..]) {
            cited.push(n);
        }
        rest = &rest[at + 3..];
    }
    !cited.is_empty() && !cited.contains(&own)
}
