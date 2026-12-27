//! Results as the CLI's terminal text, always in colour (ANSI, for
//! xterm.js): the same headings, words, marks and colours as `aspero`'s
//! text format (`crates/cli/src/{output,term}.rs`, `cmd/{verify,lookup,
//! search}.rs`), ported rather than shared. Not ported: wrapping to the
//! terminal's width (the page's terminal wraps), tables, abstracts and
//! `--report` links.

use aspero_core::{
    Agreement, Claim, FreeCopyKind, Hit, NoticeKind, ProviderId, SourceRecord, Usage,
};
use aspero_engine::{
    Candidate, Difference, Looked, Reason, SearchReport, Served, Verdict, Verification,
    describe_notice,
};
use serde_json::Value;

/// Authors shown before "et al.".
const AUTHORS: usize = 3;

/// How much attention something needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Good,
    Warning,
    Error,
}

/// What a piece of text means, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Paint {
    Good,
    Warning,
    Error,
    /// Secondary: costs, paging, provenance.
    Dim,
    /// A verdict or status heading a result: bold, in its colour.
    Strong(Level),
}

fn paint(text: &str, paint: Paint) -> String {
    let sgr = match paint {
        Paint::Good => "32",
        Paint::Warning => "33",
        Paint::Error => "31",
        Paint::Dim => "2",
        Paint::Strong(Level::Good) => "1;32",
        Paint::Strong(Level::Warning) => "1;33",
        Paint::Strong(Level::Error) => "1;31",
    };
    if text.is_empty() {
        String::new()
    } else {
        format!("\x1b[{sgr}m{text}\x1b[0m")
    }
}

/// `text` with the usage after it, dim, as the CLI says it on stderr:
/// "openalex: $0.0010 spent, $0.9960 left today".
pub fn with_usage(text: &str, usage: &[(ProviderId, Usage)]) -> String {
    let lines: Vec<String> = usage
        .iter()
        .filter_map(|(p, u)| {
            let parts: Vec<String> = [
                u.cost.map(|c| format!("${c:.4} spent")),
                u.remaining.map(|r| format!("${r:.4} left today")),
            ]
            .into_iter()
            .flatten()
            .collect();
            (!parts.is_empty()).then(|| paint(&format!("{p}: {}", parts.join(", ")), Paint::Dim))
        })
        .collect();
    if lines.is_empty() {
        text.to_owned()
    } else {
        format!("{text}\n{}\n", lines.join("\n"))
    }
}

/// A claim that couldn't be read.
pub fn invalid(input: &str, error: &str) -> String {
    let invalid = paint("INVALID", Paint::Strong(Level::Error));
    format!("{invalid}  {input}\n  {error}\n")
}

fn level(verdict: Verdict) -> Level {
    match verdict {
        Verdict::Verified => Level::Good,
        Verdict::Plausible | Verdict::Unverifiable => Level::Warning,
        _ => Level::Error,
    }
}

/// The verdict and the citation; why, unless it simply matches; then the
/// work matched: checks, details, and how it was found.
pub fn verdict(input: &str, v: &Verification) -> String {
    let word = v.verdict.as_str().replace('_', " ").to_uppercase();
    let verdict = paint(&word, Paint::Strong(level(v.verdict)));
    let mut lines = vec![format!("{verdict}  {input}")];
    if let Some(why) = why(v) {
        lines.push(format!("  {why}"));
    }
    if let Some(best) = v.best_match {
        lines.push(candidate(&v.report.candidates[best], &v.read, "  "));
    }
    if v.chosen_by_site {
        let site = v.read.site.as_deref().unwrap_or("the site");
        let note = format!("chosen as {site}'s publisher's, of works matching about as well");
        lines.push(format!("  {}", paint(&note, Paint::Dim)));
    }
    for e in &v.report.errors {
        lines.push(format!("  {} {e}", paint("warning:", Paint::Warning)));
    }
    lines.join("\n") + "\n"
}

