//! Searching one provider: rankings aren't comparable across sources, so
//! a search never fans out.
//!
//! The provider is the one named, else the first, in order of preference
//! ([`SEARCH_ORDER`]), that can search the whole query: its mode, tree,
//! [`SearchQuery::since`], fields and sort ([`Engine::search`]). Filters it
//! can't apply are stripped and reported as ignored. Fields (author, title,
//! container) and sorts it can't apply fail ([`Error::Unsupported`]):
//! dropping one would widen or reorder the search silently. Nothing in a
//! query tree, and no `since`, is ever ignored: either fails
//! ([`Error::UnsupportedQuery`]) with the provider's reason. Relevance never
//! fails; with only fields to rank by, it is the source's own order.
//!
//! A tree is normalised, its leaves checked, the request's own filters
//! folded in as more of its all, and capped at this year when newest first
//! ([`cap_years`]); the provider's `express` then says it or says why not.
//! That one decision is behind both [`Engine::search`] and the offline
//! [`Engine::search_supports`], so they agree. Relations name a work by any
//! identifier and are searched by its OpenAlex work id, looked up first.

use std::sync::Arc;

use aspero_core::truncation::{truncates, wildcard_inside};
use aspero_core::{
    Error, FieldSet, Filter, FilterValue, IdKind, Page, Provider, ProviderId, QueryNode, Refusal,
    RefusalReason, Response, SearchMode, SearchQuery, Sort, TermField, Usage, WorkId, YearRange,
};
use jiff::civil::Date;

use crate::observe::{self, FromCache, op};
use crate::progress::{self, SourceState};
use crate::{Engine, EngineError, Entry, Served};

#[derive(Debug, Clone)]
pub struct SearchReport {
    pub provider: ProviderId,
    pub page: Page,
    /// Query filters the provider can't apply; they were not sent. Fields
    /// (author, title, container) are never ignored: a provider lacking
    /// one fails. Nor is anything in a query tree.
    pub ignored_filters: Vec<Filter>,
    pub usage: Option<Usage>,
    pub served: Served,
}

/// The built-in sources in the order searches prefer them, when no source
/// is named: before any other provider, in their own (lookup) order.
const SEARCH_ORDER: &[&str] = &[
    "openalex",
    "crossref",
    "europepmc",
    "datacite",
    "openlibrary",
];

impl Engine {
    /// Providers that search by keywords, in the order [`search`](Self::search)
    /// picks from: without a `source`, the first.
    pub fn search_providers(&self) -> impl Iterator<Item = &Arc<dyn Provider>> {
        self.searching().into_iter().map(|e| &e.provider)
    }

