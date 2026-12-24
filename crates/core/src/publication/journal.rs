//! Comparing journal names: one name abbreviating another ("N Engl J Med"),
//! initials ("NEJM"), a journal clearly another, sister journals and sections.

use crate::matching::normalise;

/// Words a journal abbreviation leaves out.
pub(super) const JOURNAL_STOPWORDS: &[&str] = &[
    "the", "of", "and", "for", "in", "on", "de", "der", "des", "du", "la", "le", "und", "fur",
    "fuer", "et", "y", "di", "del", "della", "voor", "do", "da", "dos", "das",
];

/// A journal's names, where a record gives several apart by a slash: one
/// name twice (OpenAlex's "Physical review. D/Physical review. D."), or
/// in two languages. Each of two words or more, else the slash is the
/// name's own ("AIDS/HIV Research").
fn names(name: &str) -> Vec<&str> {
    let parts: Vec<&str> = name.split('/').map(str::trim).collect();
    if parts.len() > 1 && parts.iter().all(|p| significant(p).len() > 1) {
        parts
    } else {
        vec![name]
    }
}

/// `test` over every pairing of `a`'s and `b`'s [`names`], when either
/// has several: whether it holds for `all` of them, else for any. `None`
/// for two names of one each.
fn over_names(a: &str, b: &str, test: impl Fn(&str, &str) -> bool, all: bool) -> Option<bool> {
    let (a, b) = (names(a), names(b));
    if a.len() == 1 && b.len() == 1 {
        return None;
    }
    let mut pairs = a.iter().flat_map(|x| b.iter().map(move |y| (*x, *y)));
    Some(if all {
        pairs.all(|(x, y)| test(x, y))
    } else {
        pairs.any(|(x, y)| test(x, y))
    })
}

/// Whether two journal names are the same journal: equal, or one
/// abbreviates the other.
pub fn same_journal(a: &str, b: &str) -> bool {
    if let Some(any) = over_names(a, b, same_journal, false) {
        return any;
    }
    // Or one is the other's name before a subtitle describing it
    // ("Pflugers Arch" for "Pflügers Archiv - European Journal of
    // Physiology"), or with a hyphenated word written whole, in a name of
    // more ("Eur Arch Otorhinolaryngol" for "… Oto-Rhino-Laryngology";
    // "Neuron" is not "Neuro-Oncology").
    let main = |x: &str, y: &str| {
        main_name(y).is_some_and(|m| m != y && same_journal(x, m))
            || (y.contains('-') && significant(x).len() > 1 && same_journal(x, &y.replace('-', "")))
    };
    let (sa, sb) = (significant(a), significant(b));
    (!sa.is_empty() && (sa == sb || abbreviates(&sa, &sb) || abbreviates(&sb, &sa)))
        || main(a, b)
        || main(b, a)
}

/// Whether `cited` is clearly another journal than `actual`, not just
/// named in a way [`same_journal`] doesn't see: neither name, in full or
/// abbreviated (spelling aside: "Anaesth" for "Anesthesia"), runs inside
/// the other ("Proc Natl Acad Sci U S A" ↔ "Proceedings of the National
/// Academy of Sciences", "BMJ" ↔ "BMJ (Clinical research ed.)"), nor
/// abbreviates the other's words in order, leaving some out ("Proc Biol
/// Sci" ↔ "Proceedings of the Royal Society B: Biological Sciences"), nor
/// is either the initials of a run of the other's words ("PNAS"). "Environ
/// Sci Technol" is not "Environment International". A sister journal is
/// another, though one name runs inside the other ([`sister_journal`]:
/// "JAMA" for JAMA Internal Medicine).
pub fn other_journal(cited: &str, actual: &str) -> bool {
    other_journal_as(cited, actual, false)
}

/// [`other_journal`] for a journal read from a reference's text, which
/// may be cut short ([`sister_journal_as`]).
pub(crate) fn other_journal_read(cited: &str, actual: &str) -> bool {
    other_journal_as(cited, actual, true)
}

fn other_journal_as(cited: &str, actual: &str, read: bool) -> bool {
    if let Some(all) = over_names(cited, actual, |c, a| other_journal_as(c, a, read), true) {
        return all;
    }
    if initials_head(cited, actual) {
        return false;
    }
    let (c, a) = (significant(cited), significant(actual));
    if c.is_empty() || a.is_empty() || same_journal(cited, actual) {
        return false;
    }
    if sister_journal_as(cited, actual, read) {
        return true;
    }
    if let ([c], [a]) = (&c[..], &a[..])
        && plural_of(c, a)
    {
        return true;
    }
    let inside = |short: &[String], long: &[String]| {
        long.windows(short.len()).any(|run| {
            run.iter()
                .zip(short)
                .all(|(f, s)| loosely_abbreviates(s, f) || loosely_abbreviates(f, s))
        }) || abbreviates_in_order(short, long)
            || short.iter().any(|w| {
                (1..=long.len())
                    .flat_map(|n| long.windows(n))
                    .any(|run| run.len() > 1 && is_initials(w, run))
            })
    };
    !(inside(&c, &a) || inside(&a, &c))
}