/// `"Deep learning" (2015)`.
fn described(c: &Candidate) -> String {
    let w = &c.record.work;
    let title = w.title.as_deref().unwrap_or("(untitled)");
    match w.issued {
        Some(d) => format!("\"{title}\" ({})", d.year()),
        None => format!("\"{title}\""),
    }
}

/// "its year (2017) differs", "its authors and year (2017) differ".
fn clause(differs: &[Difference]) -> Option<String> {
    let fields: Vec<String> = differs.iter().map(ToString::to_string).collect();
    match fields.len() {
        0 => None,
        1 => Some(format!("its {} differs", fields[0])),
        _ => Some(format!("its {} differ", fields.join(" and "))),
    }
}

/// Why the verdict, worded not to repeat the work shown with it.
fn why(v: &Verification) -> Option<String> {
    let claimed = v
        .read
        .ids
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let differs = || clause(v.reason.differs());
    Some(match &v.reason {
        Reason::Matches | Reason::IdExists | Reason::IdAgrees => return None,
        Reason::PartlyMatches { .. } => differs().unwrap_or_else(|| "check the details".into()),
        Reason::Unconfirmed => {
            "agrees as far as it goes, but gives too little to confirm it".into()
        }
        Reason::Closest { .. } => format!(
            "the closest work, but {}",
            differs().unwrap_or_else(|| "its details differ".into())
        ),
        Reason::NoMatch => "no matching work found".into(),
        Reason::IdPartlyMatches { .. } => match differs() {
            Some(d) => format!("{claimed} exists, but {d}"),
            None => format!("{claimed} exists and partly matches"),
        },
        Reason::IdElsewhere { cited } => format!(
            "{claimed} is another work, {}; the citation matches this one",
            described(&v.report.candidates[*cited])
        ),
        Reason::IdDisagrees => format!("{claimed} is this work, which doesn't match the citation"),
        Reason::IdMissingElsewhere => {
            format!("{claimed} doesn't exist; the citation matches this work")
        }
        Reason::IdMissing => format!("{claimed} doesn't exist, and no matching work was found"),
        _ => v.reason_text.clone(),
    })
}

/// A candidate: confidence and checks (against `claim`), the work, and how
/// it was found.
fn candidate(c: &Candidate, claim: &Claim, indent: &str) -> String {
    let via: Vec<String> = c
        .sightings
        .iter()
        .map(|s| format!("{} {}", s.provider, s.via.as_str().replace('_', " ")))
        .collect();
    format!(
        "{indent}{}\n{}\n{indent}{}",
        checks(c, claim),
        work(&c.merged_record(), indent),
        paint(&format!("via {}", via.join(", ")), Paint::Dim)
    )
}

/// "confidence 0.97  title ✓  authors ✓  year ✓  id ✓", marks coloured;
/// fields that couldn't be compared left out; a last page that differs
/// from the one `claim` cites named: "page ~ (it ends 444, not 450)".
fn checks(c: &Candidate, claim: &Claim) -> String {
    let a = &c.assessment;
    let checks: Vec<String> = [
        ("title", a.title.agreement),
        ("authors", a.authors.agreement),
        ("year", a.year.agreement),
        ("journal", a.container.agreement),
        ("volume", a.volume.agreement),
        ("page", a.page.agreement),
        ("id", a.ids),
    ]
    .into_iter()
    .filter(|(_, g)| *g != Agreement::Unknown)
    .map(|(name, g)| {
        let (mark, colour) = match g {
            Agreement::Match => ("✓", Paint::Good),
            Agreement::Partial => ("~", Paint::Warning),
            Agreement::Mismatch => ("✗", Paint::Error),
            Agreement::Unknown => ("?", Paint::Error),
        };
        let check = format!("{name} {}", paint(mark, colour));
        let record = c.record.work.page.as_deref();
        let ends = (name == "page" && g == Agreement::Partial)
            .then(|| claim.other_end(record?))
            .flatten();
        match ends {
            Some(ends) => format!("{check} ({ends})"),
            None => check,
        }
    })
    .collect();
    format!("confidence {:.2}  {}", a.confidence, checks.join("  "))
}

