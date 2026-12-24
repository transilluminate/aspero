//! BibTeX that refers to itself, made safe to expand.
//!
//! `biblatex` expands `@string` names and copies in what `crossref` and
//! `xdata` name by recursion, with no guard: a loop, or a long enough
//! chain, overflows the stack, which ends the process rather than
//! panicking, and a few lines that each double the last fill the memory.
//! So the file is walked here first, without recursion:
//!
//! - an entry's `crossref` or `xdata` that leads back to the entry is left
//!   out, as one naming no entry is, and the entry is read without it;
//! - a used `@string` that leads back to itself has no value: an error;
//! - so are chains, nesting and expansions past the limits below.

use std::collections::HashMap;

use biblatex::{Bibliography, Entry, ParseError, RawBibliography, RawChunk};

use crate::{Format, ReadError, line_at};

/// The most `@string`s, or entries, one may go through to its end: real
/// files use two or three.
const MAX_CHAIN: usize = 32;

/// The most braces one inside another in a value. A command in a command's
/// argument is a level of recursion.
const MAX_BRACES: usize = 64;

/// The most a file's `@string`s, or its entries' links, may add to it, in
/// bytes: tens of thousands of papers sharing their proceedings fit.
const MAX_ADDED: usize = 128 * 1024 * 1024;

/// What a piece of a value takes besides its text, about: empty ones add
/// up too.
const PIECE: usize = 64;

/// Parses `src` and resolves its links.
pub(crate) fn bibliography(src: &str) -> Result<Bibliography, ReadError> {
    let failed = |e: ParseError| invalid(src, e.span.start, e.kind.to_string());
    let mut raw = RawBibliography::parse(src).map_err(failed)?;
    check_braces(src, &raw)?;
    check_strings(src, &raw)?;
    if raw
        .entries
        .iter()
        .any(|e| e.v.fields.iter().any(|f| Link::of(f.key.v).is_some()))
    {
        // Read with the links under names no file can use, so nothing
        // follows them yet: which entry each names is then biblatex's own
        // answer, aliases and `@string`s included.
        let mut unlinked = raw.clone();
        for field in unlinked.entries.iter_mut().flat_map(|e| &mut e.v.fields) {
            if let Some(link) = Link::of(field.key.v) {
                field.key.v = link.hidden();
            }
        }
        let unlinked = Bibliography::from_raw(unlinked).map_err(failed)?;
        cut_loops(src, &mut raw, &unlinked)?;
    }
    Bibliography::from_raw(raw).map_err(failed)
}

fn invalid(src: &str, at: usize, message: String) -> ReadError {
    ReadError::Invalid {
        format: Format::Bibtex,
        line: line_at(src, at),
        message,
    }
}

/// A field that copies in other entries' fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    Crossref,
    Xdata,
}

impl Link {
    fn of(field: &str) -> Option<Link> {
        if field.eq_ignore_ascii_case("crossref") {
            Some(Link::Crossref)
        } else if field.eq_ignore_ascii_case("xdata") {
            Some(Link::Xdata)
        } else {
            None
        }
    }

    /// A name for the field that no file's can be: they hold no spaces.
    fn hidden(self) -> &'static str {
        match self {
            Link::Crossref => " crossref",
            Link::Xdata => " xdata",
        }
    }
}

fn check_braces(src: &str, raw: &RawBibliography<'_>) -> Result<(), ReadError> {
    let values = raw
        .abbreviations
        .iter()
        .chain(raw.entries.iter().flat_map(|e| &e.v.fields))
        .flat_map(|pair| &pair.value.v);
    for piece in values {
        let RawChunk::Normal(text) = piece.v else {
            continue;
        };
        // Escaped braces count, as they do for the end of a command's
        // argument; one closed too often doesn't hide those after it.
        let mut depth = 0usize;
        for (at, b) in text.bytes().enumerate() {
            match b {
                b'{' => depth += 1,
                b'}' => depth = depth.saturating_sub(1),
                _ => {}
            }
            if depth > MAX_BRACES {
                return Err(invalid(
                    src,
                    piece.span.start + at,
                    format!("braces more than {MAX_BRACES} deep"),
                ));
            }
        }
    }
    Ok(())
}

