//! Another work under one heading: a reference giving a record's main
//! title, then a subtitle of its own ("Prognosis and prognostic research:
//! application and impact …" for "…: what, why, and how?").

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
