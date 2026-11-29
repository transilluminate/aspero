//! Which of a work's DOIs names it, where its record carries two.
//!
//! An aggregator's record may carry another work's DOI as well as its own:
//! OpenAlex answers a lookup of the 2005 Lancet CRASH trial's DOI with its
//! record W2120737609, whose own DOI is a CRC Press chapter reprinting the
//! paper in 2026. A work is then named by the DOI it was asked for
//! ([`name_by`]), so [`canonical`] gives the Lancet's DOI there, as for
//! Crossref's record of it. Two DOIs of one work's versions, a preprint's
//! or a dataset's beside the article's, or one DOI spelled two ways
//! ([`one_works_dois`]), keep [`canonical`]'s choice: the article's.

use super::{Doi, WorkId, canonical};
use crate::matching::{preprint_server_of, same_work_id};

/// `ids`, a work's identifiers, with `by`, a DOI among them, moved before
/// the DOI [`canonical`] would name the work by, where the two are
/// another work's DOIs ([`another_works_doi`]): [`canonical`] then names
/// the work `by`. Nothing moves when `by` isn't a DOI, isn't among `ids`,
/// or is a version of the DOI named (a preprint asked for, its article's
/// record found: the article's DOI still names it).
pub fn name_by(ids: &mut Vec<WorkId>, by: &WorkId) {
    let WorkId::Doi(asked) = by else {
        return;
    };
    let Some(at) = ids.iter().position(|id| same_work_id(id, by)) else {
        return;
    };
    let Some(named) = canonical(ids).and_then(|n| ids.iter().position(|id| id == n)) else {
        return;
    };
    let WorkId::Doi(own) = &ids[named] else {
        return;
    };
    if named < at && another_works_doi(asked, own) {
        let id = ids.remove(at);
        ids.insert(named, id);
    }
}

/// Whether `a` and `b`, two DOIs one record carries, may be two works'
/// rather than one's: neither is a version's ([`version_doi`]) and they
/// aren't one work's ([`one_works_dois`]). Two registrants' DOIs for one
/// article (JSTOR's beside the publisher's) count: only the registry's
/// records tell them from a reprint's.
pub fn another_works_doi(a: &Doi, b: &Doi) -> bool {
    !version_doi(a) && !version_doi(b) && !one_works_dois(a, b)
}

/// Whether `a` and `b` are one work's DOI: the same but for punctuation
/// (APA's `10.1037//0022-3514…` beside `10.1037/0022-3514…`, Oxford's
/// `clipsy.bpg016` beside `clipsy/bpg016`), one a part of the other (a
/// PLOS figure's `….t001`, a dataset's files), or two numbered versions
/// of one (`….v1`, `…/v2`). Not a Cochrane review's versions (`….pub2`,
/// [`Doi::other_version`]): each is its own work, with its own date,
/// PMID and copy.
pub fn one_works_dois(a: &Doi, b: &Doi) -> bool {
    if a.other_version(b) {
        return false;
    }
    let key = |d: &str| -> String { d.chars().filter(char::is_ascii_alphanumeric).collect() };
    let (a, b) = (a.as_str(), b.as_str());
    let part = |whole: &str, part: &str| {
        part.strip_prefix(whole)
            .is_some_and(|rest| rest.starts_with(['.', '/']))
    };
    key(a) == key(b) || part(a, b) || part(b, a) || unversioned(a) == unversioned(b)
}

/// `doi` without a trailing version number (`.v2`, `/v2`).
fn unversioned(doi: &str) -> &str {
    let Some(at) = doi.rfind(['.', '/']) else {
        return doi;
    };
    let tail = &doi[at + 1..];
    let numbered = tail
        .strip_prefix('v')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
    if numbered { &doi[..at] } else { doi }
}

/// Repositories whose DOIs name a dataset or its files, beside the
/// article's: Zenodo, figshare (also under publishers' own prefixes),
/// Dryad.
const DATA_REPOSITORIES: &[&str] = &["10.5281/", "10.6084/", "10.5061/"];

/// Whether `doi` is another version's than an article's: a preprint's
/// (arXiv, bioRxiv, Research Square, SSRN, …, or a publisher's own, as
/// JMIR's `10.2196/preprints.54419`), a dataset's, or a
/// Copernicus discussion paper's (`10.5194/cp-2018-82`, before
/// `10.5194/cp-14-1529-2018`).
pub fn version_doi(doi: &Doi) -> bool {
    let s = doi.as_str();
    doi.is_arxiv()
        || preprint_server_of(&WorkId::Doi(doi.clone())).is_some()
        || doi.suffix().starts_with("preprints")
        || DATA_REPOSITORIES.iter().any(|p| s.starts_with(p))
        || ["figshare", "zenodo", "dryad"]
            .iter()
            .any(|r| s.contains(r))
        || (doi.prefix() == "10.5194" && discussion_paper(doi.suffix()))
}

