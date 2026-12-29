//! Notices PubMed names by reference alone ("Erratum in: J Antimicrob
//! Chemother. 2012 May;67(5):1304"), with no DOI or PMID: a full lookup
//! finds each in the DOI's registry by journal, volume and first page.

use aspero_core::SourceRecord;

/// A notice named by reference alone ([`aspero_europepmc::CitedNotice`]).
#[cfg(feature = "europepmc")]
pub(crate) type CitedNotice = aspero_europepmc::CitedNotice;
/// Without Europe PMC there are none.
#[cfg(not(feature = "europepmc"))]
pub(crate) type CitedNotice = std::convert::Infallible;

/// The notices `record` (an index's, its response kept), result `i`'s,
/// names by reference alone.
#[cfg(feature = "europepmc")]
pub(crate) fn cited_in(i: usize, record: &SourceRecord) -> Vec<(usize, CitedNotice)> {
    let cited = aspero_europepmc::cited_notices(record);
    cited.into_iter().map(|c| (i, c)).collect()
}

#[cfg(not(feature = "europepmc"))]
pub(crate) fn cited_in(_: usize, _: &SourceRecord) -> Vec<(usize, CitedNotice)> {
    Vec::new()
}

#[cfg(feature = "europepmc")]
mod resolve {
    use aspero_core::matching::{WorkKind, derivative_work_kind, normalise};
    use aspero_core::publication::{first_page, same_journal, same_page};
    use aspero_core::{
        Error, FieldSet, IdKind, PageReq, SearchQuery, SourceRecord, WorkId, YearRange,
    };

    use super::CitedNotice;
    use crate::limit::Limit;
    use crate::registry::earlier;
    use crate::{Engine, EngineError, LookupReport, add_usage};

    /// Hits asked for per notice: a page can carry several notices (the
    /// Lancet's "Department of Error").
    const ROWS: u32 = 10;

    impl Engine {
        /// Names each notice `cited` (by result) from the DOI's registry:
        /// one search, cached, per notice, by its reference, in its
        /// journal (by ISSN, when the work's own) and year or the year
        /// before (online first), its hit told as [`pick`] tells. It is
        /// dated by the hit when that is earlier, as notices are. A search
        /// still out at the `limit` has timed out.
        pub(crate) async fn resolve_cited(
            &self,
            report: &mut LookupReport,
            cited: Vec<(usize, CitedNotice)>,
            limit: &Limit,
        ) {
            let Some(registry) = self.registry() else {
                return;
            };
            let provider = registry.provider.id();
            let searches = cited.iter().map(|(_, c)| {
                let mut query = SearchQuery::citation(c.reference.clone());
                query.years = Some(YearRange {
                    from: Some(c.date.year() - 1),
                    to: Some(c.date.year()),
                });
                if !c.issns.is_empty() {
                    let issns: Vec<String> = c.issns.iter().map(|i| format!("issn:{i}")).collect();
                    query.extra.insert("filter".into(), issns.join(","));
                }
                query.fields = FieldSet::DEFAULT;
                query.page = PageReq::first(ROWS);
                let provider = provider.clone();
                async move {
                    let search = self.search_renewed(Some(provider.as_str()), &query);
                    limit.within(search).await.unwrap_or_else(|| {
                        let error = Error::Timeout;
                        Err(EngineError::Provider { provider, error })
                    })
                }
            });
            let answers = futures::future::join_all(searches).await;
            for ((i, c), answer) in cited.into_iter().zip(answers) {
                let (answer, error) = match answer {
                    Ok((answer, unrenewed)) => (Some(answer), unrenewed),
                    Err(error) => (None, Some(error)),
                };
                if let (Some(error), Some(result)) = (error, report.results.get_mut(i)) {
                    crate::push_new(&mut result.errors, error);
                }
                let Some(answer) = answer else { continue };
                if let Some(u) = answer.usage {
                    add_usage(&mut report.usage, &answer.provider, u);
                }
                let Some(result) = report.results.get_mut(i) else {
                    continue;
                };
                let Some(record) = result.record.as_mut() else {
                    continue;
                };
                let mut own: Vec<WorkId> = record.ids.clone();
                own.push(result.id.clone());
                let hits: Vec<&SourceRecord> = answer.page.hits.iter().map(|h| &h.record).collect();
                let (title, journal) = (&record.work.title, &record.work.container_title);
                let Some(hit) = pick(&c, &own, title.as_deref(), journal.as_deref(), &hits) else {
                    continue;
                };
                let Some(doi) = hit.ids.iter().find(|id| id.kind() == IdKind::Doi) else {
                    continue;
                };
                let notices = &mut record.work.notices;
                // Undated, in a record cached before references without a
                // full stop after the journal were read.
                let unnamed = notices.iter().position(|n| {
                    n.kind == c.kind && n.notice.is_none() && n.date.is_none_or(|d| d == c.date)
                });
                let Some(at) = unnamed else { continue };
                // Another source named it already.
                if notices
                    .iter()
                    .any(|n| n.kind == c.kind && n.notice.as_ref() == Some(doi))
                {
                    notices.remove(at);
                    continue;
                }
                let notice = &mut notices[at];
                notice.notice = Some(doi.clone());
                notice.date = Some(c.date);
                if let Some(appeared) = hit.work.issued.filter(|a| earlier(*a, notice.date)) {
                    notice.deposited = notice.date;
                    notice.date = Some(appeared);
                }
            }
        }
    }

    /// Whether `id` is one of `ids`.
    fn among(ids: &[WorkId], id: &WorkId) -> bool {
        ids.iter()
            .any(|x| aspero_core::matching::same_work_id(x, id))
    }

