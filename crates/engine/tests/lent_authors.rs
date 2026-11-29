//! A full lookup's record that names no authors takes those another
//! provider's record of the work names, from the records asked for while
//! filling it in (`add_notices`): a group author only Europe PMC lists.

mod common;

use std::sync::Arc;

use aspero_core::{FieldSet, IdKind, Person, ProviderId, SourceRecord, WorkId};
use common::*;

fn id(s: &str) -> WorkId {
    s.parse().unwrap()
}

const TITLE: &str = "Rapid tranquillisation for agitated patients in emergency psychiatric \
                     rooms: a randomised trial of midazolam versus haloperidol plus promethazine";
const IDS: [&str; 2] = ["10.1136/bmj.327.7417.708", "pmid:14512476"];

/// OpenAlex's and Crossref's records of the TREC Collaborative Group's
/// trial (BMJ 2003), minimised: no authors. Europe PMC's, asked by PMID
/// for PubMed's notices, as given.
fn engine_with(indexed: SourceRecord) -> aspero_engine::Engine {
    let trial = work("openalex", &IDS, TITLE, &[], 2003);
    let openalex = Arc::new(Scripted::new("openalex").with(vec![trial.clone()]));
    let mut registered = trial;
    registered.source = ProviderId::from_static("crossref");
    let mut crossref = Scripted::new("crossref").with(vec![registered]);
    crossref.caps.notices = true;
    let mut europepmc = Scripted::new("europepmc").with(vec![indexed]);
    europepmc.caps.lookup_kinds = vec![IdKind::Pmid, IdKind::Doi];
    europepmc.caps.corrections = true;
    engine(vec![openalex, Arc::new(crossref), Arc::new(europepmc)])
}

fn group(title: &str) -> SourceRecord {
    let mut indexed = work("europepmc", &IDS, title, &[], 2003);
    indexed.work.authors = vec![Person::literal("TREC Collaborative Group")];
    indexed
}

async fn authors(engine: &aspero_engine::Engine) -> Vec<Person> {
    let mut report = engine.lookup(&[id(IDS[0])], FieldSet::DEFAULT).await;
    let record = report.results[0].record.as_ref().unwrap();
    assert_eq!(record.source.as_str(), "openalex");
    assert!(record.work.authors.is_empty());
    engine.add_notices(&mut report).await;
    report.results[0].record.take().unwrap().work.authors
}

#[tokio::test]
async fn a_record_without_authors_takes_another_sources() {
    let engine = engine_with(group(TITLE));
    assert_eq!(
        authors(&engine).await,
        [Person::literal("TREC Collaborative Group")]
    );
}

#[tokio::test]
async fn another_works_record_lends_none() {
    // The PMID another work's: its record is titled otherwise.
    let engine = engine_with(group("Haloperidol pharmacokinetics in healthy volunteers"));
    assert!(authors(&engine).await.is_empty());
}