/// Words a journal's name may carry that say where or how it's published,
/// not what it is: NLM's place qualifiers as Zotero writes them without
/// their brackets ("Lancet Lond Engl", "Proceedings … of the United
/// States of America"), an edition, and articles in other languages ("Das
/// Gesundheitswesen").
const QUALIFIER_WORDS: &[&str] = &[
    "london", "lond", "england", "engl", "united", "states", "america", "usa", "uk", "york",
    "online", "print", "ed", "edn", "edition", "das", "die", "les", "los", "las", "il", "lo", "el",
    "gli", "do", "da", "dos", "a", "an",
];

/// Words saying a subtitle describes the journal rather than naming a
/// subject of its own ("BJOG: An International Journal of Obstetrics &
/// Gynaecology", "Industrial Relations: A Journal of Economy and Society",
/// "Nihon yakurigaku zasshi. Folia pharmacologica Japonica").
const DESCRIPTIVE_WORDS: &[&str] = &[
    "journal",
    "journals",
    "international",
    "official",
    "revista",
    "revue",
    "zeitschrift",
    "rivista",
    "folia",
    "acta",
    "bulletin",
    "organ",
    "publication",
    "society",
    "association",
    "interdisciplinary",
];

/// Whether `cited` is a sister journal of `actual`'s, of the same family
/// and publisher: one name is the other's with subject words of its own
/// ("The Lancet" for The Lancet Oncology, "JAMA" for JAMA Internal
/// Medicine, "Nature" for Nature Medicine, "Diabetes" for Diabetes Care,
/// "Circulation" for "Circulation: Heart Failure"; "JCO Oncol Pract" for
/// the Journal of Clinical Oncology, "NEJM Evid" for the New England
/// Journal of Medicine). The words the two share abbreviate each other,
/// or are a name's initials ("JCO", "JACC"); what's left over on either
/// side tells the journal apart, unless it's what an acronym stands for
/// ("JAMA: The Journal of the American Medical Association", "MMWR Morb
/// Mortal Wkly Rep"), a series letter, a structural word ("Section",
/// "Royal Society"), a place, edition or article (`QUALIFIER_WORDS`),
/// in brackets ("BMJ (Clinical research ed.)"), or a subtitle that
/// describes the journal (`DESCRIPTIVE_WORDS`, or one after a series
/// letter: "Physical review. B, Condensed matter"). An abbreviation
/// leaving words out in order ("Proc Biol Sci" for "Proceedings of the
/// Royal Society B: Biological Sciences") is the same journal, not a
/// sister.
pub fn sister_journal(cited: &str, actual: &str) -> bool {
    sister_journal_as(cited, actual, false)
}

/// [`sister_journal`], with `read` for a journal read from a reference's
/// text: a reading may run on from the title's end ("… Smoker and in
/// COPD. PLOS One"), so any part of it after a stop that is the journal
/// is; and it may be cut short after a dotted abbreviation ("Theory" of
/// "IEEE Trans. Inform. Theory."), so the record's name ending in it is no
/// sister ("Energy" for Applied Energy goes untold).
pub(crate) fn sister_journal_as(cited: &str, actual: &str, read: bool) -> bool {
    if let Some(all) = over_names(cited, actual, |c, a| sister_journal_as(c, a, read), true) {
        return all;
    }
    if initials_head(cited, actual) {
        return false;
    }
    let readings: Vec<&str> = if read {
        std::iter::once(cited)
            .chain(cited.match_indices(". ").map(|(i, _)| &cited[i + 2..]))
            .collect()
    } else {
        vec![cited]
    };
    readings.iter().all(|cited| {
        sister_names(cited, actual, read)
            && main_name(actual).is_none_or(|main| sister_names(cited, main, read))
            && main_name(cited).is_none_or(|main| sister_names(main, actual, read))
    })
}

