//! aspero in a web page: [`verify`], [`lookup`] and [`search`] as
//! WebAssembly, asking the scholarly APIs straight from the browser, with
//! no server.
//!
//! Each returns what the CLI prints: its JSON (`format: "json"`, the
//! default), or its terminal text with ANSI colour (`format: "text"`),
//! for a terminal on the page such as xterm.js. `options` is a plain
//! object:
//!
//! - `format`: `"json"` or `"text"`;
//! - `openalexKey`: an OpenAlex API key, kept only in the page's memory.
//!   Without one, OpenAlex is turned off and the free sources answer
//!   (Crossref, DataCite, doi.org, Europe PMC, Open Library). With one, no
//!   prepaid credit is ever spent: only the key's daily allowance;
//! - `mailto`: a contact address, sent as Crossref's `mailto` (browsers
//!   don't let a page set the `User-Agent` that carries it natively);
//! - `full`: everything known, as `--full`;
//! - `limit`: results per provider search (`verify`) or per page
//!   (`search`);
//! - `source`: the provider to search (`search`), as `--source`;
//! - `fresh`: ask the sources again, past the page's cache, as `--fresh`.
//!
//! Answers are cached in the page's memory ([`MemoryCache`], up to
//! [`CACHE_BOUND`] bytes, kept until the page is closed or reloaded), so
//! asking again is instant; [`clear_cache`] empties it. There's no SQLite
//! and no PMC free copies. One engine is kept per key and contact address,
//! so pacing holds across calls. Someone is waiting for each answer, so
//! each source gets the engine's interactive patience (a few seconds, one
//! retry), as an app's would, not a batch's.
//!
//! [`set_log`] hands the page each request, retry and call as it happens:
//! the lines `aspero -v` prints.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use aspero_core::SearchQuery;
use aspero_engine::{
    CallOptions, Engine, Extras, InputLookup, MemoryCache, SEARCH_LIMIT, SecretString,
    StandardConfig, Verdict, Verification,
};
use aspero_json::{ClaimInput, InputClaim};
use futures::StreamExt;
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

mod log;
mod text;

/// How long a call waits for paid requests its claims stopped waiting for,
/// as the CLI does before it exits. In a browser they run in place, so
/// none are ever left.
const SETTLE: Duration = Duration::from_secs(10);

/// Hits per search page unless `limit` says otherwise, as the CLI's.
const SEARCH_PAGE: u32 = 10;

/// The page's cache, at most: past it, the least recently used answers go.
pub const CACHE_BOUND: usize = 50_000_000;

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen(start)]
fn start() {
    // Only for its `js` feature: the page's clock.
    use jiff as _;
    console_error_panic_hook::set_once();
    // Fails only if one is set already, and then that one logs.
    let _ = tracing::subscriber::set_global_default(log::Lines::new(to_page));
}

thread_local! {
    /// The page's log callback, if it gave one.
    static LOG: RefCell<Option<js_sys::Function>> = const { RefCell::new(None) };
}

/// Hands each line of the engine's log (the requests, retries and calls
/// `aspero -v` prints) to `callback`, as it happens; `null` to stop.
#[wasm_bindgen(js_name = setLog)]
pub fn set_log(callback: Option<js_sys::Function>) {
    LOG.set(callback);
}

/// A log line to the page's callback, if any; a throwing callback is
/// ignored.
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn to_page(line: &str) {
    LOG.with_borrow(|log| {
        if let Some(callback) = log {
            let _ = callback.call1(&JsValue::NULL, &JsValue::from_str(line));
        }
    });
}

/// What a call returns.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Format {
    #[default]
    Json,
    Text,
}

/// A call's options (see the [crate](crate) docs).
#[derive(Debug, Default, serde::Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Options {
    format: Format,
    openalex_key: Option<String>,
    mailto: Option<String>,
    full: bool,
    limit: Option<u32>,
    source: Option<String>,
    fresh: bool,
}

impl Options {
    /// Read from a JS object; `undefined` or `null` for the defaults.
    fn from_js(options: &JsValue) -> Result<Self, JsError> {
        if options.is_undefined() || options.is_null() {
            return Ok(Options::default());
        }
        let json = js_sys::JSON::stringify(options)
            .map_err(|_| JsError::new("options: not a plain object"))?;
        Self::from_json(&String::from(json)).map_err(|e| JsError::new(&e))
    }