/// Every `@string` an entry uses comes to an end, soon enough.
fn check_strings(src: &str, raw: &RawBibliography<'_>) -> Result<(), ReadError> {
    let strings = &raw.abbreviations;
    // Defined twice, the last one holds, for biblatex.
    let named: HashMap<&str, usize> = strings
        .iter()
        .enumerate()
        .map(|(i, s)| (s.key.v, i))
        .collect();
    let mut own = Vec::with_capacity(strings.len());
    let mut links = Vec::with_capacity(strings.len());
    for string in strings {
        let mut size = 0usize;
        let mut uses = Vec::new();
        for piece in &string.value.v {
            size += PIECE;
            match piece.v {
                RawChunk::Normal(text) => size += text.len(),
                // A name defined nowhere is a month's, or biblatex's error.
                RawChunk::Abbreviation(name) => uses.extend(named.get(name).copied()),
            }
        }
        own.push(size);
        links.push(uses);
    }
    let walked = walk(&links, &own);
    let mut added = 0usize;
    for piece in raw
        .entries
        .iter()
        .flat_map(|e| &e.v.fields)
        .flat_map(|f| &f.value.v)
    {
        let RawChunk::Abbreviation(name) = piece.v else {
            continue;
        };
        let Some(&i) = named.get(name) else {
            continue;
        };
        let at = |message| Err(invalid(src, piece.span.start, message));
        if walked.nodes[i].loops {
            return at(format!("the @string {name:?} is defined by itself"));
        }
        if walked.nodes[i].chain > MAX_CHAIN {
            return at(format!(
                "the @string {name:?} goes through more than {MAX_CHAIN} others"
            ));
        }
        added = added.saturating_add(walked.nodes[i].size);
        if added > MAX_ADDED {
            return at("its @strings expand to too much text".into());
        }
    }
    Ok(())
}

/// Takes out of `raw` the links that lead back to their own entry, as
/// `unlinked`, the same file with its links hidden, says.
fn cut_loops(
    src: &str,
    raw: &mut RawBibliography<'_>,
    unlinked: &Bibliography,
) -> Result<(), ReadError> {
    let index: HashMap<&str, usize> = unlinked.keys().enumerate().map(|(i, k)| (k, i)).collect();
    let named = |key: &str| {
        let entry = unlinked.get(key)?;
        index.get(entry.key.as_str()).copied()
    };
    let mut own = Vec::with_capacity(index.len());
    let mut links = Vec::with_capacity(index.len());
    let mut fields = Vec::with_capacity(index.len());
    for entry in unlinked.iter() {
        own.push(size(entry));
        let crossref = entry.get_as::<String>(Link::Crossref.hidden()).ok();
        let xdata = entry.get_as::<Vec<String>>(Link::Xdata.hidden());
        let (to, by): (Vec<usize>, Vec<Link>) = crossref
            .iter()
            .map(|key| (key, Link::Crossref))
            .chain(xdata.iter().flatten().map(|key| (key, Link::Xdata)))
            .filter_map(|(key, link)| Some((named(key)?, link)))
            .unzip();
        links.push(to);
        fields.push(by);
    }
    let walked = walk(&links, &own);
    let mut added = 0usize;
    for (entry, node) in raw.entries.iter().zip(&walked.nodes) {
        let at = |message| Err(invalid(src, entry.span.start, message));
        if node.chain > MAX_CHAIN {
            return at(format!(
                "the entry {:?} takes fields through more than {MAX_CHAIN} others",
                entry.v.key.v
            ));
        }
        added = added.saturating_add(node.linked);
        if added > MAX_ADDED {
            return at("its entries' crossref and xdata copy in too much".into());
        }
    }
    for (entry, nth) in walked.back {
        // The field goes whole: an `xdata` in a loop is no use for the
        // others it lists.
        let link = fields[entry][nth];
        raw.entries[entry]
            .v
            .fields
            .retain(|f| Link::of(f.key.v) != Some(link));
    }
    Ok(())
}

/// About what copying `entry` takes.
fn size(entry: &Entry) -> usize {
    entry
        .fields
        .iter()
        .map(|(name, value)| {
            let text: usize = value.iter().map(|c| PIECE + c.v.get().len()).sum();
            PIECE + name.len() + text
        })
        .sum()
}