/// Whether `cited` opens with an acronym, before a colon, that is
/// `actual`'s initials: a journal renamed around its acronym ("OTJR:
/// Occupation, Participation and Health", formerly "The Occupational
/// Therapy Journal of Research").
fn initials_head(cited: &str, actual: &str) -> bool {
    let Some((head, _)) = cited.split_once(':') else {
        return false;
    };
    let head = head.trim();
    let full = significant(actual);
    head.chars().count() >= 3
        && head.chars().all(|c| c.is_ascii_uppercase())
        && full.len() >= 3
        && (is_initials(&head.to_ascii_lowercase(), &full)
            || loose_initials(&head.to_ascii_lowercase(), &full))
}

/// A journal's name before a subtitle that describes it, if it has one:
/// "BJOG" of "BJOG: An International Journal of Obstetrics &
/// Gynaecology", "Physical review. B" of "Physical review. B, Condensed
/// matter".
fn main_name(name: &str) -> Option<&str> {
    let (at, rest) = [": ", " : ", ". ", ", ", " - "]
        .iter()
        .filter_map(|sep| name.find(sep).map(|i| (i, &name[i + sep.len()..])))
        .min_by_key(|(i, _)| *i)?;
    let series_letter = |s: &str| {
        let s = s.trim();
        s.chars().count() == 1 && s.chars().all(char::is_alphabetic)
    };
    // A series letter, then its subject: "Physical review. B, Condensed
    // matter", "Proceedings of the Royal Society B: Biological Sciences".
    let head_len = rest.find([',', ':']).unwrap_or(rest.len());
    if series_letter(&rest[..head_len]) {
        return Some(&name[..name.len() - rest.len() + head_len]);
    }
    if name[..at].rsplit(' ').next().is_some_and(series_letter) {
        return Some(&name[..at]);
    }
    // Abbreviated too: "Injury, Int. J. Care Injured".
    let descriptive = significant(rest).iter().any(|w| {
        DESCRIPTIVE_WORDS
            .iter()
            .any(|d| w == d || abbreviates_word(w, d))
    }) || normalise(rest)
        .split(' ')
        .next()
        .is_some_and(|w| matches!(w, "a" | "an" | "the"));
    descriptive.then(|| &name[..at])
}

/// [`sister_journal_as`] for two names as they stand.
fn sister_names(cited: &str, actual: &str, read: bool) -> bool {
    let unbracketed = |name: &str| {
        let mut depth = 0usize;
        name.chars()
            .filter(|&c| {
                match c {
                    '(' | '[' => depth += 1,
                    ')' | ']' => depth = depth.saturating_sub(1),
                    _ => return depth == 0,
                }
                false
            })
            .collect::<String>()
    };
    let (c, a) = (
        significant(&unbracketed(cited)),
        significant(&unbracketed(actual)),
    );
    if c.is_empty() || a.is_empty() || c == a || abbreviates(&c, &a) || abbreviates(&a, &c) {
        return false;
    }
    let pair = |x: &str, y: &str| loosely_abbreviates(x, y) || loosely_abbreviates(y, x);
    let shared_in = |name: &[String], other: &[String]| -> Vec<usize> {
        (0..name.len())
            .filter(|&i| {
                other.iter().any(|o| pair(&name[i], o))
                    || initials_of_run(&name[i], other).is_some()
                    || other
                        .iter()
                        .filter_map(|o| initials_of_run(o, name))
                        .any(|run| run.contains(&i))
            })
            .collect()
    };
    let shared = shared_in(&a, &c);
    if shared.is_empty() {
        return false;
    }
    let (own_c, own_a) = (distinguishing(&c, &a), distinguishing(&a, &c));
    // Read from text, the cited name may be the record's cut short: the
    // record's own words all before the words they share.
    if read && own_c.is_empty() && own_a.iter().all(|&i| i < shared[0]) {
        return false;
    }
    // A society's acronym before the journal's own name, which its
    // abbreviation leaves out: "J Wireless Com Network" for the "EURASIP
    // Journal on Wireless Communications and Networking", "Trans Inf
    // Theory" for "IEEE Transactions on …" (not "Oncology" for JAMA
    // Oncology: the name kept begins with the journal's form).
    let society = unbracketed(actual)
        .split_whitespace()
        .next()
        .is_some_and(|w| w.len() >= 3 && w.chars().all(|ch| ch.is_ascii_uppercase()));
    if society
        && own_c.is_empty()
        && own_a == [0]
        && a.get(1).is_some_and(|form| {
            FORM_WORDS.contains(&form.as_str()) && c.first().is_some_and(|w| pair(w, form))
        })
    {
        return false;
    }
    !(own_c.is_empty() && own_a.is_empty())
}

