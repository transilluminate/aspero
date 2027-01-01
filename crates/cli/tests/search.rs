//! Search restrictions must survive the choice of output format.

use std::process::Command;

use aspero_core::{FieldSet, Hit, Page, ProviderId, Raw, SearchQuery, SourceRecord, Work};
use aspero_engine::{Cache, SqliteCache};
use jiff::Timestamp;

#[test]
fn ignored_filters_are_visible_without_corrupting_exports() {
    let dir = tempfile::tempdir().unwrap();
    let cache = SqliteCache::open(&dir.path().join("cache.sqlite")).unwrap();
    let provider = ProviderId::from_static("europepmc");
    let mut query = SearchQuery::new("ventilation");
    query.page.limit = 10;
    let mut work = Work::default();
    work.title = Some("Ventilation study".into());
    let record = SourceRecord::new(
        provider.clone(),
        vec!["pmid:123".parse().unwrap()],
        work,
        FieldSet::ALL,
        Raw {
            media_type: "application/json".into(),
            body: "{}".into(),
        },
        Timestamp::now(),
    );
    let page = Page::new(vec![Hit::new(record, None)], Some(1), None);
    cache
        .put_search(&provider, &query, &page, Timestamp::now())
        .unwrap();

    for format in [
        "json", "jsonl", "table", "text", "ris", "bibtex", "csl-json", "cite",
    ] {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_aspero"));
        cmd.env("ASPERO_CACHE_DIR", dir.path())
            .env("ASPERO_HTTP_TAPE", dir.path().join("empty.sqlite"))
            .env("ASPERO_HTTP_TAPE_MODE", "replay-only")
            .args([
                "search",
                "ventilation",
                "--source",
                "europepmc",
                "--type",
                "book",
                "--format",
                format,
            ]);
        if format == "cite" {
            cmd.args(["--style", "vancouver"]);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{format}: {out:?}");
        let stdout = String::from_utf8(out.stdout).unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(!stdout.contains("warning:"), "{format}: {stdout}");
        if format == "json" {
            let doc: serde_json::Value = serde_json::from_str(&stdout).unwrap();
            assert_eq!(doc["ignored_filters"], serde_json::json!(["work_type"]));
            assert!(stderr.is_empty(), "{stderr}");
        } else {
            assert_eq!(
                stderr.matches("can't filter by work type").count(),
                1,
                "{format}: {stderr}"
            );
        }
    }
}