    /// The searching providers' entries, in the order searches prefer
    /// them: what [`search_providers`](Self::search_providers) lists and
    /// [`first_that_can`](Self::first_that_can) picks from.
    fn searching(&self) -> Vec<&Entry> {
        let mut searching: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| e.provider.capabilities().search)
            .collect();
        // For searching, the broad indexes first, then Europe PMC (for
        // medicine and life sciences) ahead of DataCite (mostly datasets
        // and repositories); other providers keep their order, after.
        searching.sort_by_key(|e| {
            SEARCH_ORDER
                .iter()
                .position(|name| *name == e.provider.id().as_str())
                .unwrap_or(SEARCH_ORDER.len())
        });
        searching
    }

    /// Whether `source` can search by `tree` or, without one, any source
    /// can ([`search`](Self::search) then picks the first that can):
    /// `None` if so, otherwise why, in English (without a source, the
    /// first searching provider's reason, "and no other source can").
    /// Offline and instant; searching anyway fails with the same reason.
    /// Relations' works aren't looked up, so one that doesn't exist fails
    /// only when searched.
    pub fn search_supports(&self, source: Option<&str>, tree: &QueryNode) -> Option<String> {
        self.search_supports_since(source, tree, None)
    }

    /// [`search_supports`](Self::search_supports) for a search that also
    /// asks for only works added since a date ([`SearchQuery::since`]).
    pub fn search_supports_since(
        &self,
        source: Option<&str>,
        tree: &QueryNode,
        since: Option<Date>,
    ) -> Option<String> {
        self.search_refusal(source, tree, since)
            .map(|(_, refusal)| refusal.message)
    }

    /// [`search_supports_since`](Self::search_supports_since), with the
    /// reason as data and the source whose it is (the first asked, when
    /// none can). A tree that's no source's fault has none: a wildcard
    /// inside a word is [`RefusalReason::WildcardInside`], anything else
    /// (nothing to search by, an identifier that isn't one)
    /// [`RefusalReason::Other`].
    pub fn search_refusal(
        &self,
        source: Option<&str>,
        tree: &QueryNode,
        since: Option<Date>,
    ) -> Option<(Option<ProviderId>, Refusal)> {
        let can = |entry: &Entry| {
            check_since(entry, since)?;
            Self::prepare_tree(entry, tree.clone(), None)
        };
        let result = match source {
            Some(name) => self.named_entry(name).and_then(can),
            None => self.first_that_can(false, can).map(|(_, tree)| tree),
        };
        match result {
            Ok(Some(_)) => None,
            Ok(None) => Some((None, EngineError::NothingToSearch.to_string().into())),
            Err(EngineError::Provider {
                provider,
                error: Error::UnsupportedQuery(refusal),
            }) => Some((Some(provider), refusal)),
            // No source's fault.
            Err(EngineError::InvalidQuery(refusal)) => Some((None, refusal)),
            Err(e) => {
                let whose = match &e {
                    EngineError::Provider { provider, .. } | EngineError::Disabled(provider) => {
                        Some(provider.clone())
                    }
                    _ => None,
                };
                Some((whose, e.to_string().into()))
            }
        }
    }

    /// Searches one provider: `source` if given, otherwise the first (in
    /// order of preference) that can search the whole query: its mode, tree,
    /// [`SearchQuery::since`], fields and sort. Fields and sorts it lacks
    /// fail with [`Error::Unsupported`]; other filters it lacks are
    /// ignored, but for `since`. A query tree it can't say, or a `since` it
    /// can't apply, fails with [`Error::UnsupportedQuery`], as
    /// [`search_supports`](Self::search_supports) tells. Without a source,
    /// when none can, the first's reason fails, "and no other source can".
    ///
    /// Keywords, or a title, author or container, holding a truncated word
    /// (`ventilat*`, see [`aspero_core::truncation`]) are searched as the
    /// tree of the same words, so it's obeyed or refused as there.
    pub async fn search(
        &self,
        source: Option<&str>,
        query: &SearchQuery,
    ) -> Result<SearchReport, EngineError> {
        let truncated = truncated_as_tree(query);
        let query = truncated.as_ref().unwrap_or(query);
        self.search_literally(source, query).await
    }

    /// [`search`](Self::search) for words read from a record or a citation,
    /// where a `*` is a footnote's mark, never a truncated word.
    pub(crate) async fn search_literally(
        &self,
        source: Option<&str>,
        query: &SearchQuery,
    ) -> Result<SearchReport, EngineError> {
        Ok(self.search_renewed(source, query).await?.0)
    }

    /// As [`search`](Self::search), saying also why the answer is an old
    /// one, where the call asked past the cache.
    pub(crate) async fn search_renewed(
        &self,
        source: Option<&str>,
        query: &SearchQuery,
    ) -> Result<(SearchReport, Option<EngineError>), EngineError> {
        let work = Box::pin(async {
            let (mut report, failed) = self.search_now(source, query).await?;
            self.drop_notice_abstracts(report.page.hits.iter_mut().map(|h| &mut h.record));
            let provider = report.provider.clone();
            let failed = failed.filter(|_| self.options.fresh);
            let failed = failed.map(|error| EngineError::Provider { provider, error });
            Ok((report, failed))
        });
        let input = || format!("{query:?}");
        self.observed(op::SEARCH, 1, input, work, observe::kind_of)
            .await
    }

    /// The answer, and the source's error where an old one stands in.
    async fn search_now(
        &self,
        source: Option<&str>,
        query: &SearchQuery,
    ) -> Result<(SearchReport, Option<Error>), EngineError> {
        let citation = query.mode == SearchMode::Citation;
        let fields = [Filter::Author, Filter::Title, Filter::Container];
        let has_field = fields.iter().any(|f| query.field(*f).is_some());
        // As in a tree: a type is a name, never the source's filter syntax.
        if let Some(t) = &query.work_type {
            aspero_core::query::check_work_type(t).map_err(invalid)?;
        }
        if query.tree.is_some() {
            if !query.text.trim().is_empty() || has_field || query.place.is_some() {
                return Err(invalid(
                    "a query replaces the keywords, author, title and container: give one or \
                     the other"
                        .into(),
                ));
            }
            if citation {
                return Err(invalid(
                    "a citation search takes a reference, not a query".into(),
                ));
            }
        } else if query.text.trim().is_empty()
            && query.place.is_none()
            && query.extra.is_empty()
            && !has_field
        {
            // Keywords, a field, (verifying) a place, or an expert's own
            // parameters (an OpenAlex `filter` alone): something to find.
            return Err(EngineError::NothingToSearch);
        }
        let plan = |entry: &Entry| self.plan_search(entry, query);
        let (entry, (mut sent, ignored_filters)) = match source {
            Some(name) => {
                let entry = self.named_entry(name)?;
                (entry, plan(entry)?)
            }
            None => self.first_that_can(citation, plan)?,
        };
        let provider = entry.provider.id();
        let mut lookup_usage = Vec::new();
        if let Some(tree) = &mut sent.tree {
            lookup_usage = self.resolve_relations(tree).await?;
        }
        let lookup_usage = lookup_usage
            .into_iter()
            .find(|(p, _)| *p == provider)
            .map(|(_, u)| u);

        let report = |page, usage: Option<Usage>, served| SearchReport {
            provider: provider.clone(),
            page,
            ignored_filters: ignored_filters.clone(),
            usage: match (lookup_usage, usage) {
                (Some(l), Some(u)) => Some(l.then(u)),
                (l, u) => l.or(u),
            },
            served,
        };
        let cached = self.cached_search(&provider, &sent);
        let answered = |page: &Page, cached: bool| {
            let works = page.hits.len();
            progress::source(
                &provider,
                op::SEARCH,
                SourceState::Answered { works, cached },
            );
        };
        let failed = |error: &Error| {
            progress::source(&provider, op::SEARCH, SourceState::Failed(error.clone()));
        };
        if self.options.offline {
            let Some((page, fresh)) = cached else {
                failed(&Error::Offline);
                return Err(EngineError::Provider {
                    provider: provider.clone(),
                    error: Error::Offline,
                });
            };
            let cached = if fresh {
                FromCache::Hit
            } else {
                failed(&Error::Offline);
                FromCache::Stale("offline")
            };
            observe::served(&provider, op::SEARCH, cached, 1);
            answered(&page, true);
            let served = if fresh { Served::Cache } else { Served::Stale };
            return Ok((report(page, None, served), None));
        }
        if let Some((page, true)) = cached {
            observe::served(&provider, op::SEARCH, FromCache::Hit, 1);
            answered(&page, true);
            return Ok((report(page, None, Served::Cache), None));
        }
        // Finished and cached, once sent, even if the caller stops waiting.
        let live = {
            let (engine, entry, sent) = (self.clone(), entry.clone(), sent.clone());
            async move {
                let answer = engine
                    .call_paid(&entry, op::SEARCH, || entry.provider.search(&sent))
                    .await;
                if let Ok(resp) = &answer {
                    engine.remember_search(&entry.provider.id(), &sent, &resp.value);
                }
                answer
            }
        };
        let usage = |answer: &Result<Response<Page>, Error>| answer.as_ref().ok()?.usage;
        let price = entry.provider.search_cost(&sent);
        let answer = progress::numbered(async {
            progress::source(&provider, op::SEARCH, SourceState::Asked);
            let answer = self.finish_paid(entry, live, usage, price).await;
            match &answer {
                Ok(resp) => answered(&resp.value, false),
                Err(error) => failed(error),
            }
            answer
        })
        .await;
        match answer {
            Ok(resp) => Ok((report(resp.value, resp.usage, Served::Live), None)),
            Err(error) => match cached {
                Some((page, _)) => {
                    observe::served(
                        &provider,
                        op::SEARCH,
                        FromCache::Stale(error.kind().as_str()),
                        1,
                    );
                    answered(&page, true);
                    Ok((report(page, None, Served::Stale), Some(error)))
                }
                None => Err(EngineError::Provider {
                    provider: provider.clone(),
                    error,
                }),
            },
        }
    }

    /// The provider named `name`.
    fn named_entry(&self, name: &str) -> Result<&Entry, EngineError> {
        match self
            .entries
            .iter()
            .find(|e| e.provider.id().as_str() == name)
        {
            Some(entry) => Ok(entry),
            None => Err(match self.disabled.iter().find(|p| p.as_str() == name) {
                Some(off) => EngineError::Disabled(off.clone()),
                None => EngineError::UnknownProvider(name.to_owned()),
            }),
        }
    }

    /// The first searching provider (by citation, if asked), in order of
    /// preference, that `can` search: what it says, with it. A provider
    /// that can't say the query (`Unsupported`, `UnsupportedQuery`) passes
    /// to the next; if none can, the first one's reason fails, "and no
    /// other source can". Any other error (a bad query) fails at once.
    fn first_that_can<T>(
        &self,
        citation: bool,
        can: impl Fn(&Entry) -> Result<T, EngineError>,
    ) -> Result<(&Entry, T), EngineError> {
        let mut first: Option<(ProviderId, Refusal)> = None;
        let searching = self
            .searching()
            .into_iter()
            .filter(|e| !citation || e.provider.capabilities().citation_search);
        for entry in searching {
            match can(entry) {
                Ok(t) => return Ok((entry, t)),
                Err(EngineError::Provider {
                    provider,
                    error: Error::UnsupportedQuery(refusal),
                }) => {
                    first.get_or_insert((provider, refusal));
                }
                Err(EngineError::Provider {
                    provider,
                    error: Error::Unsupported(what),
                }) => {
                    first.get_or_insert((provider, what.to_owned().into()));
                }
                Err(e) => return Err(e),
            }
        }
        match first {
            Some((provider, refusal)) => Err(EngineError::Provider {
                provider,
                error: Error::UnsupportedQuery(refusal.and_no_other_source()),
            }),
            None => Err(EngineError::NoCapableProvider(if citation {
                "citation search"
            } else {
                "search"
            })),
        }
    }

    /// What `entry` would be sent for `query`, with the filters it can't
    /// apply (stripped): or why it can't search it. Fields and sorts it
    /// lacks, a tree it can't say, a `since` it can't apply fail; the
    /// request's filters join a tree as more of all of it; newest first
    /// stops at this year (see [`cap_years`]). No calls.
    fn plan_search(
        &self,
        entry: &Entry,
        query: &SearchQuery,
    ) -> Result<(SearchQuery, Vec<Filter>), EngineError> {
        let provider = entry.provider.id();
        let caps = entry.provider.capabilities();
        let failed = |error| EngineError::Provider {
            provider: provider.clone(),
            error,
        };
        if !caps.search {
            return Err(failed(Error::Unsupported("search")));
        }
        if query.mode == SearchMode::Citation && !caps.citation_search {
            return Err(failed(Error::Unsupported("citation search")));
        }
        // Never ignored: a watch would see old works as new.
        check_since(entry, query.since)?;

        let (missing_fields, ignored_filters): (Vec<Filter>, Vec<Filter>) = query
            .filters()
            .into_iter()
            .filter(|f| !caps.search_filters.contains(f))
            .partition(|f| f.is_field());
        if let Some(field) = missing_fields.first() {
            let field = match field {
                Filter::Author => TermField::Author,
                Filter::Title => TermField::Title,
                _ => TermField::Container,
            };
            let refusal = Refusal::field(provider.as_str(), field);
            return Err(failed(Error::UnsupportedQuery(refusal)));
        }
        if query.sort != Sort::Relevance && !caps.sorts.contains(&query.sort) {
            let order = match query.sort {
                Sort::Newest => "newest",
                _ => "most cited",
            };
            let refusal = Refusal::new(
                RefusalReason::Sort(query.sort),
                format!("{provider} can't sort {order} first"),
            );
            return Err(failed(Error::UnsupportedQuery(refusal)));
        }
        let mut sent = query.clone();
        for filter in &ignored_filters {
            match filter {
                Filter::Years => sent.years = None,
                Filter::WorkType => sent.work_type = None,
                Filter::OpenAccess => sent.open_access = None,
                Filter::Place => sent.place = None,
                _ => {}
            }
        }
        // Newest first, records dated ahead (deposits, issues printed early,
        // typos like 2115) would lead: unless the caller says otherwise,
        // newest means up to this year.
        let cap = (sent.sort == Sort::Newest && caps.search_filters.contains(&Filter::Years))
            .then(|| (self.clock)().to_zoned(jiff::tz::TimeZone::UTC).year());
        if let Some(tree) = sent.tree.take() {
            // The request's own filters join the tree, as more of all of it.
            let filters = [
                sent.years.take().map(FilterValue::Years),
                sent.work_type.take().map(FilterValue::WorkType),
                sent.open_access.take().map(FilterValue::OpenAccess),
            ];
            let mut all = vec![tree];
            all.extend(filters.into_iter().flatten().map(QueryNode::Filter));
            match Self::prepare_tree(entry, QueryNode::All(all), cap)? {
                Some(tree) => sent.tree = Some(tree),
                None if sent.extra.is_empty() => return Err(EngineError::NothingToSearch),
                None => {}
            }
        } else if let Some(year) = cap
            && sent.years.is_none_or(|y| y.to.is_none())
        {
            let mut years = sent.years.unwrap_or_default();
            years.to = Some(year);
            sent.years = Some(years);
        }
        Ok((sent, ignored_filters))
    }

    /// A tree as `entry` will search it: normalised, its leaves checked,
    /// capped at `newest_cap` (see [`cap_years`]), and accepted by the
    /// provider. `None` when nothing is left to search by. The one
    /// decision behind both [`search`](Self::search) and
    /// [`search_supports`](Self::search_supports).
    fn prepare_tree(
        entry: &Entry,
        tree: QueryNode,
        newest_cap: Option<i16>,
    ) -> Result<Option<QueryNode>, EngineError> {
        let provider = entry.provider.id();
        if !entry.provider.capabilities().search {
            return Err(EngineError::Provider {
                provider,
                error: Error::Unsupported("search"),
            });
        }
        let Some(tree) = tree.normalised() else {
            return Ok(None);
        };
        tree.validate().map_err(EngineError::InvalidQuery)?;
        let express = |tree: &QueryNode| {
            entry
                .provider
                .express(tree)
                .map_err(|reason| EngineError::Provider {
                    provider: provider.clone(),
                    error: Error::UnsupportedQuery(reason),
                })
        };
        // The tree as asked decides, as `search_supports` (which knows no
        // sort) says: the cap's years beside it mustn't make a none alone
        // searchable where it isn't.
        express(&tree)?;
        let tree = match newest_cap {
            Some(year) => {
                let capped = cap_years(tree, year);
                express(&capped)?;
                capped
            }
            None => tree,
        };
        Ok(Some(tree))
    }

    /// Replaces each relation's identifier with its work's OpenAlex id, the
    /// one id a relation is searched by. Usage of the lookups is returned.
    async fn resolve_relations(
        &self,
        tree: &mut QueryNode,
    ) -> Result<Vec<(ProviderId, Usage)>, EngineError> {
        let mut usage = Vec::new();
        let mut pending = Vec::new();
        relation_ids(tree, &mut pending);
        for id in pending {
            let resolved = self.openalex_work(id, &mut usage).await?;
            *id = resolved;
        }
        Ok(usage)
    }

    /// The OpenAlex work id of the work `id` names: as given, or looked up
    /// (through the cache), and if the record found carries no OpenAlex id,
    /// looked up again by its DOI or PMID.
    pub(crate) async fn openalex_work(
        &self,
        id: &str,
        usage: &mut Vec<(ProviderId, Usage)>,
    ) -> Result<String, EngineError> {
        let unresolved = |reason: String, kind| EngineError::Unresolved {
            id: id.to_owned(),
            reason,
            kind,
            provider: None,
            error: None,
        };
        let work: WorkId = id.parse().map_err(|e: aspero_core::IdError| {
            unresolved(e.to_string(), aspero_core::ErrorKind::InvalidId)
        })?;
        if let WorkId::OpenAlex(w) = &work {
            return Ok(w.to_string());
        }
        let mut asked = vec![work.clone()];
        let mut next = work;
        loop {
            let report = self
                .lookup(std::slice::from_ref(&next), FieldSet::DEFAULT)
                .await;
            for (provider, u) in &report.usage {
                crate::add_usage(usage, provider, *u);
            }
            let result = &report.results[0];
            let Some(record) = &result.record else {
                if let Some(reason) = result.unsupported() {
                    return Err(unresolved(reason, aspero_core::ErrorKind::Unsupported));
                }
                if result.is_not_found() {
                    return Err(unresolved(
                        "no such work found".into(),
                        aspero_core::ErrorKind::NotFound,
                    ));
                }
                let failed = result.attempts.iter().find_map(|a| match &a.outcome {
                    crate::Outcome::Failed(e) => Some((&a.provider, e)),
                    _ => None,
                });
                return Err(match failed {
                    Some((provider, e)) => EngineError::Unresolved {
                        id: id.to_owned(),
                        reason: format!("the lookup failed: {e}"),
                        kind: e.kind(),
                        provider: Some(provider.clone()),
                        error: Some(Box::new(e.clone())),
                    },
                    None => unresolved(
                        "no such work found".into(),
                        aspero_core::ErrorKind::NotFound,
                    ),
                });
            };
            if let Some(w) = record.ids.iter().find_map(|i| match i {
                WorkId::OpenAlex(w) => Some(w),
                _ => None,
            }) {
                return Ok(w.to_string());
            }
            // Found elsewhere (Europe PMC for a PMCID): ask again by an
            // identifier OpenAlex looks up.
            match record
                .ids
                .iter()
                .find(|i| matches!(i.kind(), IdKind::Doi | IdKind::Pmid) && !asked.contains(i))
            {
                Some(other) => {
                    asked.push(other.clone());
                    next = other.clone();
                }
                None => {
                    return Err(unresolved(
                        "OpenAlex has no record of it".into(),
                        aspero_core::ErrorKind::NotFound,
                    ));
                }
            }
        }
    }

    /// A cached page and whether it is still fresh (never, past the
    /// cache).
    pub(crate) fn cached_search(
        &self,
        provider: &ProviderId,
        query: &SearchQuery,
    ) -> Option<(Page, bool)> {
        let entry = self.cache.as_ref()?.get_search(provider, query).ok()??;
        let fresh = self.current(&entry, self.cache_policy.searches);
        Some((entry.value, fresh))
    }

    fn remember_search(&self, provider: &ProviderId, query: &SearchQuery, page: &Page) {
        if let Some(cache) = &self.cache {
            let _ = cache.put_search(provider, query, page, (self.clock)());
        }
    }
}

