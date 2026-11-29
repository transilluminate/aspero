//! Editorial notices from PubMed's comments and corrections, which Europe
//! PMC's core records carry as `commentCorrectionList`:
//!
//! ```json
//! {"source": "MED", "id": "42240000", "type": "Erratum in",
//!  "reference": "Endoscopy. 2026 Aug;58(8):C12. doi: 10.1055/a-2881-7411."}
//! ```
//!
//! Crossref often lacks these (10.1055/a-2863-8314 has no `updated-by`,
//! while PubMed lists its erratum). Each `… in` names the notice about
//! this work ([`Work::notices`]); each `… for` or `… of` the work this
//! record is a notice for ([`Work::notice_for`]). Comments, preprints and
//! reprints are not notices and are left out.

use aspero_core::id::scan;
use aspero_core::{
    IdKind, Notice, NoticeFor, NoticeKind, PartialDate, Pmid, Work, WorkId, csl::null_default,
};
use serde::Deserialize;

/// The provider's name on the notices it reports.
const SOURCE: &str = "europepmc";

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub(crate) struct CommentCorrections {
    #[serde(rename = "commentCorrection")]
    #[serde(deserialize_with = "null_default")]
    comment_correction: Vec<CommentCorrection>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct CommentCorrection {
    /// The other record's id in `source` (a PMID for `MED`).
    id: Option<String>,
    source: Option<String>,
    /// The other work as cited: "Journal. 2026 Aug;58(8):C12. doi: 10.…".
    reference: Option<String>,
    #[serde(rename = "type")]
    link_type: Option<String>,
}

/// Which way a link points: to the notice about this work, or to the work
/// this record is the notice for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Direction {
    NoticeIn,
    NoticeFor,
}

/// A link type's notice kind and direction (PubMed's names, any case):
/// errata, retractions, expressions of concern and updates (a newer
/// version: a Cochrane review's update, a preprint's journal article).
/// PubMed's "Retracted and republished in" (also spelled without its
/// space) retracts the work too, its link being to the replacement.
fn kind_of(link_type: &str) -> Option<(NoticeKind, Direction)> {
    let t = link_type.trim().to_ascii_lowercase();
    let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
    let (kind, dir) = match t.as_str() {
        "erratum in" => (NoticeKind::Correction, Direction::NoticeIn),
        "erratum for" => (NoticeKind::Correction, Direction::NoticeFor),
        "retraction in" | "retracted and republished in" | "retractedand republished in" => {
            (NoticeKind::Retraction, Direction::NoticeIn)
        }
        "retraction of" => (NoticeKind::Retraction, Direction::NoticeFor),
        "expression of concern in" => (NoticeKind::ExpressionOfConcern, Direction::NoticeIn),
        "expression of concern for" => (NoticeKind::ExpressionOfConcern, Direction::NoticeFor),
        "update in" => (NoticeKind::NewVersion, Direction::NoticeIn),
        "update of" => (NoticeKind::NewVersion, Direction::NoticeFor),
        _ => return None,
    };
    Some((kind, dir))
}

impl CommentCorrection {
    /// The other work's identifier: the DOI its reference gives, else its
    /// PMID. The DOI first, as Crossref and Retraction Watch name notices
    /// by DOI: the same notice is then listed once.
    fn other(&self) -> Option<WorkId> {
        let doi = self.reference.as_deref().and_then(|r| {
            scan(r)
                .into_iter()
                .map(|m| m.id)
                .find(|id| id.kind() == IdKind::Doi)
        });
        doi.or_else(|| {
            let pmid = self.id.as_deref()?;
            (self.source.as_deref() == Some("MED"))
                .then(|| pmid.parse::<Pmid>().ok().map(WorkId::Pmid))
                .flatten()
        })
    }

    /// When the other work appeared, as its reference gives it: "2026
    /// Aug", "2025 Nov 29" after the journal's name.
    fn date(&self) -> Option<PartialDate> {
        let reference = self.reference.as_deref()?;
        let (_, rest) = reference.split_once(". ")?;
        let mut words = rest
            .split([' ', ';', ':', '.', ','])
            .filter(|w| !w.is_empty());
        let year: i16 = words
            .next()
            .filter(|y| y.len() == 4)
            .and_then(|y| y.parse().ok())?;
        let month = words.next().and_then(month);
        let day = month
            .and(words.next())
            .filter(|d| d.len() <= 2)
            .and_then(|d| d.parse().ok());
        PartialDate::new(year, month, day).or_else(|| PartialDate::new(year, month, None))
    }
}