/// A work as a few lines, indented by `indent`: title; authors, year,
/// container and type; identifiers; notices; a free copy.
fn work(record: &SourceRecord, indent: &str) -> String {
    let w = &record.work;
    let mut lines = vec![format!(
        "{indent}{}",
        w.title.as_deref().unwrap_or("(untitled)")
    )];
    let mut names: Vec<String> = w
        .authors
        .iter()
        .take(AUTHORS)
        .filter_map(aspero_core::Person::display_name)
        .collect();
    if w.authors.len() > AUTHORS {
        names.push("et al.".into());
    }
    let kinds = aspero_core::StudyKind::most_particular(&w.study_kinds);
    let details: Vec<String> = [
        (!names.is_empty()).then(|| names.join(", ")),
        w.issued.map(|d| d.year().to_string()),
        w.container_title.clone(),
        w.work_type.as_ref().map(aspero_core::WorkType::label),
    ]
    .into_iter()
    .flatten()
    .chain(kinds.iter().map(|k| k.label().to_owned()))
    .collect();
    if !details.is_empty() {
        lines.push(format!("{indent}{}", details.join(" · ")));
    }
    let ids: Vec<String> = record.ids.iter().map(ToString::to_string).collect();
    lines.push(format!("{indent}{}", ids.join("  ")));
    for update in &w.notices {
        let colour = match update.kind {
            NoticeKind::Correction => continue,
            NoticeKind::Retraction | NoticeKind::Withdrawal => Paint::Error,
            _ => Paint::Warning,
        };
        let note = format!("⚠ {}", describe_notice(update));
        lines.push(format!("{indent}{}", paint(&note, colour)));
    }
    if let Some(oa) = w.open_access.as_ref().filter(|oa| oa.is_oa) {
        let terms: Vec<&str> = [oa.status.as_deref(), oa.license.as_deref()]
            .into_iter()
            .flatten()
            .collect();
        let fetchable = oa.free_copy() == FreeCopyKind::Pdf;
        let link = if fetchable {
            oa.pdf_url.as_deref()
        } else {
            oa.url.as_deref().or(oa.pdf_url.as_deref())
        }
        .unwrap_or("");
        let terms = if terms.is_empty() {
            String::new()
        } else {
            format!(" ({})", terms.join(", "))
        };
        let page_only = if fetchable || link.is_empty() {
            ""
        } else if oa.pdf_url.is_none() {
            " (a page; no file link known)"
        } else {
            " (in a browser only)"
        };
        lines.push(format!("{indent}Free copy{terms}: {link}{page_only}"));
    }
    lines.join("\n")
}

/// One lookup result: the identifier, its status and source, and the work
/// found; or why it wasn't.
pub fn lookup(item: &Value, looked: Option<&Looked>) -> String {
    let label = item["id"]
        .as_str()
        .or(item["input"].as_str())
        .unwrap_or("?");
    let level = match item["status"].as_str() {
        Some("found") => Level::Good,
        Some("not_found" | "invalid") => Level::Error,
        _ => Level::Warning,
    };
    let status = item["status"].as_str().unwrap_or("?").replace('_', " ");
    let status = paint(&status, Paint::Strong(level));
    if let Some(record) = looked.and_then(|l| l.result.record.as_ref()) {
        let served = item["served"]
            .as_str()
            .map(|s| format!(" ({s})"))
            .unwrap_or_default();
        let latest = match &item["latest"] {
            Value::Null => String::new(),
            l => format!(
                "\n  latest version: {} \"{}\" ({})",
                l["ids"][0].as_str().unwrap_or("?"),
                l["title"].as_str().unwrap_or("(untitled)"),
                l["issued"].as_str().unwrap_or("?"),
            ),
        };
        let conflicts: Vec<String> = looked
            .map(|l| &l.disagreements[..])
            .unwrap_or_default()
            .iter()
            .map(|d| format!("{} {} (vs {})", d.field, d.value, d.registry_value))
            .collect();
        let conflicts = if conflicts.is_empty() {
            String::new()
        } else {
            format!(
                "\n  ⚠ the DOI's registry disagrees: {}",
                conflicts.join("; ")
            )
        };
        return format!(
            "{label}  {status} via {}{served}\n{}{latest}{conflicts}\n",
            record.source,
            work(record, "  ")
        );
    }
    format!("{label}  {status} ({})\n", lookup_why(item))
}

