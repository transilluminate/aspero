//! Identifier mentions found in text.

use aspero_core::id::Mention;
use serde_json::{Value, json};

/// Characters of context shown either side of a mention in a long line.
const CONTEXT: usize = 60;

/// One mention: where it is, the identifier, and how it was written.
pub fn mention(file: &str, text: &str, m: &Mention) -> Value {
    let mut out = json!({
        "file": file,
        "line": m.line,
        "column": m.column,
        "id": m.id,
        "kind": m.id.kind().prefix(),
        "text": &text[m.span.clone()],
        "context": context(text, m),
    });
    // A DOI broken at a hyphen, read without it: to try if it isn't found.
    if let Some(alternative) = m.alternative(text) {
        out["alternative"] = json!(alternative);
    }
    // Read from a web address (a publisher's page, a doi.org link), so a
    // front end can say it was found from the address.
    if m.from_url {
        out["from_url"] = json!(true);
    }
    out
}

/// The mention's line, trimmed, cut to a window around it when long.
fn context(text: &str, m: &Mention) -> String {
    // Read no further than shown: a line may be a whole file, with
    // thousands of mentions.
    let on_line = |c: &char| *c != '\n';
    let before = text[..m.span.start].chars().rev().take_while(on_line);
    let mut before: Vec<char> = before.take(CONTEXT + 1).collect();
    let after = text[m.span.end..].chars().take_while(on_line);
    let mut after: Vec<char> = after.take(CONTEXT + 1).collect();
    let (cut_before, cut_after) = (before.len() > CONTEXT, after.len() > CONTEXT);
    before.truncate(CONTEXT);
    after.truncate(CONTEXT);
    let before: String = before.iter().rev().collect();
    let after: String = after.iter().collect();
    format!(
        "{}{}{}{}{}",
        if cut_before { "…" } else { "" },
        before.trim_start(),
        &text[m.span.clone()],
        after.trim_end(),
        if cut_after { "…" } else { "" },
    )
}

#[cfg(test)]
mod tests {
    use aspero_core::id::scan;

    use super::*;

    #[test]
    fn mentions_carry_where_and_how_they_were_written() {
        let text = "# Notes\n  PE trials: PEITHO (doi:10.1056/NEJMoa1302097).\r\n";
        let m = &scan(text)[0];
        assert_eq!(
            mention("vault/pe.md", text, m),
            json!({
                "file": "vault/pe.md",
                "line": 2,
                "column": 22,
                "id": "doi:10.1056/nejmoa1302097",
                "kind": "doi",
                "text": "doi:10.1056/NEJMoa1302097",
                "context": "PE trials: PEITHO (doi:10.1056/NEJMoa1302097).",
            })
        );
    }

    #[test]
    fn mentions_read_from_addresses_say_so() {
        let text = "See https://www.sciencedirect.com/science/article/pii/S2772940026000032";
        let m = mention("-", text, &scan(text)[0]);
        assert_eq!(m["id"], "pii:S2772940026000032");
        assert_eq!(m["kind"], "pii");
        assert_eq!(m["from_url"], true);
        let text = "doi:10.1038/nature14539";
        let m = mention("-", text, &scan(text)[0]);
        assert!(m.get("from_url").is_none(), "{m}");
    }

    #[test]
    fn long_lines_are_cut_around_the_mention() {
        let text = format!("{} PMC6716493 {}", "a".repeat(100), "b".repeat(100));
        let m = &scan(&text)[0];
        let c = context(&text, m);
        assert!(c.starts_with('…') && c.ends_with('…'), "{c}");
        assert!(c.contains(" PMC6716493 "));
        assert_eq!(c.chars().count(), 2 * CONTEXT + "PMC6716493".len() + 2);
    }
}
