//! The docs agree with the CLI: every `aspero …` command in README.md and
//! docs/*.md parses, and docs/llm.md's tables name exactly the MCP tools in
//! contracts/tools.json, the reason codes in contracts/stored-v1.jsonl and
//! the exit codes `--help` lists.
//! Offline: commands run with `ASPERO_PARSE_ONLY`, which stops after
//! parsing.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn docs() -> Vec<(String, String)> {
    let mut files = vec![root().join("README.md")];
    let mut more: Vec<PathBuf> = std::fs::read_dir(root().join("docs"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "md"))
        .collect();
    more.sort();
    files.extend(more);
    files
        .into_iter()
        .map(|p| {
            let name = p.strip_prefix(root()).unwrap_or(&p).display().to_string();
            (name, std::fs::read_to_string(&p).unwrap())
        })
        .collect()
}

/// Shell words, as `sh` splits them: quotes kept together, a `#` starting a
/// word ends the line.
fn words(line: &str) -> Vec<String> {
    let (mut out, mut word, mut quote, mut started) = (Vec::new(), String::new(), None, false);
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), c) => word.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                started = true;
            }
            (None, '\\') => {
                if let Some(n) = chars.next() {
                    word.push(n);
                }
                started = true;
            }
            (None, '#') if !started => break,
            (None, c) if c.is_whitespace() => {
                if started {
                    out.push(std::mem::take(&mut word));
                }
                started = false;
            }
            (None, c) => {
                word.push(c);
                started = true;
            }
        }
    }
    if started {
        out.push(word);
    }
    out
}

/// The `aspero …` commands in a Markdown file's shell blocks, with the line
/// each starts on: pipelines split, redirections dropped.
fn commands(text: &str) -> Vec<(usize, Vec<String>)> {
    let mut found = Vec::new();
    let (mut in_block, mut console, mut pending) = (false, false, None::<(usize, String)>);
    for (i, line) in text.lines().enumerate() {
        let fence = line.trim_start().strip_prefix("```");
        if let Some(lang) = fence {
            in_block = !in_block && matches!(lang.trim(), "sh" | "bash" | "console");
            console = lang.trim() == "console";
            continue;
        }
        if !in_block {
            continue;
        }
        let line = if console {
            match line.strip_prefix("$ ") {
                Some(rest) => rest,
                None if pending.is_some() => line,
                None => continue,
            }
        } else {
            line
        };
        let (start, mut joined) = pending.take().unwrap_or((i + 1, String::new()));
        if let Some(head) = line.trim_end().strip_suffix('\\') {
            joined.push_str(head);
            pending = Some((start, joined));
            continue;
        }
        joined.push_str(line);
        let ws = words(&joined);
        for segment in ws.split(|w| matches!(w.as_str(), "|" | "&&" | ";")) {
            if segment.first().map(String::as_str) != Some("aspero") {
                continue;
            }
            let mut args = Vec::new();
            let mut it = segment[1..].iter();
            while let Some(w) = it.next() {
                if matches!(w.as_str(), "<" | ">" | "2>") {
                    it.next();
                } else {
                    args.push(w.clone());
                }
            }
            found.push((start, args));
        }
    }
    found
}

#[test]
fn every_documented_command_parses() {
    let (mut checked, mut failures) = (0, Vec::new());
    for (file, text) in docs() {
        for (line, args) in commands(&text) {
            checked += 1;
            let out = Command::new(env!("CARGO_BIN_EXE_aspero"))
                .args(&args)
                .env("ASPERO_PARSE_ONLY", "1")
                .stdin(Stdio::null())
                .output()
                .expect("aspero runs");
            if !out.status.success() {
                let why = String::from_utf8_lossy(&out.stderr);
                let why = why.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
                failures.push(format!(
                    "{file}:{line}: aspero {}\n    {why}",
                    args.join(" ")
                ));
            }
        }
    }
    assert!(
        checked >= 40,
        "only {checked} commands found: is the extraction broken?"
    );
    assert!(
        failures.is_empty(),
        "documented commands the CLI refuses:\n{}",
        failures.join("\n")
    );
}

/// The first cell of each row of the first table under `heading` in `file`.
fn table_keys(file: &str, heading: &str) -> BTreeSet<String> {
    let text = std::fs::read_to_string(root().join(file)).unwrap();
    let section = text
        .split(&format!("\n{heading}\n"))
        .nth(1)
        .unwrap_or_else(|| panic!("{file} has no {heading:?}"));
    section
        .lines()
        .skip_while(|l| !l.starts_with('|'))
        .take_while(|l| l.starts_with('|'))
        .skip(2)
        .filter_map(|l| l.split('|').nth(1))
        .map(|cell| cell.trim().trim_matches('`').to_string())
        .collect()
}

#[test]
fn llm_doc_lists_the_mcp_tools() {
    let tools: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(root().join("contracts/tools.json")).unwrap(),
    )
    .unwrap();
    let names: BTreeSet<String> = tools["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(table_keys("docs/llm.md", "## MCP tools"), names);
}

#[test]
fn llm_doc_lists_the_reason_codes() {
    // contracts/stored-v1.jsonl holds one stored reason per code.
    let codes: BTreeSet<String> = std::fs::read_to_string(root().join("contracts/stored-v1.jsonl"))
        .unwrap()
        .lines()
        .filter_map(|l| {
            let v: serde_json::Value = serde_json::from_str(l).unwrap();
            v["reads"]["code"].as_str().map(str::to_string)
        })
        .collect();
    assert!(codes.len() >= 15, "{codes:?}");
    assert_eq!(table_keys("docs/llm.md", "## Reason codes"), codes);
}

#[test]
fn llm_doc_lists_the_exit_codes() {
    let out = Command::new(env!("CARGO_BIN_EXE_aspero"))
        .arg("--help")
        .output()
        .expect("aspero runs");
    let help = String::from_utf8(out.stdout).unwrap();
    let codes: BTreeSet<String> = help
        .split("Exit codes:")
        .nth(1)
        .expect("--help lists the exit codes")
        .lines()
        .skip(1)
        .take_while(|l| !l.trim().is_empty())
        .filter_map(|l| l.split_whitespace().next())
        .filter(|w| w.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string)
        .collect();
    assert!(codes.len() >= 9, "{codes:?}");
    assert_eq!(table_keys("docs/llm.md", "## Exit codes"), codes);
}

#[test]
fn shell_words_and_pipelines() {
    assert_eq!(
        words(r#"aspero verify "a b" 'c d' x\ y # note"#),
        ["aspero", "verify", "a b", "c d", "x y"]
    );
    let found = commands(
        "```sh\npdftotext a.pdf - | aspero identify --title \"T\"\naspero verify - < in.txt\naspero search \\\n  x\n```\n",
    );
    assert_eq!(
        found[0],
        (2, vec!["identify".into(), "--title".into(), "T".into()])
    );
    assert_eq!(found[1], (3, vec!["verify".into(), "-".into()]));
    assert_eq!(found[2], (4, vec!["search".into(), "x".into()]));
}