    fn from_json(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|e| format!("options: {e}"))
    }

    /// The key, if one was given.
    fn key(&self) -> Option<&str> {
        self.openalex_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
    }

    fn mailto(&self) -> Option<&str> {
        self.mailto
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty())
    }
}

/// The key and contact address an engine was built with.
type EngineId = (Option<String>, Option<String>);

thread_local! {
    /// The engine for a key and contact address: kept, so its pacing and
    /// health last across calls.
    static ENGINE: RefCell<Option<(EngineId, Engine)>> = const { RefCell::new(None) };

    /// The page's answers, shared by every engine (a new key keeps them).
    static CACHE: Arc<MemoryCache> = Arc::new(MemoryCache::new(CACHE_BOUND));
}

/// The results already given in this page, by what was asked: the same
/// question gets the same answer at once, in either format, until `fresh`
/// or [`clear_cache`]. A check no source could answer (`unverifiable`) is
/// never kept, so asking again tries again.
#[derive(Default)]
struct Results {
    /// By the reference as written and the search limit.
    verified: HashMap<(String, u32), Verification>,
    /// By the identifier as written and `full`.
    looked: HashMap<(String, bool), InputLookup>,
}

/// Results kept of each kind, at most: past it, they're all forgotten
/// (the answer cache below still has their sources' answers).
const RESULTS_KEPT: usize = 2_000;

thread_local! {
    static RESULTS: RefCell<Results> = RefCell::new(Results::default());
}

/// Says in the page's log that `what` was answered from this page's
/// results, with nothing asked.
fn remembered(what: &str) {
    to_page(&format!("remembered (asked earlier in this tab): {what}"));
}

/// Empties the page's cache and the results it has given: the next
/// commands ask the sources again.
#[wasm_bindgen(js_name = clearCache)]
pub fn clear_cache() {
    CACHE.with(|cache| cache.clear());
    RESULTS.set(Results::default());
}

/// The bytes the page's cache holds now (each answer counted as its
/// JSON's length).
#[wasm_bindgen(js_name = cacheSize)]
pub fn cache_size() -> usize {
    CACHE.with(|cache| cache.size())
}

/// The engine for `options`' key and contact address.
fn engine(options: &Options) -> Result<Engine, JsError> {
    let id = (
        options.key().map(str::to_owned),
        options.mailto().map(str::to_owned),
    );
    let patience = |engine: Engine| {
        let mut patience = CallOptions::interactive();
        patience.fresh = options.fresh;
        engine.with_options(patience)
    };
    if let Some(engine) = ENGINE.with_borrow(|kept| {
        kept.as_ref()
            .filter(|(kept, _)| *kept == id)
            .map(|(_, engine)| engine.clone())
    }) {
        return Ok(patience(engine));
    }
    let config = config(options).map_err(|e| JsError::new(&e))?;
    let engine = aspero_engine::standard(config)
        .map_err(|e| JsError::new(&format!("could not set up HTTP client: {e}")))?;
    ENGINE.set(Some((id, engine.clone())));
    Ok(patience(engine))
}

/// The browser's sources: every compiled-in one but PMC's free copies,
/// OpenAlex only with a key, and never prepaid credit.
fn config(options: &Options) -> Result<StandardConfig, String> {
    let key = options.key().map(|k| SecretString::from(k.to_owned()));
    let keyed = key.is_some();
    let mut config = StandardConfig::all(key);
    config.mailto = options.mailto().map(str::to_owned);
    config.cache = Some(CACHE.with(|cache| Arc::clone(cache) as Arc<dyn aspero_engine::Cache>));
    config.pmc = None;
    config.openalex_daily_credit_cap_usd = Some(0.0);
    if !keyed {
        config.disable(&["openalex"]).map_err(|e| e.to_string())?;
    }
    Ok(config)
}

/// Does a citation refer to a real work, with matching details? As
/// `aspero verify`: one citation, or (several lines) one per line.
#[wasm_bindgen]
pub async fn verify(input: String, options: JsValue) -> Result<String, JsError> {
    let options = Options::from_js(&options)?;
    let engine = engine(&options)?;
    Ok(verify_with(&engine, &input, &options).await)
}

