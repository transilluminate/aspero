//! `aspero resolve`: every candidate work for a citation, scored.

use aspero_core::SourceRecord;
use aspero_engine::{Candidate, Engine, add_usage};
use serde_json::{Value, json};

use super::claim::claims;
use super::verify::split;
use super::{Failure, Out, merged, print, print_line};
use crate::args::{ClaimArgs, Format};
use crate::exit::Exit;
use crate::grid::Grid;
use crate::output;
use crate::term;

pub async fn run(engine: &Engine, args: ClaimArgs, out: Out) -> Result<Exit, Failure> {
    let limit = args.limit;
    let split_list = args.split;
    let (text, fields) = split(args);
    let mut exit = Exit::Ok;
    let mut docs = Vec::new();

    for item in claims(text, fields, split_list)? {
        let echo = item.echo();
        let input = item.input;
        let claim = match item.claim {
            Ok(c) => c,
            Err(e) => {
                exit = exit.worst(Exit::Usage);
                match out.format {
                    Format::Json | Format::Auto => {}
                    Format::Jsonl => print_line(&merged(echo.clone(), json!({"error": e}))),
                    _ => output::eprint_warning(&format!("{input}: {e}")),
                }
                docs.push(merged(echo, json!({"error": e})));
                continue;
            }
        };
        let mut report = engine.resolve(&claim, limit).await;
        if report.candidates.is_empty() {
            exit = exit.worst(Exit::NotFound);
        }
        let abstracts = if out.abstracts {
            // Search under every identifier merged into each candidate.
            let records: Vec<SourceRecord> = report
                .candidates
                .iter()
                .map(Candidate::merged_record)
                .collect();
            let fetched = engine.abstracts(&records.iter().collect::<Vec<_>>()).await;
            for (p, u) in &fetched.usage {
                add_usage(&mut report.usage, p, *u);
            }
            Some(fetched.found)
        } else {
            None
        };
        let found = |i: usize| abstracts.as_ref().map(|a| a[i].as_ref());
        let candidates: Vec<Value> = report
            .candidates
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut json = output::candidate(c, out.full);
                if let Some(a) = found(i) {
                    output::set_abstract(&mut json["work"], a);
                }
                json
            })
            .collect();
        let errors: Vec<String> = report.errors.iter().map(ToString::to_string).collect();

        match out.format {
            Format::Table => {
                println!("{input}");
                if report.candidates.is_empty() {
                    println!("  no candidates");
                } else {
                    let mut grid = Grid::new(output::candidate_cols());
                    for (i, c) in report.candidates.iter().enumerate() {
                        grid.row(output::candidate_row(i + 1, c));
                    }
                    println!("{grid}");
                }
                for (i, c) in report.candidates.iter().enumerate() {
                    if let Some(a) = found(i) {
                        let id = output::main_id(&c.ids);
                        let text = output::abstract_text(a, "  ");
                        println!("\n{}. {id}\n{}", i + 1, term::fill(&text));
                    }
                }
                for e in &errors {
                    output::eprint_warning(e);
                }
                output::eprint_usage(&report.usage);
            }
            Format::Text => {
                println!("{}\n", term::fill(&input));
                let read = claim.as_read();
                for (i, c) in report.candidates.iter().enumerate() {
                    // Numbered as in the table.
                    let text = output::candidate_text(c, &read, "    ");
                    let text = format!("{:>2}. {}", i + 1, text.trim_start_matches(' '));
                    println!("{}", term::fill(&text));
                    if let Some(a) = found(i) {
                        println!("{}", term::fill(&output::abstract_text(a, "    ")));
                    }
                    println!();
                }
                if report.candidates.is_empty() {
                    println!("  no candidates\n");
                }
                for e in &errors {
                    output::eprint_warning(e);
                }
                output::eprint_usage(&report.usage);
            }
            Format::Jsonl => {
                for candidate in candidates {
                    print_line(&merged(echo.clone(), candidate));
                }
                for e in &errors {
                    output::eprint_warning(e);
                }
            }
            Format::Bibtex | Format::Ris | Format::CslJson | Format::Cite => {
                unreachable!("rejected in main")
            }
            Format::Json | Format::Auto => docs.push(merged(
                echo,
                json!({
                    "candidates": candidates,
                    "errors": errors,
                    "usage": output::usage(&report.usage),
                }),
            )),
        }
    }

    if matches!(out.format, Format::Json | Format::Auto) {
        match docs.as_slice() {
            [single] => print(single),
            _ => print(&json!({"results": docs})),
        }
    }
    Ok(exit)
}
