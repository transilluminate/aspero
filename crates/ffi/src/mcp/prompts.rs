//! The app's prompts (#317): workflows an agent's client shows as
//! commands, served like the app's tools. See `aspero_mcp::http`'s
//! `HostPrompt`.

use aspero_mcp::http;

/// A prompt the app serves: a workflow (which tools, in what order, where
/// to stop for the person) a client shows as a command.
#[derive(Debug, Clone, uniffi::Record)]
pub struct HostPrompt {
    /// Unique among the app's prompts. Prompts are a namespace of their
    /// own: a prompt may share a tool's name.
    pub name: String,
    pub title: String,
    pub description: String,
    /// What the client asks the person for, in order; names unique.
    #[uniffi(default = [])]
    pub arguments: Vec<HostPromptArgument>,
    /// What a key needs to list and get it, by the rules of `HostTool`'s
    /// `scope`.
    pub scope: String,
}

/// One of a prompt's arguments: a string the client asks the person for.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HostPromptArgument {
    pub name: String,
    #[uniffi(default = "")]
    pub description: String,
    /// A get without it is refused before the app is asked.
    #[uniffi(default = false)]
    pub required: bool,
}

/// Who says a prompt's message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum HostPromptRole {
    User,
    Assistant,
}

/// One message of a prompt: plain text.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct HostPromptMessage {
    pub role: HostPromptRole,
    pub text: String,
}

impl From<HostPrompt> for http::HostPrompt {
    fn from(p: HostPrompt) -> Self {
        http::HostPrompt {
            name: p.name,
            title: p.title,
            description: p.description,
            arguments: p
                .arguments
                .into_iter()
                .map(|a| http::HostPromptArgument {
                    name: a.name,
                    description: a.description,
                    required: a.required,
                })
                .collect(),
            scope: p.scope,
        }
    }
}

impl From<HostPromptMessage> for http::HostPromptMessage {
    fn from(m: HostPromptMessage) -> Self {
        http::HostPromptMessage {
            role: match m.role {
                HostPromptRole::User => http::PromptRole::User,
                HostPromptRole::Assistant => http::PromptRole::Assistant,
            },
            text: m.text,
        }
    }
}