/// Refuses a `since` that `entry` can't apply, saying why
/// ([`Provider::since_unsupported`]).
fn check_since(entry: &Entry, since: Option<Date>) -> Result<(), EngineError> {
    let caps = entry.provider.capabilities();
    if since.is_some() && !caps.search_filters.contains(&Filter::Since) {
        Err(EngineError::Provider {
            provider: entry.provider.id(),
            error: Error::UnsupportedQuery(entry.provider.since_unsupported()),
        })
    } else {
        Ok(())
    }
}

/// Every relation's identifier in `tree`, to resolve in place.
fn relation_ids<'a>(tree: &'a mut QueryNode, out: &mut Vec<&'a mut String>) {
    match tree {
        QueryNode::All(nodes) | QueryNode::Any(nodes) | QueryNode::None(nodes) => {
            for n in nodes {
                relation_ids(n, out);
            }
        }
        QueryNode::Relation(r) => out.push(&mut r.id),
        _ => {}
    }
}

/// Newest first, a tree searches up to `year` unless its own years say
/// how far: a years filter that always applies (the tree itself, or one of
/// its top-level all) with an upper year leaves the tree as it is; one
/// with only a first year gains `year` as its last; otherwise the tree is
/// joined with AND to "up to `year`". Years under any or none don't count: they
/// don't bound every hit.
pub(crate) fn cap_years(tree: QueryNode, year: i16) -> QueryNode {
    let mut all = match tree {
        QueryNode::All(nodes) => nodes,
        other => vec![other],
    };
    let years = |n: &QueryNode| matches!(n, QueryNode::Filter(FilterValue::Years(_)));
    let bounded = all
        .iter()
        .any(|n| matches!(n, QueryNode::Filter(FilterValue::Years(y)) if y.to.is_some()));
    if !bounded {
        match all.iter_mut().find(|n| years(n)) {
            Some(QueryNode::Filter(FilterValue::Years(y))) => y.to = Some(year),
            _ => all.push(QueryNode::Filter(FilterValue::Years(YearRange {
                from: None,
                to: Some(year),
            }))),
        }
    }
    match all.len() {
        1 => all.pop().expect("one node"),
        _ => QueryNode::All(all),
    }
}

