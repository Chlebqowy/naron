//! Terms of Service metadata and AI accuracy/safety notices for agent CLIs and direct APIs.
//!
//! Naron does not bundle proprietary binaries or proxy accounts; every CLI and direct API key
//! is governed by its respective provider's Terms of Service.

use naron_proto::Backend;
use naron_proto::direct_api::ApiProvider;

pub const AI_WARNING_TITLE: &str = "AI accuracy & safety notice";
pub const AI_WARNING_BODY: &str = "AI models can make mistakes, produce inaccurate or outdated information, generate broken or unsafe code and commands, or favor certain recommendations due to conflicts of interest rather than merit. Always review AI responses before acting on them, and do not rely on them for medical, legal, financial, or safety-critical decisions.";
pub const AI_CHAT_DISCLAIMER: &str = "AI can make mistakes and may favor options due to conflicts of interest rather than merit. Verify important information and code.";

/// The same notice on one line, for compact windows.
pub const AI_CHAT_DISCLAIMER_SHORT: &str = "AI can make mistakes and have conflicts of interest. Verify its work.";

pub const AUTO_MODE_TOS_KEY: &str = "mode:auto";
pub const AUTO_MODE_TITLE: &str = "Enable Auto mode (bypass approvals)?";
pub const AUTO_MODE_SUBTITLE: &str = "Unattended tool & shell execution warning";
pub const AUTO_MODE_POINTS: &[&str] = &[
    "Auto mode automatically approves file edits, shell commands, and tool calls without asking you first.",
    "AI agents can misunderstand instructions and run destructive commands, overwrite files, or expose local data.",
    "You can switch back to manual, accept-edits, or plan mode at any time from the composer pill.",
];

/// What the user is consenting to before installing a CLI agent or enabling a direct API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TosSubject {
    Cli(Backend),
    Api(ApiProvider),
}

/// What should happen immediately after the user agrees to the Terms of Service.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TosAction {
    InstallCli { backend: Backend, update: bool },
    /// Saves `NaronApp::api_draft` as the provider's settings; `open_chat` ends first-time setup there.
    EnableApi { provider: ApiProvider, open_chat: bool },
    ReviewOnly,
}