/// What each provider said, or the input's error.
fn lookup_why(item: &Value) -> String {
    if let Some(error) = item["error"].as_str() {
        return error.to_owned();
    }
    item["attempts"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|a| {
            let detail = a["error"]
                .as_str()
                .or(a["outcome"].as_str())
                .unwrap_or("?")
                .replace('_', " ");
            format!("{}: {detail}", a["provider"].as_str().unwrap_or("?"))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// A ranked hit: `" 1. Title"`, then the rest of the work under it.
fn hit(rank: usize, hit: &Hit) -> String {
    let work = work(&hit.record, "    ");
    format!("{rank:>2}. {}\n", work.trim_start_matches(' '))
}

/// A search page's hits, then its totals, ignored filters, paging and
/// spend, dim, as the CLI says them on stderr.
pub fn search(report: &SearchReport, next: Option<&str>) -> String {
    let page = &report.page;
    let mut out: Vec<String> = page
        .hits
        .iter()
        .enumerate()
        .map(|(i, h)| hit(i + 1, h))
        .collect();
    let total = page
        .total
        .map(|t| format!(" of {}", thousands(t)))
        .unwrap_or_default();
    let served = match report.served {
        Served::Live => String::new(),
        s => format!(" ({})", s.as_str()),
    };
    let results = match page.hits.len() {
        1 => "1 result".to_owned(),
        n => format!("{n} results"),
    };
    let mut footer = vec![paint(
        &format!("{results}{total} via {}{served}", report.provider),
        Paint::Dim,
    )];
    if !report.ignored_filters.is_empty() {
        let ignored: Vec<String> = report
            .ignored_filters
            .iter()
            .map(|f| f.as_str().replace('_', " "))
            .collect();
        footer.push(paint(
            &format!(
                "{} can't filter by {}, so ignored it",
                report.provider,
                ignored.join(", ")
            ),
            Paint::Warning,
        ));
    }
    if let Some(next) = next {
        footer.push(paint(&format!("Next page: {next}"), Paint::Dim));
    }
    out.push(footer.join("\n") + "\n");
    let usage: Vec<(ProviderId, Usage)> = report
        .usage
        .iter()
        .map(|u| (report.provider.clone(), *u))
        .collect();
    with_usage(&out.join("\n"), &usage)
}

/// 1234567 as "1,234,567".
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `s` as one shell word: as it is when plain, else single-quoted.
pub fn shell_quote(s: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_./:=+,@%".contains(c);
    if !s.is_empty() && s.chars().all(plain) {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_the_clis() {
        assert_eq!(
            paint("VERIFIED", Paint::Strong(Level::Good)),
            "\x1b[1;32mVERIFIED\x1b[0m"
        );
        assert_eq!(paint("", Paint::Dim), "");
        assert_eq!(
            invalid("x", "nothing to verify"),
            "\x1b[1;31mINVALID\x1b[0m  x\n  nothing to verify\n"
        );
    }

    #[test]
    fn numbers_and_words() {
        assert_eq!(thousands(1_234_567), "1,234,567");
        assert_eq!(thousands(999), "999");
        assert_eq!(shell_quote("deep learning"), "'deep learning'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote("W123"), "W123");
    }

    #[test]
    fn a_lookup_not_found_says_what_each_provider_said() {
        let item = serde_json::json!({
            "input": "doi:10.1/x", "id": "doi:10.1/x", "status": "not_found",
            "attempts": [{"provider": "crossref", "outcome": "not_found"}],
        });
        assert_eq!(
            lookup(&item, None),
            "doi:10.1/x  \x1b[1;31mnot found\x1b[0m (crossref: not found)\n"
        );
    }
}