/// A Copernicus discussion paper's suffix: journal, year, number
/// (`cp-2018-82`); the final paper's has volume, page and year.
fn discussion_paper(suffix: &str) -> bool {
    let parts: Vec<&str> = suffix.split('-').collect();
    matches!(parts.as_slice(), [journal, year, number]
        if journal.bytes().all(|b| b.is_ascii_lowercase())
            && year.len() == 4
            && [year, number].iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(list: &[&str]) -> Vec<WorkId> {
        list.iter().map(|s| s.parse().unwrap()).collect()
    }

    /// The work's name once found by `by`.
    fn named(list: &[&str], by: &str) -> String {
        let mut ids = ids(list);
        name_by(&mut ids, &by.parse().unwrap());
        canonical(&ids).unwrap().to_string()
    }

    const CHAPTER: &str = "doi:10.1201/9781003416197-38";
    const LANCET: &str = "doi:10.1016/s0140-6736(05)66552-x";

    #[test]
    fn a_work_is_named_by_another_works_doi_it_was_found_by() {
        // W2120737609 found by the Lancet's DOI, which it carries after
        // its own, a reprint's.
        let found = ["openalex:W2120737609", CHAPTER, "pmid:15936423", LANCET];
        assert_eq!(named(&found, LANCET), LANCET);
        let mut moved = ids(&found);
        name_by(&mut moved, &LANCET.parse().unwrap());
        assert_eq!(
            moved,
            ids(&["openalex:W2120737609", LANCET, CHAPTER, "pmid:15936423"])
        );
        // By its own DOI, or by a PMID: as before.
        assert_eq!(named(&found, CHAPTER), CHAPTER);
        assert_eq!(named(&found, "pmid:15936423"), CHAPTER);
        // A DOI it doesn't carry names nothing.
        assert_eq!(named(&found, "doi:10.1234/other"), CHAPTER);
        // A Cochrane review's earlier version is its own work.
        let pub3 = "doi:10.1002/14651858.cd012221.pub3";
        let pub2 = "doi:10.1002/14651858.cd012221.pub2";
        assert_eq!(named(&[pub3, pub2], pub2), pub2);
    }

    #[test]
    fn a_version_found_by_keeps_the_articles_name() {
        for (own, asked) in [
            // A preprint's DOI: the article's names the work.
            (
                "doi:10.3389/fpls.2023.1185616",
                "doi:10.1101/2022.12.11.519980",
            ),
            ("doi:10.1016/j.mex.2025.103645", "doi:10.2139/ssrn.5320343"),
            // The article's DOI, found on its preprint's record (SSRN's).
            ("doi:10.2139/ssrn.2907247", "doi:10.1257/jep.31.1.205"),
            // A dataset's version, a part, one DOI spelled two ways.
            ("doi:10.5281/zenodo.24201965", "doi:10.5281/zenodo.24201966"),
            ("doi:10.3886/icpsr36127", "doi:10.3886/icpsr36127.v3"),
            ("doi:10.17632/6kv4yvyysj", "doi:10.17632/6kv4yvyysj.2"),
            (
                "doi:10.1037/0022-3514.42.5.876",
                "doi:10.1037//0022-3514.42.5.876",
            ),
        ] {
            assert_eq!(named(&[own, asked], asked), own, "{own} {asked}");
        }
        // An arXiv DOI never names a work: its arXiv ID or the article's
        // DOI does.
        assert_eq!(
            named(
                &["doi:10.48550/arxiv.1706.03762", "arxiv:1706.03762"],
                "doi:10.48550/arxiv.1706.03762"
            ),
            "arxiv:1706.03762"
        );
    }

    #[test]
    fn versions_and_spellings_are_one_works_dois() {
        let doi = |s: &str| s.parse::<Doi>().unwrap();
        for (a, b) in [
            ("10.1093/clipsy.bpg016", "10.1093/clipsy/bpg016"),
            ("10.3886/icpsr04652.v6", "10.3886/icpsr04652.v1"),
            ("10.7910/dvn/tjclkp", "10.7910/dvn/tjclkp/0a2xtw"),
        ] {
            assert!(one_works_dois(&doi(a), &doi(b)), "{a} {b}");
            assert!(!another_works_doi(&doi(a), &doi(b)), "{a} {b}");
        }
        for (a, b) in [
            ("10.1201/9781003416197-38", "10.1016/s0140-6736(05)66552-x"),
            ("10.2307/2408204", "10.1111/j.1558-5646.1981.tb04919.x"),
            (
                "10.1002/14651858.cd001955.pub5",
                "10.1002/14651858.cd001955.pub4",
            ),
        ] {
            assert!(another_works_doi(&doi(a), &doi(b)), "{a} {b}");
        }
        assert!(version_doi(&doi("10.5194/cp-2018-82")));
        assert!(!version_doi(&doi("10.5194/cp-14-1529-2018")));
        assert!(version_doi(&doi("10.2196/preprints.54419")));
    }
}
