//! A work's print date beside its earliest: the registry's (Crossref's
//! `published-print`), else Europe PMC's issue date, whichever source's
//! record the work is shown from. A full lookup asks both already (for
//! notices), so the date costs no request of its own.

mod common;

use std::sync::Arc;

use aspero_core::{Claim, PartialDate, SourceRecord};
use aspero_engine::{Extras, InputLookup};
use common::*;

const DOI: &str = "10.1016/j.cell.2016.12.001";
const TITLE: &str = "Tumour cells in the bloodstream";
const AUTHORS: [&str; 2] = ["Ada Lovell", "Ben Ortiz"];

/// The article as `source` has it: online first on 30 December 2016, in
/// the February 2017 issue (`print`).
fn article(source: &'static str, print: Option<&str>) -> SourceRecord {
    let mut r = work(source, &[DOI], TITLE, &AUTHORS, 2016);
    r.work.issued = PartialDate::new(2016, Some(12), Some(30));
    r.work.issued_print = print.map(|p| p.parse().unwrap());
    r.work.container_title = Some("Cell".into());
    r
}

fn engine_of(crossref: Option<&str>, europepmc: Option<&str>) -> aspero_engine::Engine {
    let openalex = Scripted::new("openalex").with(vec![article("openalex", None)]);
    let mut registry = Scripted::new("crossref")
        .matcher(vec![article("crossref", crossref)])
        .with(vec![article("crossref", crossref)]);
    registry.caps.notices = true;
    let mut index = Scripted::new("europepmc").with(vec![article("europepmc", europepmc)]);
    index.caps.corrections = true;
    engine(vec![
        Arc::new(openalex),
        Arc::new(registry),
        Arc::new(index),
    ])
}

async fn looked_up(engine: &aspero_engine::Engine, extras: Extras) -> SourceRecord {
    let report = engine.lookup_inputs(&[DOI.to_owned()], extras).await;
    match &report.items[0] {
        InputLookup::Looked(l) => l.result.record.clone().unwrap(),
        InputLookup::Invalid(e) => panic!("{e}"),
    }
}

fn print(record: &SourceRecord) -> Option<String> {
    record.work.issued_print.map(|d| d.to_string())
}

#[tokio::test]
async fn a_full_lookup_shows_the_registrys_print_date() {
    let engine = engine_of(Some("2017-02"), Some("2017"));
    let record = looked_up(&engine, Extras::full()).await;
    assert_eq!(record.source.as_str(), "openalex");
    assert_eq!(record.work.issued.unwrap().to_string(), "2016-12-30");
    assert_eq!(print(&record).as_deref(), Some("2017-02"));
    // Without `full`, only what the record's own source says: OpenAlex
    // gives no print date.
    let record = looked_up(&engine, Extras::default()).await;
    assert_eq!(print(&record), None);
}

#[tokio::test]
async fn without_the_registrys_the_print_date_is_europe_pmcs() {
    let engine = engine_of(None, Some("2017-02"));
    let record = looked_up(&engine, Extras::full()).await;
    assert_eq!(print(&record).as_deref(), Some("2017-02"));
    // Neither knows it: none.
    let engine = engine_of(None, None);
    assert_eq!(print(&looked_up(&engine, Extras::full()).await), None);
}

#[tokio::test]
async fn a_verified_work_shows_the_print_date_of_its_records() {
    let engine = engine_of(Some("2017-02"), None);
    let claim = Claim::from_text(format!("Lovell A, Ortiz B. {TITLE}. Cell. 2017. doi:{DOI}"));
    let report = engine.resolve(&claim, 5).await;
    let best = &report.candidates[0];
    assert_eq!(print(&best.merged_record()).as_deref(), Some("2017-02"));
}