fn month(word: &str) -> Option<u8> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let word = word.to_ascii_lowercase();
    let at = MONTHS.iter().position(|m| word.starts_with(m))?;
    u8::try_from(at + 1).ok()
}

impl CommentCorrections {
    /// Adds the notices these links name to `work` (whose identifiers are
    /// `own`), each once: a link to the work itself is no notice. A
    /// retraction named replaces a bare retraction flag.
    pub(crate) fn add_to(&self, work: &mut Work, own: &[WorkId]) {
        let typed: Vec<(&CommentCorrection, NoticeKind, Direction, Option<WorkId>)> = self
            .comment_correction
            .iter()
            .filter_map(|link| {
                let (kind, dir) = link.link_type.as_deref().and_then(kind_of)?;
                Some((link, kind, dir, link.other()))
            })
            .collect();
        // PubMed may list a notice as an update too (an expression of
        // concern as "Update in"): it is the notice, not a newer version.
        let notices: Vec<&WorkId> = typed
            .iter()
            .filter(|(_, kind, _, _)| *kind != NoticeKind::NewVersion)
            .filter_map(|(_, _, _, other)| other.as_ref())
            .collect();
        for (link, kind, dir, other) in typed.iter().cloned() {
            let own_link = other.as_ref().is_some_and(|o| own.contains(o));
            let a_notice = kind == NoticeKind::NewVersion
                && other.as_ref().is_some_and(|o| notices.contains(&o));
            if own_link || a_notice {
                continue;
            }
            match dir {
                Direction::NoticeIn => {
                    let date = link.date();
                    // Named by its reference alone ("N Engl J Med. 2010 Nov
                    // 4;363(19):1877."), a notice is told from another by
                    // its date.
                    let known = |n: &Notice| {
                        n.kind == kind && n.notice == other && (other.is_some() || n.date == date)
                    };
                    if work.notices.iter().any(known) {
                        continue;
                    }
                    let mut notice = Notice::new(kind.clone());
                    notice.notice = other;
                    notice.date = date;
                    notice.source = Some(SOURCE.into());
                    // The "Retracted Publication" flag, undated: this names it.
                    let flag =
                        |n: &&mut Notice| n.kind == kind && n.notice.is_none() && n.date.is_none();
                    match work.notices.iter_mut().find(flag) {
                        Some(flag) => *flag = notice,
                        None => work.notices.push(notice),
                    }
                }
                Direction::NoticeFor => {
                    let Some(target) = other else { continue };
                    if work
                        .notice_for
                        .iter()
                        .any(|t| t.kind == kind && t.work == target)
                    {
                        continue;
                    }
                    let mut target = NoticeFor::new(kind, target);
                    target.date = link.date();
                    target.source = Some(SOURCE.into());
                    work.notice_for.push(target);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(json: &str) -> CommentCorrections {
        serde_json::from_str(json).unwrap()
    }

    fn id(s: &str) -> WorkId {
        s.parse().unwrap()
    }

    /// PMID 42127996 (10.1055/a-2863-8314, ESGE 2026): Crossref names no
    /// erratum, PubMed does.
    #[test]
    fn an_erratum_in_is_a_correction_named_by_its_doi() {
        let cc = links(
            r#"{"commentCorrection": [{"source": "MED", "type": "Erratum in",
            "reference": "Endoscopy. 2026 Aug;58(8):C12. doi: 10.1055/a-2881-7411.",
            "orderIn": 1}, {"source": "MED", "id": "1", "type": "Comment in",
            "reference": "Gut. 2026. doi: 10.1136/x."}]}"#,
        );
        let mut work = Work::default();
        cc.add_to(&mut work, &[id("pmid:42127996")]);
        let [notice] = &work.notices[..] else {
            panic!("{:?}", work.notices)
        };
        assert_eq!(notice.kind, NoticeKind::Correction);
        assert_eq!(notice.notice, Some(id("doi:10.1055/a-2881-7411")));
        assert_eq!(notice.date, "2026-08".parse().ok());
        assert_eq!(notice.source.as_deref(), Some("europepmc"));
        assert!(work.notice_for.is_empty());
    }

    /// RE-LY (PMID 19717844) and MERINO (PMID 30208454): Crossref names
    /// neither erratum. RE-LY's reference gives no DOI or PMID: kept by
    /// its kind and date, as `Notice` holds no journal, volume or page.
    #[test]
    fn an_erratum_named_by_reference_alone_is_kept() {
        let rely = links(
            r#"{"commentCorrection": [{"source": "MED", "type": "Erratum in",
            "reference": "N Engl J Med. 2010 Nov 4;363(19):1877.", "orderIn": 1}]}"#,
        );
        let mut work = Work::default();
        rely.add_to(
            &mut work,
            &[id("pmid:19717844"), id("10.1056/nejmoa0905561")],
        );
        let [erratum] = &work.notices[..] else {
            panic!("{:?}", work.notices)
        };
        assert_eq!(erratum.kind, NoticeKind::Correction);
        assert_eq!(erratum.notice, None);
        assert_eq!(erratum.date, "2010-11-04".parse().ok());
        assert_eq!(erratum.source.as_deref(), Some("europepmc"));

        let merino = links(
            r#"{"commentCorrection": [{"source": "MED", "type": "Erratum in",
            "reference": "JAMA. 2019 Jun 18;321(23):2370. doi: 10.1001/jama.2019.6706."},
            {"source": "MED", "type": "Erratum in", "reference": "J Example. 2020 Jan 2;1(1):9."}]}"#,
        );
        let mut work = Work::default();
        merino.add_to(
            &mut work,
            &[id("pmid:30208454"), id("10.1001/jama.2018.12163")],
        );
        let got: Vec<(Option<String>, Option<String>)> = work
            .notices
            .iter()
            .map(|n| {
                (
                    n.notice.as_ref().map(ToString::to_string),
                    n.date.map(|d| d.to_string()),
                )
            })
            .collect();
        assert_eq!(
            got,
            [
                (
                    Some("doi:10.1001/jama.2019.6706".to_owned()),
                    Some("2019-06-18".to_owned())
                ),
                // A second erratum, named by reference alone (made up).
                (None, Some("2020-01-02".to_owned())),
            ]
        );
    }

    /// PMID 27268381's links (J Matern Fetal Neonatal Med 2017): an
    /// expression of concern, then the retraction; and the retraction
    /// notice's own record, PMID 41946668, for it.
    #[test]
    fn both_directions_and_every_kind() {
        let cc = links(
            r#"{"commentCorrection": [
            {"source": "MED", "id": "36510347", "type": "Expression of concern in",
             "reference": "J Matern Fetal Neonatal Med. 2022 Dec;35(26):10709. doi: 10.1080/14767058.2022.2156877."},
            {"source": "MED", "id": "41946668", "type": "Retraction in",
             "reference": "J Matern Fetal Neonatal Med. 2026 Dec;39(1):2654277. doi: 10.1080/14767058.2026.2654277."},
            {"source": "MED", "id": "21833953", "type": "Update in",
             "reference": "Cochrane Database Syst Rev. 2011 Aug 10;(8):CD005191. doi: 10.1002/14651858.CD005191.pub3."},
            {"source": "MED", "id": "99", "type": "Retraction in", "reference": "Lancet. 2020."}
            ]}"#,
        );
        let mut work = Work::default();
        // Europe PMC's "Retracted Publication" flag, read first.
        work.notices.push(Notice::new(NoticeKind::Retraction));
        cc.add_to(&mut work, &[id("pmid:27268381")]);
        let got: Vec<(&str, Option<String>, Option<String>)> = work
            .notices
            .iter()
            .map(|n| {
                (
                    n.kind.as_str(),
                    n.notice.as_ref().map(ToString::to_string),
                    n.date.map(|d| d.to_string()),
                )
            })
            .collect();
        let s = |x: &str| Some(x.to_owned());
        assert_eq!(
            got,
            [
                (
                    "retraction",
                    s("doi:10.1080/14767058.2026.2654277"),
                    s("2026-12")
                ),
                (
                    "expression_of_concern",
                    s("doi:10.1080/14767058.2022.2156877"),
                    s("2022-12")
                ),
                (
                    "new_version",
                    s("doi:10.1002/14651858.cd005191.pub3"),
                    s("2011-08-10")
                ),
                ("retraction", s("pmid:99"), s("2020")),
            ]
        );

        let notice = links(
            r#"{"commentCorrection": [
            {"source": "MED", "id": "27268381", "type": "Retraction of",
             "reference": "J Matern Fetal Neonatal Med. 2017 Apr;30(8):962-966. doi: 10.1080/14767058.2016.1192601."},
            {"source": "MED", "id": "38411286", "type": "Erratum for", "reference": "Epilepsia. 2024 Apr;65(4):1072-1091."},
            {"source": "MED", "id": "27226472", "type": "Expression of concern for", "reference": "x"},
            {"source": "MED", "id": "19588369", "type": "Update of", "reference": "x"},
            {"source": "MED", "type": "Erratum for", "reference": "no identifier"}
            ]}"#,
        );
        let mut work = Work::default();
        notice.add_to(&mut work, &[id("pmid:41946668")]);
        let got: Vec<(&str, String)> = work
            .notice_for
            .iter()
            .map(|t| (t.kind.as_str(), t.work.to_string()))
            .collect();
        assert_eq!(
            got,
            [
                ("retraction", "doi:10.1080/14767058.2016.1192601".to_owned()),
                ("correction", "pmid:38411286".to_owned()),
                ("expression_of_concern", "pmid:27226472".to_owned()),
                ("new_version", "pmid:19588369".to_owned()),
            ]
        );
        assert!(work.notices.is_empty());
    }

    #[test]
    fn repeats_and_links_to_the_work_itself_add_nothing() {
        let cc = links(
            r#"{"commentCorrection": [
            {"source": "MED", "id": "2", "type": "Erratum in", "reference": "J. 2020 Jan. doi: 10.1000/a"},
            {"source": "MED", "id": "2", "type": "erratum in", "reference": "J. 2020 Jan. doi: 10.1000/a."},
            {"source": "MED", "id": "1", "type": "Erratum for", "reference": "J. 2019."},
            {"source": "MED", "id": "1", "type": "Retraction in", "reference": "J. 2019."},
            {"source": "MED", "id": "3", "type": "Retractedand republished in",
             "reference": "JAMA Netw Open. 2026 May 01;9(5):e2610702. doi: 10.1001/jamanetworkopen.2026.10702."}
            ]}"#,
        );
        let mut work = Work::default();
        cc.add_to(&mut work, &[id("pmid:1")]);
        let kinds: Vec<&str> = work.notices.iter().map(|n| n.kind.as_str()).collect();
        assert_eq!(kinds, ["correction", "retraction"]);
        assert!(work.notice_for.is_empty());

        // PMID 27268381 lists its expression of concern as an update too
        // (holdout-5 #135), and the notice its article likewise.
        let eoc = "J Matern Fetal Neonatal Med. 2022 Dec;35(26):10709. doi: 10.1080/14767058.2022.2156877.";
        let cc = links(&format!(
            r#"{{"commentCorrection": [
            {{"source": "MED", "id": "36510347", "type": "Expression of concern in", "reference": "{eoc}"}},
            {{"source": "MED", "id": "36510347", "type": "Update in", "reference": "{eoc}"}}]}}"#
        ));
        let mut work = Work::default();
        cc.add_to(&mut work, &[id("pmid:27268381")]);
        let kinds: Vec<&str> = work.notices.iter().map(|n| n.kind.as_str()).collect();
        assert_eq!(kinds, ["expression_of_concern"]);
        let article = "J Matern Fetal Neonatal Med. 2017 Apr;30(8):962-966.";
        let cc = links(&format!(
            r#"{{"commentCorrection": [
            {{"source": "MED", "id": "27268381", "type": "Expression of concern for", "reference": "{article}"}},
            {{"source": "MED", "id": "27268381", "type": "Update of", "reference": "{article}"}}]}}"#
        ));
        let mut work = Work::default();
        cc.add_to(&mut work, &[id("pmid:36510347")]);
        let kinds: Vec<&str> = work.notice_for.iter().map(|n| n.kind.as_str()).collect();
        assert_eq!(kinds, ["expression_of_concern"]);
        assert!(links("{}").comment_correction.is_empty());
        assert!(
            serde_json::from_str::<CommentCorrections>(r#"{"commentCorrection": null}"#).is_ok()
        );
    }
}