/// A query no source could run, for a reason in English alone.
fn invalid(reason: String) -> EngineError {
    EngineError::InvalidQuery(reason.into())
}

/// `query` as a tree, if its keywords or fields hold a truncated word (or a
/// wildcard inside one, for the tree's check to refuse): text sent as text
/// has its `*` escaped. Keywords in quotes become phrases.
fn truncated_as_tree(query: &SearchQuery) -> Option<SearchQuery> {
    if query.tree.is_some() || query.mode != SearchMode::Keywords || query.place.is_some() {
        return None;
    }
    let fields = [
        (TermField::Title, &query.title),
        (TermField::Author, &query.author),
        (TermField::Container, &query.container),
    ];
    let fields = fields
        .into_iter()
        .filter_map(|(field, value)| Some((field, value.as_deref()?)));
    let special = |text: &str| truncates(text) || wildcard_inside(text).is_some();
    if !special(&query.text) && !fields.clone().any(|(_, value)| special(value)) {
        return None;
    }
    let quoted = query.text.matches('"').count();
    let mut nodes = Vec::new();
    if quoted > 0 && quoted.is_multiple_of(2) {
        for (i, part) in query.text.split('"').enumerate() {
            nodes.push(if i % 2 == 1 {
                QueryNode::phrase(TermField::Keywords, part)
            } else {
                QueryNode::term(TermField::Keywords, part)
            });
        }
    } else {
        nodes.push(QueryNode::term(TermField::Keywords, query.text.as_str()));
    }
    nodes.extend(fields.map(|(field, value)| QueryNode::term(field, value)));
    let mut out = query.clone();
    out.tree = Some(QueryNode::All(nodes));
    out.text.clear();
    (out.title, out.author, out.container) = (None, None, None);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use aspero_core::TermField;

    fn years(from: Option<i16>, to: Option<i16>) -> QueryNode {
        QueryNode::Filter(FilterValue::Years(YearRange { from, to }))
    }

    #[test]
    fn newest_caps_trees_unless_their_years_say_otherwise() {
        let title = QueryNode::term(TermField::Title, "x");
        assert_eq!(
            cap_years(title.clone(), 2026),
            QueryNode::All(vec![title.clone(), years(None, Some(2026))])
        );
        // A first year alone gains this year as its last.
        let from = QueryNode::All(vec![title.clone(), years(Some(2017), None)]);
        assert_eq!(
            cap_years(from, 2026),
            QueryNode::All(vec![title.clone(), years(Some(2017), Some(2026))])
        );
        // An upper year of its own stands, even a later one.
        let to = QueryNode::All(vec![title.clone(), years(None, Some(2030))]);
        assert_eq!(cap_years(to.clone(), 2026), to);
        assert_eq!(
            cap_years(years(None, Some(2030)), 2026),
            years(None, Some(2030))
        );
        // Years under none don't bound every hit.
        let none = QueryNode::None(vec![years(None, Some(2000))]);
        assert_eq!(
            cap_years(none.clone(), 2026),
            QueryNode::All(vec![none, years(None, Some(2026))])
        );
    }
}