/// What following every link from a node comes to, those that close a loop
/// left out.
#[derive(Debug, Clone, Copy, Default)]
struct Node {
    /// Whether it leads into a loop.
    loops: bool,
    /// The nodes after it on its longest chain.
    chain: usize,
    /// What its links copy in, each time over.
    linked: usize,
    /// That and its own size.
    size: usize,
}

struct Walked {
    nodes: Vec<Node>,
    /// The links that close a loop: whose, and which of its links.
    back: Vec<(usize, usize)>,
}

/// Follows every link, depth first, with a stack of its own.
fn walk(links: &[Vec<usize>], own: &[usize]) -> Walked {
    #[derive(Clone, Copy, PartialEq)]
    enum State {
        New,
        Open,
        Done,
    }
    let mut nodes = vec![Node::default(); links.len()];
    let mut state = vec![State::New; links.len()];
    let mut back = Vec::new();
    for start in 0..links.len() {
        if state[start] != State::New {
            continue;
        }
        state[start] = State::Open;
        let mut path = vec![(start, 0)];
        while let Some((at, nth)) = path.last_mut() {
            let at = *at;
            let Some(&to) = links[at].get(*nth) else {
                nodes[at].size = nodes[at].linked.saturating_add(own[at]);
                state[at] = State::Done;
                path.pop();
                continue;
            };
            match state[to] {
                // Come back to once it's done.
                State::New => {
                    state[to] = State::Open;
                    path.push((to, 0));
                    continue;
                }
                State::Open => {
                    nodes[at].loops = true;
                    back.push((at, *nth));
                }
                State::Done => {
                    let next = nodes[to];
                    let node = &mut nodes[at];
                    node.loops |= next.loops;
                    node.chain = node.chain.max(next.chain + 1);
                    node.linked = node.linked.saturating_add(next.size);
                }
            }
            *nth += 1;
        }
    }
    Walked { nodes, back }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write as _;

    use crate::{BibEntry, ReadError, parse};

    /// Parses on a small stack, as an app's own threads have: 512 KiB.
    fn on_a_small_stack(src: String) -> Result<Vec<BibEntry>, ReadError> {
        std::thread::Builder::new()
            .stack_size(512 * 1024)
            .spawn(move || parse(&src))
            .unwrap()
            .join()
            .unwrap()
    }

    fn titles(entries: &[BibEntry]) -> Vec<&str> {
        entries
            .iter()
            .filter_map(|e| e.claim.title.as_deref())
            .collect()
    }

    fn refused(src: String) -> String {
        on_a_small_stack(src).unwrap_err().to_string()
    }

    /// `crossref` and `xdata` still copy fields in, by key, alias and
    /// `@string`, through one another.
    #[test]
    fn links_copy_fields_in() {
        let entries = on_a_small_stack(
            r#"
@string{proc = "nips"}
@inproceedings{paper, title={Attention}, crossref=proc}
@inproceedings{other, title={Another}, crossref={neurips}}
@proceedings{nips, title={Advances}, ids={neurips}, xdata={shared, missing}}
@xdata{shared, volume={30}}
@book{alone, title={Alone}, crossref={nowhere}}
"#
            .into(),
        )
        .unwrap();
        for entry in &entries[..2] {
            assert_eq!(entry.claim.container.as_deref(), Some("Advances"));
            assert_eq!(entry.claim.volume.as_deref(), Some("30"));
        }
        assert_eq!(entries[4].claim.title.as_deref(), Some("Alone"));
    }

    #[test]
    fn an_entry_that_refers_to_itself_is_read_without_the_link() {
        for src in [
            "@book{a, title={T}, crossref={a}}",
            "@book{a, title={T}, CrossRef={a}}",
            "@book{a, title={T}, xdata={a}}",
            "@book{a, title={T}, ids={b}, crossref={b}}",
            "@string{me = \"a\"} @book{a, title={T}, crossref=me}",
            "@book{a, title={T}, crossref={nowhere}, crossref={a}}",
            // No key, and a link to none.
            "@book{, title={T}, crossref={}}",
            "@book{, title={T}, xdata={}}",
        ] {
            let entries = on_a_small_stack(src.into()).unwrap();
            assert_eq!(titles(&entries), ["T"], "{src}");
        }
    }

    #[test]
    fn entries_that_refer_to_each_other_are_all_read() {
        let entries = on_a_small_stack(
            "@book{a, title={A}, crossref={b}}
             @book{b, title={B}, crossref={c}, volume={2}}
             @book{c, title={C}, xdata={a}}
             @inproceedings{into, title={D}, crossref={a}}"
                .into(),
        )
        .unwrap();
        assert_eq!(titles(&entries), ["A", "B", "C", "D"]);
        assert_eq!(entries[0].claim.volume.as_deref(), Some("2"), "from b");
        assert_eq!(entries[3].claim.container.as_deref(), Some("A"));
    }

    #[test]
    fn a_string_defined_by_itself_is_an_error_where_its_used() {
        for loops in ["@string{a = a}", "@string{a = b # b}\n@string{b = a}"] {
            let said = refused(format!("{loops}\n@book{{k,\n title=a}}"));
            let line = loops.lines().count() + 2;
            assert_eq!(
                said,
                format!("invalid BibTeX at line {line}: the @string \"a\" is defined by itself")
            );
            // Unused, it does no harm.
            let entries = on_a_small_stack(format!("{loops}\n@book{{k, title={{T}}}}")).unwrap();
            assert_eq!(titles(&entries), ["T"]);
        }
        // BibTeX would add to the first; biblatex has only the last.
        let added = "@string{acm = \"ACM\"} @string{acm = acm # \" Press\"}
            @book{k, title={T}, publisher=acm}";
        assert!(refused(added.into()).contains("line 2: the @string \"acm\" is defined by itself"));
    }

    #[test]
    fn long_chains_are_refused() {
        let entries = |n: usize| {
            (0..n).fold(String::new(), |mut s, i| {
                let _ = writeln!(s, "@book{{k{i}, title={{T}}, crossref={{k{}}}}}", i + 1);
                s
            })
        };
        assert_eq!(on_a_small_stack(entries(30)).unwrap().len(), 30);
        assert!(refused(entries(50_000)).contains("takes fields through more than 32 others"));

        let strings = |n: usize| {
            let mut s = String::from("@string{s0 = \"x\"}\n");
            for i in 1..=n {
                let _ = writeln!(s, "@string{{s{i} = s{}}}", i - 1);
            }
            let _ = writeln!(s, "@book{{k, title=s{n}}}");
            s
        };
        assert_eq!(titles(&on_a_small_stack(strings(30)).unwrap()), ["x"]);
        assert!(refused(strings(50_000)).contains("goes through more than 32 others"));
    }

    /// Each line twice the last: 2^30 pieces from a file of 31 lines, by
    /// strings (empty ones too) and by entries.
    #[test]
    fn doubling_is_refused() {
        for text in ["", "xxxxxxxx"] {
            let mut strings = format!("@string{{s0 = \"{text}\"}}\n");
            for i in 1..=30 {
                let _ = writeln!(strings, "@string{{s{i} = s{0} # s{0}}}", i - 1);
            }
            strings.push_str("@book{k, title=s30}");
            assert!(refused(strings).contains("expand to too much text"));
        }

        let mut entries = String::from("@xdata{k0, publisher={P}}\n");
        for i in 1..=30 {
            let _ = writeln!(entries, "@xdata{{k{i}, xdata={{k{0},k{0}}}}}", i - 1);
        }
        assert!(refused(entries).contains("copy in too much"));
    }

    #[test]
    fn deep_braces_are_refused() {
        let nested = |open: &str, n: usize| {
            format!("@book{{k, title={{{}x{}}}}}", open.repeat(n), "}".repeat(n))
        };
        for open in ["{", "\\a{"] {
            assert!(on_a_small_stack(nested(open, 64)).is_ok(), "{open}");
            assert!(refused(nested(open, 65)).contains("braces more than 64 deep"));
            assert!(refused(nested(open, 50_000)).contains("braces more than 64 deep"));
        }
    }
}
