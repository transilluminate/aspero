//! Prompts the embedding app provides (#317): workflows an agent's client
//! shows as commands (which tools, in what order, where to stop for the
//! person), listed by scope like the app's tools and got by name with
//! their arguments.

use std::collections::BTreeMap;
use std::time::Duration;

use rmcp::ErrorData;
use rmcp::model::{GetPromptResult, Prompt, PromptArgument, PromptMessage, Role};
use serde_json::{Map, Value};

use super::StartError;
use super::host::{Host, HostError};
use crate::{Caller, scope};

/// A prompt the app serves, as it declares it.
#[derive(Debug, Clone, PartialEq)]
pub struct HostPrompt {
    /// Unique among the app's prompts. Prompts are a namespace of their
    /// own, apart from tools; aspero has none of its own yet, and if it
    /// adds some, an app prompt named like one fails as a tool named like
    /// an engine tool does.
    pub name: String,
    pub title: String,
    pub description: String,
    /// In the order a client asks for them; names unique.
    pub arguments: Vec<HostPromptArgument>,
    /// What a key needs to list and get it, as a [`HostTool`]'s
    /// ([`scope::check_host`]): exactly this scope, none implying another.
    ///
    /// [`HostTool`]: super::HostTool
    pub scope: String,
}

/// One of a prompt's arguments: a string the client asks the person for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostPromptArgument {
    pub name: String,
    pub description: String,
    /// Checked before the app is asked: a get without it is refused.
    pub required: bool,
}

/// Who says a prompt's message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptRole {
    User,
    Assistant,
}

/// One message of a prompt as the app words it: plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostPromptMessage {
    pub role: PromptRole,
    pub text: String,
}

/// The most a prompt's messages may be together, in bytes of UTF-8: a
/// workflow runs to several thousand characters, so this is generous.
/// Longer, and the get fails saying so: a prompt is never cut short.
pub const MAX_PROMPT_BYTES: usize = 65_536;

/// A host prompt, checked and ready to list.
#[derive(Debug, Clone)]
pub(crate) struct ListedPrompt {
    pub scope: String,
    pub prompt: Prompt,
    /// Its arguments' names, in order, and whether each is required.
    pub arguments: Vec<(String, bool)>,
}

/// The host's prompts, checked: names unique, arguments' names unique and
/// not blank, scopes valid ([`scope::check_host`]).
pub(crate) fn prompt_catalog(host: &dyn Host) -> Result<Vec<ListedPrompt>, StartError> {
    let mut listed: Vec<ListedPrompt> = Vec::new();
    for spec in host.prompts() {
        let name = spec.name.trim();
        if name.is_empty() {
            return Err(StartError::Setup("a host prompt has no name".into()));
        }
        if listed.iter().any(|l| l.prompt.name == name) {
            return Err(StartError::PromptNameClash { name: name.into() });
        }
        if let Err(problem) = scope::check_host(&spec.scope) {
            return Err(StartError::Setup(format!(
                "host prompt {name:?}: its scope {:?} {problem}",
                spec.scope
            )));
        }
        let mut arguments: Vec<(String, bool)> = Vec::new();
        let mut listed_arguments = Vec::new();
        for a in &spec.arguments {
            let arg = a.name.trim();
            if arg.is_empty() {
                return Err(StartError::Setup(format!(
                    "host prompt {name:?}: an argument has no name"
                )));
            }
            if arguments.iter().any(|(n, _)| n == arg) {
                return Err(StartError::Setup(format!(
                    "host prompt {name:?}: two arguments are named {arg:?}"
                )));
            }
            arguments.push((arg.to_owned(), a.required));
            let mut argument = PromptArgument::new(arg).with_required(a.required);
            if !a.description.is_empty() {
                argument = argument.with_description(a.description.clone());
            }
            listed_arguments.push(argument);
        }
        let description = (!spec.description.is_empty()).then(|| spec.description.clone());
        let mut prompt = Prompt::new(
            name,
            description,
            (!listed_arguments.is_empty()).then_some(listed_arguments),
        );
        if !spec.title.is_empty() {
            prompt = prompt.with_title(spec.title.clone());
        }
        listed.push(ListedPrompt {
            scope: spec.scope.clone(),
            prompt,
            arguments,
        });
    }
    Ok(listed)
}