/// Words a journal's name begins with to say what form it takes.
const FORM_WORDS: &[&str] = &[
    "journal",
    "transactions",
    "proceedings",
    "letters",
    "annals",
    "archives",
    "reviews",
    "review",
    "reports",
    "bulletin",
];

/// Words naming a section a journal may number in its own volumes.
const SECTION_WORDS: &[&str] = &[
    "letters",
    "letter",
    "lett",
    "supplement",
    "supplements",
    "suppl",
    "supp",
    // The American Economic Review's May issue: "AER: Papers &
    // Proceedings".
    "papers",
    "proceedings",
];

/// Whether `cited` names a section of `actual`: its name with section
/// words only ([`SECTION_WORDS`]: "The Astrophysical Journal Letters" of
/// The Astrophysical Journal, whose letters its volumes numbered until
/// 2010). Only at the record's own volume and page is it the journal.
pub(crate) fn section_of(cited: &str, actual: &str) -> bool {
    if let Some(any) = over_names(cited, actual, section_of, false) {
        return any;
    }
    let (c, a) = (significant(cited), significant(actual));
    let own_c = distinguishing(&c, &a);
    !own_c.is_empty()
        && distinguishing(&a, &c).is_empty()
        && own_c
            .iter()
            .all(|&i| SECTION_WORDS.contains(&c[i].as_str()))
}

/// The run of `full`'s words whose initials `word` is ("jco" in "journal
/// clinical oncology"), as a range, if any.
fn initials_of_run(word: &str, full: &[String]) -> Option<std::ops::Range<usize>> {
    let n = word.chars().count();
    (n > 1 && n <= full.len())
        .then(|| (0..=full.len() - n).find(|&i| is_initials(word, &full[i..i + n])))
        .flatten()
        .map(|i| i..i + n)
}

/// The positions of `name`'s subject words of its own beside `other` (both
/// [`significant`]): words that neither abbreviate nor are abbreviated by
/// any of `other`'s, aren't in a run whose initials are one of `other`'s
/// words (or of its own: "JAMA" beside "Journal of the American Medical
/// Association"), and are no initials of a run of `other`'s; a series
/// letter, structural word or qualifier is none.
fn distinguishing(name: &[String], other: &[String]) -> Vec<usize> {
    let pair = |x: &str, y: &str| loosely_abbreviates(x, y) || loosely_abbreviates(y, x);
    let spelt_out: Vec<std::ops::Range<usize>> = other
        .iter()
        .chain(name)
        .filter_map(|w| initials_of_run(w, name))
        .collect();
    // Two words run together on one side ("Cardiothorac" for "Cardio-
    // Thoracic").
    let joined = |i: usize| {
        [i.checked_sub(1).map(|p| (p, i)), Some((i, i + 1))]
            .into_iter()
            .flatten()
            .filter(|&(_, y)| y < name.len())
            .any(|(x, y)| {
                let both = format!("{}{}", name[x], name[y]);
                other
                    .iter()
                    .any(|o| o.len() > name[x].len() && loosely_abbreviates(o, &both))
            })
    };
    (0..name.len())
        .filter(|&i| {
            let w = &name[i];
            w.chars().count() > 1
                && !w.chars().all(|c| c.is_ascii_digit())
                && !STRUCTURAL_WORDS.contains(&w.as_str())
                && !QUALIFIER_WORDS.contains(&w.as_str())
                && !other.iter().any(|o| pair(w, o))
                && initials_of_run(w, other).is_none()
                && !spelt_out.iter().any(|run| run.contains(&i))
                && !joined(i)
        })
        .collect()
}

/// Words of a full name an abbreviation may leave out, besides stopwords
/// and series letters: its structure, not its subject ("Am J Med" is not
/// the American Journal of Emergency Medicine).
const STRUCTURAL_WORDS: &[&str] = &["section", "part", "series", "royal", "society"];

/// Whether each of `short`'s words abbreviates one of `full`'s, in order,
/// with structural words of `full`'s left out between ("Acta Crystallogr
/// D" for "Acta Crystallographica Section D", "Proc Biol Sci" for
/// "Proceedings of the Royal Society B: Biological Sciences") or two run
/// together ("Cardiothorac" for "Cardio-Thoracic"). A long abbreviation
/// may carry a word the full name doesn't ("Lond" in "Philos Trans R Soc
/// Lond B Biol Sci"): one, among four or more that agree.
fn abbreviates_in_order(short: &[String], full: &[String]) -> bool {
    let structural = |w: &String| w.chars().count() == 1 || STRUCTURAL_WORDS.contains(&w.as_str());
    let mut rest = full;
    let mut missed = 0;
    for s in short {
        // As far as the first word that can't be left out.
        let reach = rest
            .iter()
            .position(|f| !structural(f))
            .map_or(rest.len(), |k| k + 1);
        let next = (0..reach).find_map(|i| {
            let joined = rest.get(i + 1).map(|next| format!("{}{next}", rest[i]));
            if loosely_abbreviates(s, &rest[i]) {
                Some(i + 1)
            } else {
                joined
                    .is_some_and(|j| loosely_abbreviates(s, &j))
                    .then_some(i + 2)
            }
        });
        match next {
            Some(next) => rest = &rest[next..],
            None => missed += 1,
        }
    }
    missed == 0 || (missed == 1 && short.len() > 4)
}