    /// The hit that is the notice `c` names, about the work whose
    /// identifiers are `own`, titled `title` in `journal`: one in the
    /// journal, volume and first page cited, not the work itself, nor
    /// updating another. A page may hold several (the Lancet's, NEJM's
    /// corrections, each under the title of the article it corrects), so
    /// of those, the one whose record says it updates the work, else the
    /// only one titled as the work, else the only one that may be a notice
    /// ([`may_be_notice`]), if it is titled as one. Otherwise none: a
    /// notice left without its DOI beats one named wrong.
    pub(super) fn pick<'a>(
        c: &CitedNotice,
        own: &[WorkId],
        title: Option<&str>,
        journal: Option<&str>,
        hits: &[&'a SourceRecord],
    ) -> Option<&'a SourceRecord> {
        let years = c.date.year() - 1..=c.date.year();
        let updates = |h: &SourceRecord, ours: bool| {
            h.work
                .notice_for
                .iter()
                .any(|t| among(own, &t.work) == ours)
        };
        let placed: Vec<&SourceRecord> = hits
            .iter()
            .copied()
            .filter(|h| {
                let w = &h.work;
                let in_journal = w.container_title.as_deref().is_some_and(|t| {
                    same_journal(t, &c.journal) || journal.is_some_and(|j| same_journal(t, j))
                });
                in_journal
                    && w.volume
                        .as_deref()
                        .is_some_and(|v| v.trim().eq_ignore_ascii_case(&c.volume))
                    && w.page
                        .as_deref()
                        .is_some_and(|p| same_page(first_page(p), &c.first_page))
                    && w.issued.is_none_or(|d| years.contains(&d.year()))
                    && h.ids.iter().any(|id| id.kind() == IdKind::Doi)
                    && !h.ids.iter().any(|id| among(own, id))
                    && !updates(h, false)
            })
            .collect();
        if let Some(ours) = placed.iter().find(|h| updates(h, true)) {
            return Some(ours);
        }
        let only = |test: &dyn Fn(&str) -> bool| {
            let mut found = placed
                .iter()
                .filter(|h| h.work.title.as_deref().is_some_and(test));
            match (found.next(), found.next()) {
                (Some(only), None) => Some(*only),
                _ => None,
            }
        };
        let as_work = |t: &str| title.is_some_and(|own| titled_as(t, own));
        if let Some(ours) = only(&as_work) {
            return Some(ours);
        }
        // The only notice on the page, not merely the only one titled as
        // one: JAMA titles its notices by what they correct ("Incorrect
        // Author Affiliation", "Incorrect Language", both on 311:1694),
        // and not every such title reads as a notice.
        let maybe: Vec<&SourceRecord> = placed
            .iter()
            .copied()
            .filter(|h| h.work.title.as_deref().is_none_or(may_be_notice))
            .collect();
        match maybe.as_slice() {
            [only] if only.work.title.as_deref().is_some_and(titled_notice) => Some(only),
            _ => None,
        }
    }

    /// Words a notice's title may be made of, beyond those that mark one
    /// ([`titled_notice`]): JAMA's "Incorrect Language", "Omitted Funding
    /// Information", "Error in Quote", "Clarification of Results".
    const NOTICE_WORDS: &[&str] = &[
        "addendum",
        "clarification",
        "clarifications",
        "corrected",
        "correction",
        "corrections",
        "corrigenda",
        "corrigendum",
        "errata",
        "erratum",
        "erroneous",
        "error",
        "errors",
        "inaccuracies",
        "inaccuracy",
        "inaccurate",
        "incorrect",
        "incorrectly",
        "misattributed",
        "mislabeled",
        "mislabelled",
        "misspelled",
        "misspelling",
        "missing",
        "notice",
        "omission",
        "omissions",
        "omitted",
        "retracted",
        "retraction",
        "update",
        "updated",
        "wrong",
    ];

    /// Whether `title` may be a notice's, to count the notices on a page
    /// before taking the only one: one marked as a notice, or with any of
    /// [`NOTICE_WORDS`]. Generous, since one too many only leaves the
    /// notice without its DOI, as it was.
    fn may_be_notice(title: &str) -> bool {
        titled_notice(title)
            || normalise(title)
                .split(' ')
                .any(|w| NOTICE_WORDS.contains(&w))
    }

    /// Whether `title` is the work's `own`, alone or after a notice's
    /// words ("Correction: Validity of a Set of Clinical Criteria …").
    fn titled_as(title: &str, own: &str) -> bool {
        let (title, own) = (normalise(title), normalise(own));
        own.split(' ').count() >= 3 && (title == own || title.ends_with(&format!(" {own}")))
    }

    /// Whether `title` marks an editorial notice: "Erratum", "Correction
    /// to: …", the Lancet's "Department of Error", "Corrections".
    fn titled_notice(title: &str) -> bool {
        let notice = matches!(
            derivative_work_kind(title),
            Some(WorkKind::Correction | WorkKind::Retraction | WorkKind::ExpressionOfConcern)
        );
        notice
            || matches!(
                normalise(title).as_str(),
                "department of error" | "corrections" | "errata" | "erratum"
            )
    }
}

#[cfg(not(feature = "europepmc"))]
impl crate::Engine {
    pub(crate) async fn resolve_cited(
        &self,
        _: &mut crate::LookupReport,
        _: Vec<(usize, CitedNotice)>,
        _: &crate::limit::Limit,
    ) {
    }
}

#[cfg(all(test, feature = "europepmc"))]
mod tests;
