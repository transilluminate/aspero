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
use aspero_core::publication::{first_page, same_journal};
use aspero_core::{
    IdKind, Notice, NoticeFor, NoticeKind, PartialDate, Pmid, SourceRecord, Work, WorkId,
    csl::null_default,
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
        Some(cited(self.reference.as_deref()?)?.date)
    }
}

/// A work as PubMed's links cite it: "J Antimicrob Chemother. 2012
/// May;67(5):1304", "N Engl J Med 2002 Sep 19;347(12):955" (no full stop
/// after the journal), "BMJ. 2014;348:g7".
#[derive(Debug, Clone, PartialEq, Eq)]
struct Cited {
    journal: String,
    date: PartialDate,
    volume: Option<String>,
    first_page: Option<String>,
}

/// The parts of `reference`: the journal's name up to the year, the date
/// (year, then month and day if given), then volume, issue and pages
/// after a semicolon. The DOI, if given, is left out.
fn cited(reference: &str) -> Option<Cited> {
    let reference = reference.split(" doi:").next().unwrap_or_default().trim();
    let reference = reference.trim_end_matches('.');
    let (head, place) = match reference.split_once(';') {
        Some((head, place)) => (head, Some(place)),
        None => (reference, None),
    };
    let words: Vec<&str> = head.split_whitespace().collect();
    let clean = |w: &str| w.trim_end_matches(['.', ',']).to_owned();
    let at = (1..words.len()).find(|&i| is_year(&clean(words[i])))?;
    let journal = clean(&words[..at].join(" "));
    let year: i16 = clean(words[at]).parse().ok()?;
    let mut rest = words[at + 1..]
        .iter()
        .flat_map(|w| w.split(['.', ',', ':']))
        .filter(|w| !w.is_empty());
    let month = rest.next().and_then(month);
    let day = month
        .and(rest.next())
        .filter(|d| d.len() <= 2)
        .and_then(|d| d.parse().ok());
    let date =
        PartialDate::new(year, month, day).or_else(|| PartialDate::new(year, month, None))?;
    // "67(5):1304", "348:g7", "18(1):79-82; author reply 83".
    let place = place.map(|p| p.split(';').next().unwrap_or_default());
    let (volume, pages) = place.and_then(|p| p.split_once(':')).unzip();
    let some = |s: &str| Some(s.trim().to_owned()).filter(|s| !s.is_empty());
    Some(Cited {
        journal,
        date,
        volume: volume.and_then(|v| some(v.split('(').next().unwrap_or_default())),
        first_page: pages.and_then(|p| some(first_page(p))),
    })
}

fn is_year(word: &str) -> bool {
    word.len() == 4
        && word.bytes().all(|b| b.is_ascii_digit())
        && word
            .parse::<i16>()
            .is_ok_and(|y| (1600..=2100).contains(&y))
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

/// A notice about a work that PubMed names by its reference alone, with
/// no DOI or PMID ("Erratum in: J Antimicrob Chemother. 2012
/// May;67(5):1304"): listed in [`Work::notices`] without an identifier,
/// and dated by the reference. Enough to find it in the DOI's registry.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct CitedNotice {
    pub kind: NoticeKind,
    /// The reference as PubMed gives it.
    pub reference: String,
    /// The journal's name as cited, usually its abbreviation.
    pub journal: String,
    /// As the reference gives it: the date of the notice listed.
    pub date: PartialDate,
    pub volume: String,
    pub first_page: String,
    /// The journal's ISSNs when it is the work's own (an erratum in the
    /// journal it corrects), as Europe PMC gives them; else none.
    pub issns: Vec<String>,
}

/// The work's journal as Europe PMC names it, and its ISSNs.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct OwnJournal {
    title: Option<String>,
    isoabbreviation: Option<String>,
    medline_abbreviation: Option<String>,
    issn: Option<String>,
    essn: Option<String>,
}