/// [`abbreviates_word`], or the same with vowels dropped after the first
/// letter, for spellings that differ ("anaesth" ↔ "anesthesia",
/// "paediatr" ↔ "pediatrics"): for four letters or more, so that a short
/// word ("Gut") isn't any word with its consonants ("Gastroenterology").
fn loosely_abbreviates(short: &str, full: &str) -> bool {
    if short.chars().count() < 4 || BEGINNINGS.contains(&short) {
        return abbreviates_word(short, full);
    }
    let skeleton = |w: &str| -> String {
        let mut chars = w.chars();
        chars
            .next()
            .into_iter()
            .chain(chars.filter(|c| !"aeiouy".contains(*c)))
            .collect()
    };
    abbreviates_word(short, full) || abbreviates_word(&skeleton(short), &skeleton(full))
}

/// Whether `journal`, in full or abbreviated, appears in `words` (a
/// normalised reference, split into words). Not as a reference's other
/// words may: a one-word journal is named in full or by a prefix ("Circ"),
/// not any word with its letters ("mice" for "Medicine"), and a name's
/// initials ("SR", "N") are not a journal's.
pub(crate) fn journal_in(words: &[String], journal: &str) -> bool {
    if let [_, _, ..] = &names(journal)[..] {
        return names(journal).iter().any(|name| journal_in(words, name));
    }
    let full = significant(journal);
    if full.is_empty() {
        return false;
    }
    let text: Vec<&str> = words
        .iter()
        .map(String::as_str)
        .filter(|w| !JOURNAL_STOPWORDS.contains(w))
        .collect();
    if let [one] = &full[..] {
        return text.iter().any(|w| w.len() >= 3 && one.starts_with(w));
    }
    text.windows(full.len()).any(|run| {
        run.iter().any(|w| w.len() > 1)
            && run.iter().zip(&full).all(|(s, f)| abbreviates_word(s, f))
    }) || text.iter().any(|w| w.len() > 2 && is_initials(w, &full))
}

/// Whether `word` (normalised) is one of a journal's significant words
/// (from [`significant`]), or abbreviates one, or is its initials ("res"
/// or "erj" in "ERJ Open Research").
pub(crate) fn journal_word(word: &str, full: &[String]) -> bool {
    full.iter().any(|f| abbreviates_word(word, f)) || (full.len() > 1 && is_initials(word, full))
}

/// A journal name's words that tell it apart, normalised.
/// The article "A" inside a name ("CA: A Cancer Journal for Clinicians",
/// abbreviated "CA Cancer J Clin") is left out too; a series letter
/// ("Physical Review A", "Acta Crystallographica Section A: …") isn't.
/// A possessive's "s", split off by its apostrophe ("Women's", or
/// "Women s" as a record may lose it), is its word's: "womens", as an
/// abbreviation writes it ("J Midwifery Womens Health").
pub(crate) fn significant(name: &str) -> Vec<String> {
    let norm = normalise(name);
    let mut words: Vec<String> = Vec::new();
    for w in norm.split(' ').filter(|w| !w.is_empty()) {
        match words.last_mut() {
            Some(last)
                if w == "s"
                    && last.chars().count() > 1
                    && last.chars().all(char::is_alphabetic)
                    && !STRUCTURAL_WORDS.contains(&last.as_str())
                    && !JOURNAL_STOPWORDS.contains(&last.as_str()) =>
            {
                last.push('s');
            }
            _ => words.push(w.to_owned()),
        }
    }
    let article = |i: usize| {
        words[i] == "a"
            && i + 1 < words.len()
            && !(i > 0 && STRUCTURAL_WORDS.contains(&words[i - 1].as_str()))
    };
    // A joining word doesn't end a name: last, it's an abbreviation
    // ("Des" of "Curr Pharm Des", Current Pharmaceutical Design).
    let last = words.len().saturating_sub(1);
    words
        .iter()
        .enumerate()
        .filter(|&(i, w)| (i == last || !JOURNAL_STOPWORDS.contains(&w.as_str())) && !article(i))
        .map(|(_, w)| w.clone())
        .collect()
}

