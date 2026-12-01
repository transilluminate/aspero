//! `verify` of references that give no title, only authors, journal,
//! volume, page and year, as physics and GB/T 7714 (Chinese) styles do
//! (real-1 #556, #561, #667–#673, #940, #945): found by their place.
//! Invented citations and records of the same shapes.

mod common;

use std::sync::Arc;

use aspero_core::{Claim, SourceRecord};
use aspero_engine::{Verdict, Via};
use common::*;

/// A record at `journal` `volume`, first page `page`.
fn placed(
    doi: &str,
    authors: &[&str],
    year: i16,
    journal: &str,
    volume: &str,
    page: &str,
) -> SourceRecord {
    let mut r = work(
        "openalex",
        &[doi],
        "Measurement of reactor antineutrino oscillation at short baselines",
        authors,
        year,
    );
    r.work.container_title = Some(journal.into());
    r.work.volume = Some(volume.into());
    r.work.page = Some(page.into());
    r
}

async fn verdict(text: &str, record: SourceRecord) -> (Verdict, String, bool) {
    let openalex = Arc::new(Scripted::new("openalex").placer().with(vec![record]));
    let v = engine(vec![openalex])
        .verify(&Claim::from_text(text), 5)
        .await;
    let by_place = v.best_match.is_some_and(|i| {
        v.report.candidates[i]
            .sightings
            .iter()
            .any(|s| s.via == Via::PlaceSearch)
    });
    (v.verdict, v.reason_text, by_place)
}

#[tokio::test]
async fn untitled_references_are_found_by_their_place() {
    for (text, record) in [
        (
            "[12] G. Mendel et al., Phys. Rev. D84, 072006 (2012).",
            placed(
                "10.1103/physrevd.84.072006",
                &["Gregor Mendel", "Ann Other"],
                2012,
                "Physical Review D",
                "84",
                "072006",
            ),
        ),
        (
            "[35] Orsini et.al., J. Phys. Chem. B., 113, 803 (2009)",
            placed(
                "10.1021/jp000001x",
                &["Mario Orsini", "Ann Other"],
                2009,
                "The Journal of Physical Chemistry B",
                "113",
                "803-810",
            ),
        ),
        (
            "［9］ Jiang Q， Tang D， Xu Y， et al. J Hazard Mater， 2021， 424： 127147",
            placed(
                "10.1016/j.jhazmat.2021.127147",
                &["Qiang Jiang", "Dong Tang", "Yan Xu"],
                2021,
                "Journal of Hazardous Materials",
                "424",
                "127147",
            ),
        ),
    ] {
        let (verdict, reason, by_place) = verdict(text, record).await;
        assert_eq!(verdict, Verdict::Verified, "{text}: {reason}");
        assert!(by_place, "{text}");
    }
}