impl OwnJournal {
    fn names(&self, journal: &str) -> bool {
        [
            &self.title,
            &self.isoabbreviation,
            &self.medline_abbreviation,
        ]
        .into_iter()
        .flatten()
        .any(|name| same_journal(name, journal))
    }

    fn issns(&self) -> Vec<String> {
        let mut issns: Vec<String> = [&self.issn, &self.essn]
            .into_iter()
            .flatten()
            .map(|i| i.trim().to_owned())
            .filter(|i| !i.is_empty())
            .collect();
        issns.dedup();
        issns
    }
}

/// The notices `record` (Europe PMC's, its response kept) names by
/// reference alone, each once, with a volume and a first page to find it
/// by. None for another provider's record.
pub fn cited_notices(record: &SourceRecord) -> Vec<CitedNotice> {
    #[derive(Default, Deserialize)]
    #[serde(default, rename_all = "camelCase")]
    struct Wire {
        #[serde(deserialize_with = "null_default")]
        comment_correction_list: CommentCorrections,
        #[serde(deserialize_with = "null_default")]
        journal_info: WireJournalInfo,
    }
    #[derive(Default, Deserialize)]
    #[serde(default)]
    struct WireJournalInfo {
        #[serde(deserialize_with = "null_default")]
        journal: OwnJournal,
    }
    if record.source != crate::ID {
        return Vec::new();
    }
    let Ok(wire) = serde_json::from_str::<Wire>(&record.raw.body) else {
        return Vec::new();
    };
    let mut found: Vec<CitedNotice> = Vec::new();
    for link in &wire.comment_correction_list.comment_correction {
        let Some((kind, Direction::NoticeIn)) = link.link_type.as_deref().and_then(kind_of) else {
            continue;
        };
        if kind == NoticeKind::NewVersion || link.other().is_some() {
            continue;
        }
        let Some(reference) = link.reference.as_deref() else {
            continue;
        };
        let Some(Cited {
            journal,
            date,
            volume: Some(volume),
            first_page: Some(first_page),
        }) = cited(reference)
        else {
            continue;
        };
        let own = &wire.journal_info.journal;
        let notice = CitedNotice {
            kind,
            reference: reference.trim().to_owned(),
            issns: if own.names(&journal) {
                own.issns()
            } else {
                Vec::new()
            },
            journal,
            date,
            volume,
            first_page,
        };
        if !found.contains(&notice) {
            found.push(notice);
        }
    }
    found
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

    /// PubMed's references, as its links cite works: with and without a
    /// full stop after the journal, a day range, no issue, no volume.
    #[test]
    fn references_are_read_into_their_parts() {
        let read = |r: &str| {
            let c = cited(r).unwrap();
            (
                c.journal,
                c.date.to_string(),
                c.volume.unwrap_or_default(),
                c.first_page.unwrap_or_default(),
            )
        };
        let own = |j: &str, d: &str, v: &str, p: &str| {
            (j.to_owned(), d.to_owned(), v.to_owned(), p.to_owned())
        };
        assert_eq!(
            read("J Antimicrob Chemother. 2012 May;67(5):1304"),
            own("J Antimicrob Chemother", "2012-05", "67", "1304")
        );
        // ALIVE's erratum (PMID 11907287): no full stop, so undated before.
        assert_eq!(
            read("N Engl J Med 2002 Sep 19;347(12):955"),
            own("N Engl J Med", "2002-09-19", "347", "955")
        );
        assert_eq!(
            read("JAMA. 2014 Apr 23-30;311(16):1694"),
            own("JAMA", "2014-04", "311", "1694")
        );
        assert_eq!(read("BMJ. 2014;348:g7"), own("BMJ", "2014", "348", "g7"));
        assert_eq!(
            read("Int J Behav Med. 2011 Mar;18(1):79-82; author reply 83."),
            own("Int J Behav Med", "2011-03", "18", "79")
        );
        assert_eq!(
            read("Endoscopy. 2026 Aug;58(8):C12. doi: 10.1055/a-2881-7411."),
            own("Endoscopy", "2026-08", "58", "C12")
        );
        // A Cochrane review's update gives no volume.
        assert_eq!(
            read("Cochrane Database Syst Rev. 2011 Aug 10;(8):CD005191."),
            own("Cochrane Database Syst Rev", "2011-08-10", "", "CD005191")
        );
        assert_eq!(read("Lancet. 2020.").1, "2020");
        assert!(cited("no identifier").is_none());
        assert!(cited("2020 Jan;1(1):2").is_none(), "no journal");
    }

    /// PMID 22086858 (10.1093/jac/dkr450), minimised: its erratum is named
    /// by reference alone, in its own journal.
    #[test]
    fn notices_cited_by_reference_alone_are_listed_to_be_found() {
        let value = serde_json::json!({
            "id": "22086858", "source": "MED", "pmid": "22086858",
            "doi": "10.1093/jac/dkr450",
            "title": "Guidelines for the diagnosis and antibiotic treatment of endocarditis in adults.",
            "journalInfo": {"volume": "67", "issue": "2", "journal": {
                "title": "The Journal of antimicrobial chemotherapy",
                "isoabbreviation": "J Antimicrob Chemother",
                "medlineAbbreviation": "J Antimicrob Chemother",
                "issn": "0305-7453", "essn": "1460-2091"}},
            "pageInfo": "269-289",
            "commentCorrectionList": {"commentCorrection": [
                {"source": "MED", "type": "Erratum in",
                 "reference": "J Antimicrob Chemother. 2012 May;67(5):1304"},
                {"source": "MED", "type": "Erratum in",
                 "reference": "J Antimicrob Chemother. 2012 May;67(5):1304"},
                {"source": "MED", "type": "Erratum in",
                 "reference": "Lancet. 2013 Jan;381(9862):31"},
                {"source": "MED", "id": "2", "type": "Erratum in",
                 "reference": "J Antimicrob Chemother. 2013 Jan;68(1):1"},
                {"source": "MED", "type": "Erratum in",
                 "reference": "J Antimicrob Chemother. 2013. doi: 10.1093/jac/x"},
                {"source": "MED", "type": "Update in",
                 "reference": "J Antimicrob Chemother. 2014;69(1):2"},
                {"source": "MED", "type": "Comment in",
                 "reference": "J Antimicrob Chemother. 2012;67(3):9"},
                {"source": "MED", "type": "Erratum for",
                 "reference": "J Antimicrob Chemother. 2012;67(3):9"},
                {"source": "MED", "type": "Erratum in", "reference": "J Antimicrob Chemother. 2012"}
            ]}
        });
        let record = crate::to_record(&value, jiff::Timestamp::UNIX_EPOCH).unwrap();
        let cited = cited_notices(&record);
        let got: Vec<(&str, &str, &str, &[String])> = cited
            .iter()
            .map(|c| {
                assert_eq!(c.kind, NoticeKind::Correction);
                (
                    c.journal.as_str(),
                    c.volume.as_str(),
                    c.first_page.as_str(),
                    &c.issns[..],
                )
            })
            .collect();
        let issns = ["0305-7453".to_owned(), "1460-2091".to_owned()];
        assert_eq!(
            got,
            [
                ("J Antimicrob Chemother", "67", "1304", &issns[..]),
                // Another journal's: no ISSN to search it by.
                ("Lancet", "381", "31", &[][..]),
            ]
        );
        assert_eq!(
            cited[0].reference,
            "J Antimicrob Chemother. 2012 May;67(5):1304"
        );
        // The notice the record lists is the one cited, by kind and date.
        let listed: Vec<Option<PartialDate>> = record
            .work
            .notices
            .iter()
            .filter(|n| n.notice.is_none())
            .map(|n| n.date)
            .collect();
        assert!(listed.contains(&Some(cited[0].date)), "{listed:?}");

        // Another provider's record names none.
        let mut other = record.clone();
        other.source = aspero_core::ProviderId::from_static("crossref");
        assert!(cited_notices(&other).is_empty());
    }
}