/// `short` abbreviates `full` word by word, or is its initials.
fn abbreviates(short: &[String], full: &[String]) -> bool {
    match short {
        [one] if full.len() > 1 => is_initials(one, full) || loose_initials(one, full),
        [one] if plural_of(one, &full[0]) => false,
        _ => {
            short.len() == full.len() && short.iter().zip(full).all(|(s, f)| abbreviates_word(s, f))
        }
    }
}

/// Abbreviations of the commonest words, which stand for the words that
/// begin with them and no others: "Nat Med" is not Nature Methods, nor
/// "Cancer Res" Cancer Reports, nor "J Clin Nurs" the Journal of Clinical
/// Neuroscience.
const BEGINNINGS: &[&str] = &["med", "nurs", "phys", "res"];

/// "med" for "medicine", "natl" for "national": same first letter, the
/// rest in order.
fn abbreviates_word(short: &str, full: &str) -> bool {
    if BEGINNINGS.contains(&short) {
        // "Physiol" is physiology's.
        return full.starts_with(short) && !(short == "phys" && full.starts_with("physio"));
    }
    let mut full_chars = full.chars();
    short.chars().next() == full.chars().next() && short.chars().all(|c| full_chars.any(|f| f == c))
}

/// Whether one word is the other with an "s": two journals, as whole names
/// ("Cancer" and "Cancers", "Cell" and "Cells").
fn plural_of(a: &str, b: &str) -> bool {
    a.strip_suffix('s') == Some(b) || b.strip_suffix('s') == Some(a)
}

fn is_initials(word: &str, full: &[String]) -> bool {
    word.chars().count() == full.len() && word.chars().zip(full).all(|(c, f)| f.starts_with(c))
}

/// Whether `word`, of four letters or more, is `full`'s initials written
/// loosely: each word's first letter or two, in order ("TREE" for
/// "Trends in Ecology & Evolution"). Only as a cited journal's whole
/// name: as any word of a reference ("tree") it would name too much.
fn loose_initials(word: &str, full: &[String]) -> bool {
    fn spelt(word: &[char], full: &[String]) -> bool {
        match full {
            [] => word.is_empty(),
            [first, rest @ ..] => (1..=2.min(word.len())).any(|n| {
                first.chars().take(n).eq(word[..n].iter().copied()) && spelt(&word[n..], rest)
            }),
        }
    }
    let word: Vec<char> = word.chars().collect();
    word.len() >= 4 && full.len() >= 2 && word.len() > full.len() && spelt(&word, full)
}