/// `prompts/get` for `caller`, whose key holds `scopes`: checked here
/// (the name, the key's scope, the arguments) before the host is asked,
/// then the host's answer within `timeout` and [`MAX_PROMPT_BYTES`].
/// Errors are the protocol's: `invalid_params` for the caller's doing,
/// `internal_error` for the app's.
pub(crate) async fn get(
    host: Option<&dyn Host>,
    catalog: &[ListedPrompt],
    name: &str,
    arguments: Option<Map<String, Value>>,
    caller: Caller,
    timeout: Duration,
) -> Result<GetPromptResult, ErrorData> {
    let invalid = |message: String| ErrorData::invalid_params(message, None);
    let (Some(host), Some(listed)) = (host, catalog.iter().find(|l| l.prompt.name == name)) else {
        return Err(invalid(format!("no prompt named {name:?}")));
    };
    if !caller.scopes.contains(&listed.scope) {
        return Err(invalid(format!(
            "this key may not use the prompt {name}: it needs the scope `{}`. Ask the user \
             to grant it in the app's settings",
            listed.scope
        )));
    }
    let mut given = BTreeMap::new();
    for (arg, value) in arguments.unwrap_or_default() {
        if !listed.arguments.iter().any(|(n, _)| *n == arg) {
            return Err(invalid(format!(
                "the prompt {name} takes no argument `{arg}`"
            )));
        }
        match value {
            Value::String(s) => {
                given.insert(arg, s);
            }
            _ => {
                return Err(invalid(format!(
                    "the prompt {name}'s argument `{arg}` must be a string"
                )));
            }
        }
    }
    let missing: Vec<String> = listed
        .arguments
        .iter()
        .filter(|(n, required)| *required && !given.contains_key(n))
        .map(|(n, _)| format!("`{n}`"))
        .collect();
    if !missing.is_empty() {
        return Err(invalid(format!(
            "the prompt {name} needs {}",
            missing.join(", ")
        )));
    }
    let answer = tokio::time::timeout(timeout, host.prompt(name.into(), given, caller)).await;
    let messages = match answer {
        Err(_) => {
            return Err(ErrorData::internal_error(
                format!(
                    "the app didn't give the prompt {name} within {} s",
                    timeout.as_secs_f64()
                ),
                None,
            ));
        }
        Ok(Err(e)) => return Err(host_error(name, &e)),
        Ok(Ok(messages)) => messages,
    };
    if messages.is_empty() {
        return Err(ErrorData::internal_error(
            format!("the app gave the prompt {name} with no messages"),
            None,
        ));
    }
    let bytes: usize = messages.iter().map(|m| m.text.len()).sum();
    if bytes > MAX_PROMPT_BYTES {
        return Err(ErrorData::internal_error(
            format!(
                "the app's prompt {name} is {bytes} bytes, over the {MAX_PROMPT_BYTES} \
                 allowed: the app must shorten it"
            ),
            None,
        ));
    }
    let messages = messages
        .into_iter()
        .map(|m| {
            let role = match m.role {
                PromptRole::User => Role::User,
                PromptRole::Assistant => Role::Assistant,
            };
            PromptMessage::new_text(role, m.text)
        })
        .collect();
    let mut result = GetPromptResult::new(messages);
    result.description.clone_from(&listed.prompt.description);
    Ok(result)
}

/// The app's error as the protocol's: its arguments or name are the
/// caller's doing, the rest the app's.
fn host_error(name: &str, e: &HostError) -> ErrorData {
    let message = match e.message().trim() {
        "" => format!("the prompt {name}: {}", e.kind().replace('_', " ")),
        m => m.to_owned(),
    };
    match e {
        HostError::InvalidArguments(_) | HostError::NotFound(_) => {
            ErrorData::invalid_params(message, None)
        }
        HostError::Refused(_) | HostError::Failed(_) => ErrorData::internal_error(message, None),
    }
}

/// The prompts a key holding `scopes` may list.
pub(crate) fn listed_for(catalog: &[ListedPrompt], scopes: &[String]) -> Vec<Prompt> {
    catalog
        .iter()
        .filter(|l| scopes.contains(&l.scope))
        .map(|l| l.prompt.clone())
        .collect()
}