impl TosSubject {
    /// Stable key stored in `Settings::accepted_tos`.
    pub fn key(self) -> &'static str {
        match self {
            Self::Cli(Backend::Agy) => "cli:agy",
            Self::Cli(Backend::Claude) => "cli:claude",
            Self::Cli(Backend::Codex) => "cli:codex",
            Self::Cli(Backend::Kimi) => "cli:kimi",
            Self::Cli(Backend::Local) => "cli:local",
            Self::Api(ApiProvider::Gemini) => "api:gemini",
            Self::Api(ApiProvider::Anthropic) => "api:anthropic",
            Self::Api(ApiProvider::OpenAi) => "api:openai",
            Self::Api(ApiProvider::Kimi) => "api:kimi",
            Self::Api(ApiProvider::Custom) => "api:custom",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Cli(Backend::Agy) => "Antigravity CLI (Google)",
            Self::Cli(Backend::Claude) => "Claude Code (Anthropic)",
            Self::Cli(Backend::Codex) => "OpenAI Codex CLI",
            Self::Cli(Backend::Kimi) => "Kimi Code CLI (Moonshot AI)",
            Self::Cli(Backend::Local) => "Local LLM",
            Self::Api(ApiProvider::Gemini) => "Google Gemini API",
            Self::Api(ApiProvider::Anthropic) => "Anthropic API",
            Self::Api(ApiProvider::OpenAi) => "OpenAI API",
            Self::Api(ApiProvider::Kimi) => "Moonshot Kimi API",
            Self::Api(ApiProvider::Custom) => "Custom OpenAI-Compatible API",
        }
    }

    pub fn vendor(self) -> &'static str {
        match self {
            Self::Cli(Backend::Agy) | Self::Api(ApiProvider::Gemini) => "Google",
            Self::Cli(Backend::Claude) | Self::Api(ApiProvider::Anthropic) => "Anthropic",
            Self::Cli(Backend::Codex) | Self::Api(ApiProvider::OpenAi) => "OpenAI",
            Self::Cli(Backend::Kimi) | Self::Api(ApiProvider::Kimi) => "Moonshot AI",
            Self::Cli(Backend::Local) | Self::Api(ApiProvider::Custom) => "Third-party provider",
        }
    }

    pub fn tos_url(self) -> Option<&'static str> {
        match self {
            Self::Cli(Backend::Agy) => Some("https://antigravity.google/terms"),
            Self::Cli(Backend::Claude) => Some("https://www.anthropic.com/legal/consumer-terms"),
            Self::Cli(Backend::Codex) => Some("https://openai.com/policies/terms-of-use/"),
            Self::Cli(Backend::Local) => None,
            Self::Api(ApiProvider::Gemini) => Some("https://ai.google.dev/gemini-api/terms"),
            Self::Api(ApiProvider::Anthropic) => {
                Some("https://www.anthropic.com/legal/commercial-terms")
            }
            Self::Api(ApiProvider::OpenAi) => Some("https://openai.com/policies/business-terms/"),
            Self::Cli(Backend::Kimi) | Self::Api(ApiProvider::Kimi) => {
                Some("https://platform.moonshot.ai/docs/legal/terms")
            }
            Self::Api(ApiProvider::Custom) => None,
        }
    }

    pub fn tos_label(self) -> &'static str {
        match self {
            Self::Cli(Backend::Agy) => "Open Google Antigravity Terms",
            Self::Cli(Backend::Claude) => "Open Anthropic Terms of Service",
            Self::Cli(Backend::Codex) => "Open OpenAI Terms of Use",
            Self::Cli(Backend::Local) => "",
            Self::Api(ApiProvider::Gemini) => "Open Gemini API Terms",
            Self::Api(ApiProvider::Anthropic) => "Open Anthropic Commercial Terms",
            Self::Api(ApiProvider::OpenAi) => "Open OpenAI API Terms",
            Self::Cli(Backend::Kimi) | Self::Api(ApiProvider::Kimi) => "Open Moonshot Terms of Service",
            Self::Api(ApiProvider::Custom) => "",
        }
    }

    pub fn summary_points(self) -> &'static [&'static str] {
        match self {
            Self::Cli(Backend::Agy) => &[
                "Installs Google's official Antigravity CLI locally on your device.",
                "Your usage and account are governed by the Google Terms of Service and Antigravity Additional Terms.",
                "Naron is an independent open-source client and is not affiliated with Google.",
            ],
            Self::Cli(Backend::Claude) => &[
                "Installs Anthropic's official Claude Code CLI locally on your device without modifying the binary.",
                "Your usage and subscription are governed by Anthropic's Terms of Service and Usage Policy.",
                "Naron is an independent open-source client and is not affiliated with Anthropic.",
            ],
            Self::Cli(Backend::Codex) => &[
                "Installs OpenAI's official Codex CLI locally on your device.",
                "Your usage and account are governed by OpenAI's Terms of Use and Usage Policies.",
                "Naron is an independent open-source client and is not affiliated with OpenAI.",
            ],
            Self::Cli(Backend::Local) => &[
                "Connects to a local model runtime you manage on your own hardware.",
                "You are responsible for the licences and terms of any models you run.",
            ],
            Self::Api(ApiProvider::Gemini) => &[
                "Sends chat messages directly from Naron to Google's Gemini API using your own API key.",
                "Your API key is stored locally on this device and never sent to Naron or a bridge.",
                "API usage and billing are governed by the Gemini API Additional Terms of Service.",
            ],
            Self::Api(ApiProvider::Anthropic) => &[
                "Sends chat messages directly from Naron to Anthropic's Messages API using your own API key.",
                "Your API key is stored locally on this device and never sent to Naron or a bridge.",
                "API usage and billing are governed by Anthropic's Commercial Terms of Service.",
            ],
            Self::Api(ApiProvider::OpenAi) => &[
                "Sends chat messages directly from Naron to OpenAI's API using your own API key.",
                "Your API key is stored locally on this device and never sent to Naron or a bridge.",
                "API usage and billing are governed by OpenAI's Business / API Terms.",
            ],
            Self::Cli(Backend::Kimi) => &[
                "Installs Moonshot AI's official Kimi Code CLI locally on your device.",
                "Your Kimi membership usage follows Moonshot AI's Terms of Service and refreshes monthly.",
                "Naron is an independent open-source client and is not affiliated with Moonshot AI.",
            ],
            Self::Api(ApiProvider::Kimi) => &[
                "Sends chat messages directly from Naron to Moonshot AI's OpenAI-compatible API using your own API key.",
                "Your API key is stored locally on this device and never sent to Naron or a bridge.",
                "API usage and billing are governed by Moonshot AI's Terms of Service.",
            ],
            Self::Api(ApiProvider::Custom) => &[
                "Sends chat messages directly from Naron to the OpenAI-compatible endpoint you configure.",
                "Your API key is stored locally on this device. Remote endpoints must use HTTPS.",
                "You are responsible for complying with your chosen provider's Terms of Service and privacy policy.",
            ],
        }
    }
}
