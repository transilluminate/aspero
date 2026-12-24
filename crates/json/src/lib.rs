//! aspero's JSON contract: the shapes agents and apps read, shared by the
//! CLI and any other front end so they can't drift. [`graph`] has citation
//! links: references pages and analyses of a set.
//!
//! Fields are omitted when unknown rather than `null`; the lean default set
//! is enough to identify and cite, and `full` adds everything known. Every
//! result echoes what it answers (`input`, a claim's key as `claim_key`),
//! so results can arrive in any order.

pub mod check;
mod claim;
pub mod graph;
mod lookup;
mod query;
mod scan;
mod verify;
mod work;

pub use claim::{ClaimInput, InputClaim};
pub use lookup::{Status, input as input_lookup};
pub use query::{QueryTree, parse_query};
pub use scan::mention;
pub use verify::{invalid_claim, verification};
pub use work::{candidate, hit, search_page, set_abstract, usage, usage_one, work};

use serde_json::Value;

/// Sets `item`'s `errors` (in English) and `error_kinds` to `failures`',
/// when there are any.
pub fn set_errors(item: &mut Value, failures: &[aspero_engine::EngineError]) {
    if failures.is_empty() {
        return;
    }
    let errors: Vec<String> = failures.iter().map(ToString::to_string).collect();
    item["errors"] = serde_json::json!(errors);
    let kinds: Vec<&str> = failures.iter().map(|e| e.kind().as_str()).collect();
    item["error_kinds"] = serde_json::json!(kinds);
}

/// `base` with `extra`'s fields added (both JSON objects).
pub fn merged(mut base: Value, extra: Value) -> Value {
    if let (Value::Object(b), Value::Object(e)) = (&mut base, extra) {
        b.extend(e);
    }
    base
}