async fn verify_with(engine: &Engine, input: &str, options: &Options) -> String {
    let claims = claims(input);
    let (positions, valid) = InputClaim::valid(&claims);
    let mut done: Vec<Option<(Value, String)>> = claims.iter().map(|_| None).collect();
    for (i, claim) in claims.iter().enumerate() {
        if let Err(e) = &claim.claim {
            let item = aspero_json::invalid_claim(claim.echo(), e);
            done[i] = Some((item, text::invalid(&claim.input, e)));
        }
    }
    let limit = options.limit.unwrap_or(SEARCH_LIMIT);
    let show = |claim: &InputClaim, v: &Verification| {
        let item = aspero_json::verification(claim.echo(), v, options.full);
        (item, text::verdict(&claim.input, v))
    };
    // Claims answered before in this page, unless asked fresh, aren't
    // asked again.
    let (mut todo, mut todo_at) = (Vec::new(), Vec::new());
    for (claim, i) in valid.into_iter().zip(positions) {
        let key = (claims[i].input.clone(), limit);
        let kept = if options.fresh {
            None
        } else {
            RESULTS.with_borrow(|r| r.verified.get(&key).cloned())
        };
        if let Some(v) = kept {
            remembered(&claims[i].input);
            done[i] = Some(show(&claims[i], &v));
        } else {
            todo.push(claim);
            todo_at.push(i);
        }
    }
    let mut verified = engine.verify_batch(&todo, limit);
    let mut arrived = Vec::new();
    while let Some(kv) = verified.next().await {
        arrived.push(kv);
    }
    let late = verified.late_notices().await;
    for (k, mut v) in arrived {
        if let Some(l) = late.iter().find(|l| l.index == k) {
            v.take_late_notices(l);
        }
        let i = todo_at[k];
        done[i] = Some(show(&claims[i], &v));
        if v.verdict != Verdict::Unverifiable {
            RESULTS.with_borrow_mut(|r| {
                if r.verified.len() >= RESULTS_KEPT {
                    r.verified.clear();
                }
                r.verified.insert((claims[i].input.clone(), limit), v);
            });
        }
    }
    verified.add_usage(&engine.settle(SETTLE).await);
    let usage = verified.into_usage();
    let (items, texts): (Vec<Value>, Vec<String>) = done.into_iter().flatten().unzip();
    match options.format {
        Format::Json => pretty(&json!({"results": items, "usage": aspero_json::usage(&usage)})),
        Format::Text => text::with_usage(&texts.join("\n"), &usage),
    }
}

/// One claim from a line of text, or one per line from several (blank
/// lines and `#` comments skipped), as the CLI reads them.
fn claims(input: &str) -> Vec<InputClaim> {
    let lines: Vec<&str> = input
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    if let [line] = lines[..] {
        let input = ClaimInput {
            text: Some(line.to_owned()),
            ..ClaimInput::default()
        };
        return vec![InputClaim {
            input: line.to_owned(),
            key: None,
            claim: input.into_claim(),
        }];
    }
    lines.into_iter().map(InputClaim::from_line).collect()
}

/// Works by identifier, as `aspero lookup`: DOIs, arXiv ids, PMIDs,
/// ISBNs, … separated by spaces or lines.
#[wasm_bindgen]
pub async fn lookup(ids: String, options: JsValue) -> Result<String, JsError> {
    let options = Options::from_js(&options)?;
    let engine = engine(&options)?;
    Ok(lookup_with(&engine, &ids, &options).await)
}

async fn lookup_with(engine: &Engine, ids: &str, options: &Options) -> String {
    let inputs: Vec<String> = ids.split_whitespace().map(str::to_owned).collect();
    let mut extras = Extras::default();
    extras.full = options.full;
    // Identifiers looked up before in this page, unless asked fresh, aren't
    // asked again.
    let mut looked: Vec<Option<InputLookup>> = inputs
        .iter()
        .map(|input| {
            let key = (input.clone(), options.full);
            let kept = if options.fresh {
                None
            } else {
                RESULTS.with_borrow(|r| r.looked.get(&key).cloned())
            };
            if kept.is_some() {
                remembered(input);
            }
            kept
        })
        .collect();
    let todo: Vec<String> = inputs
        .iter()
        .zip(&looked)
        .filter(|(_, kept)| kept.is_none())
        .map(|(input, _)| input.clone())
        .collect();
    let mut report = engine.lookup_inputs(&todo, extras).await;
    let mut fresh = std::mem::take(&mut report.items).into_iter();
    for (input, slot) in inputs.iter().zip(&mut looked) {
        if slot.is_none() {
            let lookup = fresh.next().expect("one lookup per input asked");
            RESULTS.with_borrow_mut(|r| {
                if r.looked.len() >= RESULTS_KEPT {
                    r.looked.clear();
                }
                r.looked
                    .insert((input.clone(), options.full), lookup.clone());
            });
            *slot = Some(lookup);
        }
    }
    report.items = looked.into_iter().flatten().collect();
    let items: Vec<Value> = inputs
        .iter()
        .zip(&report.items)
        .map(|(input, lookup)| aspero_json::input_lookup(input, lookup, options.full))
        .collect();
    match options.format {
        Format::Json => {
            pretty(&json!({"results": items, "usage": aspero_json::usage(&report.usage)}))
        }
        Format::Text => {
            let texts: Vec<String> = items
                .iter()
                .zip(&report.items)
                .map(|(item, lookup)| match lookup {
                    InputLookup::Looked(looked) => text::lookup(item, Some(looked)),
                    InputLookup::Invalid(_) => text::lookup(item, None),
                })
                .collect();
            text::with_usage(&texts.join("\n"), &report.usage)
        }
    }
}