/// Whether `cited`, read as one word of a reference's ("PRD"), names the
/// journal `actual`: [`same_journal`], or the initials of a run of its
/// words ("PRD" of "Physical Review D: Particles, Fields, Gravitation
/// and Cosmology").
pub(crate) fn names_journal(cited: &str, actual: &str) -> bool {
    same_journal(cited, actual)
        || match &significant(cited)[..] {
            [one] => names(actual)
                .iter()
                .any(|name| initials_of_run(one, &significant(name)).is_some_and(|r| r.len() > 1)),
            _ => false,
        }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journals_match_their_abbreviations_and_initials() {
        for (a, b) in [
            ("N Engl J Med", "New England Journal of Medicine"),
            ("N. Engl. J. Med.", "The New England journal of medicine"),
            ("Lancet", "The Lancet"),
            ("NEJM", "New England Journal of Medicine"),
            ("JAMA", "Journal of the American Medical Association"),
            (
                "Am J Respir Crit Care Med",
                "American Journal of Respiratory and Critical Care Medicine",
            ),
            (
                "Proc Natl Acad Sci U S A",
                "Proceedings of the National Academy of Sciences of the United States of America",
            ),
            (
                "Cochrane Database Syst Rev",
                "Cochrane Database of Systematic Reviews",
            ),
            ("Circulation", "Circulation"),
            // The article "A" inside a name (app pre-test, #102).
            ("CA Cancer J Clin", "CA: A Cancer Journal for Clinicians"),
            ("CA Cancer J Clin", "CA A Cancer Journal for Clinicians"),
            ("Phys Rev A", "Physical Review A"),
            ("J Appl Physiol", "Journal of Applied Physiology"),
            ("Nat Med", "Nature Medicine"),
            ("Cancer Res", "Cancer Research"),
            ("J Clin Nurs", "Journal of Clinical Nursing"),
            ("J Phys Chem", "The Journal of Physical Chemistry"),
            // A possessive, its apostrophe dropped or split off (wild-5 #7).
            (
                "J Midwifery Womens Health",
                "Journal of Midwifery & Women's Health",
            ),
            (
                "J Midwifery Womens Health",
                "Journal of Midwifery & Women s Health",
            ),
            ("J Midwifery Womens Health", "J. Midwifery Women's Health"),
        ] {
            assert!(same_journal(a, b), "{a} ↔ {b}");
        }
        for (a, b) in [
            ("Lancet", "New England Journal of Medicine"),
            ("N Engl J Med", "Nature Medicine"),
            ("Ann Emerg Med", "Annals of Internal Medicine"),
            ("JAMA", "JAMA Internal Medicine"),
        ] {
            assert!(!same_journal(a, b), "{a} ≠ {b}");
        }
    }

    #[test]
    fn journals_are_found_inside_references() {
        let words =
            |s: &str| -> Vec<String> { normalise(s).split(' ').map(str::to_owned).collect() };
        let text = words("Daum RS, et al. N Engl J Med. 2017;376(26):2545-55.");
        assert!(journal_in(&text, "New England Journal of Medicine"));
        assert!(!journal_in(&text, "The Lancet"));
        assert!(journal_in(&words("Lancet 2010;376:23"), "The Lancet"));
        assert!(journal_in(&words("Circ 2010;121:23"), "Circulation"));
        assert!(journal_in(&words("Smith J. NEJM 2010"), "N Engl J Med"));
        // Names, initials and title words are not the journal.
        for (text, journal) in [
            ("Ragusa A, Rossi SR. Title. 2021", "Scientific Reports"),
            ("Doe J. Sepsis in mice. 2020", "Medicine"),
            ("Smith N. Title. 2020", "Nature"),
            ("Smith J. A. Title. 2020", "Journal of Anaesthesia"),
        ] {
            assert!(!journal_in(&words(text), journal), "{text}: {journal}");
        }
    }

    #[test]
    fn another_journal_is_clearly_another() {
        for (cited, actual) in [
            ("Environ Sci Technol", "Environment International"),
            (
                "Environmental Science & Technology",
                "Environment International",
            ),
            ("Lancet", "New England Journal of Medicine"),
            ("N Engl J Med", "Nature Medicine"),
            ("Ann Intern Med", "Annals of Emergency Medicine"),
            // Sister journals: the full name has a subject word the
            // abbreviation lacks.
            ("Am J Med", "American Journal of Emergency Medicine"),
            ("Ann Surg", "Annals of Thoracic Surgery"),
            // A series letter is not an article.
            ("Phys Rev A", "Physical Review B"),
            (
                "J Am Coll Cardiol",
                "Journal of the American College of Surgeons",
            ),
            // Sister journals of one family: a name inside the other with
            // subject words of its own (holdout-4's `w:sister-journal`).
            // Until round 5 "not clearly another".
            ("Lancet Infect Dis", "The Lancet"),
            ("The Lancet", "The Lancet Oncology"),
            ("Lancet", "The Lancet Infectious Diseases"),
            ("JAMA", "JAMA Internal Medicine"),
            ("JAMA Intern Med", "JAMA"),
            ("Nature", "Nature Medicine"),
            ("Cell", "Cell Reports"),
            ("BMJ", "BMJ Open"),
            ("Diabetes", "Diabetes Care"),
            ("Energy", "Applied Energy"),
            ("Pediatric Critical Care Medicine", "Critical Care Medicine"),
            ("JCO Oncol Pract", "Journal of Clinical Oncology"),
            ("NEJM Evid", "New England Journal of Medicine"),
            (
                "JACC Heart Fail",
                "Journal of the American College of Cardiology",
            ),
            ("JACS Au", "Journal of the American Chemical Society"),
            ("AJPM Focus", "American Journal of Preventive Medicine"),
            (
                "International Journal of Nursing Studies Advances",
                "International Journal of Nursing Studies",
            ),
            ("Circulation", "Circulation: Heart Failure"),
            // A journal's name with its form left out (holdout-5 #750),
            // or a family's brand: another journal.
            ("Hand Therapy", "Journal of Hand Therapy"),
            ("Oncology", "JAMA Oncology"),
            // An abbreviation spelt with another word's letters.
            ("Nat Med", "Nature Methods"),
            ("Cell Res", "Cell Reports"),
            ("Cancer Res", "Cancer Reports"),
            ("Nurs Res", "Nursing Reports"),
            ("Nutr Res", "Nutrition Reviews"),
            ("J Clin Nurs", "Journal of Clinical Neuroscience"),
            ("J Appl Phys", "Journal of Applied Physiology"),
            // A plural.
            ("Cancer", "Cancers"),
            ("Cells", "Cell"),
            ("Vaccine", "Vaccines"),
            ("Animal", "Animals"),
            // A word with a name's consonants isn't its abbreviation.
            ("BMJ Open Gastroenterology", "Gut"),
        ] {
            assert!(other_journal(cited, actual), "{cited} ≠ {actual}");
        }
        for (cited, actual) in [
            ("Environ Int", "Environment International"),
            ("N Engl J Med", "New England Journal of Medicine"),
            ("New England Journal of Medicine", "N Engl J Med"),
            ("Lancet", "The Lancet"),
            ("The Lancet", "Lancet"),
            ("Br Med J", "BMJ"),
            ("BMJ", "BMJ (Clinical research ed.)"),
            (
                "Proc Natl Acad Sci U S A",
                "Proceedings of the National Academy of Sciences",
            ),
            (
                "PNAS",
                "Proceedings of the National Academy of Sciences of the United States of America",
            ),
            (
                "MMWR Morb Mortal Wkly Rep",
                "Morbidity and Mortality Weekly Report",
            ),
            ("Can J Anaesth", "Canadian Journal of Anesthesia"),
            ("Z Gastroenterol", "Zeitschrift für Gastroenterologie"),
            // NLM abbreviations that leave words out, add one ("Lond") or
            // run two together.
            (
                "Proc Biol Sci",
                "Proceedings of the Royal Society B: Biological Sciences",
            ),
            (
                "Philos Trans R Soc Lond B Biol Sci",
                "Philosophical Transactions of the Royal Society B: Biological Sciences",
            ),
            (
                "Acta Crystallogr D Biol Crystallogr",
                "Acta Crystallographica Section D Biological Crystallography",
            ),
            (
                "Eur J Cardiothorac Surg",
                "European Journal of Cardio-Thoracic Surgery",
            ),
            // What an acronym stands for, a place, a bracketed qualifier.
            (
                "JAMA",
                "JAMA: The Journal of the American Medical Association",
            ),
            (
                "JAMA: The Journal of the American Medical Association",
                "JAMA",
            ),
            ("Lancet Lond Engl", "The Lancet"),
            ("Science", "Science (New York, N.Y.)"),
            ("Lancet Infect Dis", "The Lancet Infectious Diseases"),
            ("", "The Lancet"),
            // Renamed around its acronym (wild-3 #137).
            (
                "OTJR: Occupation, Participation and Health",
                "The Occupational Therapy Journal of Research",
            ),
            // A society's acronym left out (holdout-2 #673).
            (
                "J Wireless Com Network",
                "EURASIP Journal on Wireless Communications and Networking",
            ),
            (
                "Trans Inf Theory",
                "IEEE Transactions on Information Theory",
            ),
        ] {
            assert!(!other_journal(cited, actual), "{cited} ~ {actual}");
            assert!(!sister_journal(cited, actual), "{cited} ~ {actual}");
        }
    }

    #[test]
    fn a_journals_names_initials_and_sections() {
        // wild-4 #377: OpenAlex's name doubled over a slash.
        let prd = "Physical review. D/Physical review. D.";
        assert!(same_journal("PRD", prd));
        assert!(same_journal("Phys. Rev. D", prd));
        assert!(!other_journal("PRD", prd));
        assert!(journal_in(&["phys".into(), "rev".into(), "d".into()], prd));
        assert!(other_journal("Physical Review Letters", prd));
        // A slash of the name's own is no second name.
        assert_eq!(names("AIDS/HIV Research"), ["AIDS/HIV Research"]);
        // The initials of a run of its words, as one word read.
        let full = "Physical Review D: Particles, Fields, Gravitation and Cosmology";
        assert!(names_journal("PRD", full));
        assert!(!names_journal("PRL", full));
        // wild-4 #595: loose initials, a word's first letter or two.
        let tree = "Trends in Ecology & Evolution";
        assert!(same_journal("TREE", tree));
        assert!(!other_journal("TREE", tree));
        assert!(!same_journal("Neuron", "Neuro-Oncology"));
        assert!(!same_journal("TRE", tree));
        // As any word of a reference, only strictly.
        assert!(!journal_in(&["tree".into()], tree));
        // wild-4 #748: the American Economic Review's May issue.
        assert!(section_of(
            "American Economic Review: Papers & Proceedings",
            "American Economic Review"
        ));
    }
}