/// A keyword search against one provider, as `aspero search`: `source`,
/// or the first that can (Crossref, without an OpenAlex key).
#[wasm_bindgen]
pub async fn search(query: String, options: JsValue) -> Result<String, JsError> {
    let options = Options::from_js(&options)?;
    let engine = engine(&options)?;
    search_with(&engine, query, &options)
        .await
        .map_err(|e| JsError::new(&e))
}

async fn search_with(engine: &Engine, text: String, options: &Options) -> Result<String, String> {
    let mut query = SearchQuery::new(text.clone());
    query.page.limit = options.limit.unwrap_or(SEARCH_PAGE);
    let report = engine
        .search(options.source.as_deref(), &query)
        .await
        .map_err(|e| e.to_string())?;
    let next = report.page.next.as_ref().map(|cursor| {
        let provider = report.provider.as_str();
        let limit = query.page.limit;
        let text = text::shell_quote(&text);
        let cursor = text::shell_quote(&cursor.0);
        format!("aspero search {text} --source {provider} --limit {limit} --cursor {cursor}")
    });
    Ok(match options.format {
        Format::Json => {
            let mut doc = aspero_json::search_page(&report, options.full);
            doc["next_command"] = json!(next);
            if let Some(u) = &report.usage {
                doc["usage"] = json!({ report.provider.to_string(): aspero_json::usage_one(u) });
            }
            pretty(&doc)
        }
        Format::Text => text::search(&report, next.as_deref()),
    })
}

fn pretty(value: &Value) -> String {
    serde_json::to_string_pretty(value).expect("JSON values serialise")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_read_as_the_page_gives_them() {
        let o =
            Options::from_json(r#"{"format": "text", "openalexKey": " ", "limit": 3}"#).unwrap();
        assert_eq!(o.format, Format::Text);
        assert_eq!(o.key(), None);
        assert_eq!(o.limit, Some(3));
        assert!(Options::from_json(r#"{"formt": "text"}"#).is_err());
    }

    #[test]
    fn without_a_key_openalex_is_off_and_pmc_never_asked() {
        let free = config(&Options::default()).unwrap();
        assert!(free.openalex.is_none() && free.pmc.is_none());
        assert_eq!(
            free.disabled,
            [aspero_core::ProviderId::from_static("openalex")]
        );
        let keyed = Options::from_json(r#"{"openalexKey": "k"}"#).unwrap();
        let keyed = config(&keyed).unwrap();
        assert!(keyed.openalex.is_some() && keyed.disabled.is_empty());
        assert_eq!(keyed.openalex_daily_credit_cap_usd, Some(0.0));
    }

    #[test]
    fn every_engine_shares_the_page_cache() {
        let free = config(&Options::default()).unwrap().cache.unwrap();
        let keyed = Options::from_json(r#"{"openalexKey": "k", "fresh": true}"#).unwrap();
        assert!(keyed.fresh);
        let keyed = config(&keyed).unwrap().cache.unwrap();
        assert!(Arc::ptr_eq(&free, &keyed));
    }

    #[test]
    fn one_line_is_one_claim_and_lines_are_one_each() {
        let one = claims("  LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015.  ");
        assert_eq!(one.len(), 1);
        assert_eq!(
            one[0].input,
            "LeCun Y, Bengio Y, Hinton G. Deep learning. Nature. 2015."
        );
        let many = claims("doi:10.1038/nature14539\n\n# skipped\narXiv:1706.03762\n");
        let inputs: Vec<&str> = many.iter().map(|c| c.input.as_str()).collect();
        assert_eq!(inputs, ["doi:10.1038/nature14539", "arXiv:1706.03762"]);
    }
}
