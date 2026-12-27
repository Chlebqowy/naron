//! Settings that survive restarts: bridge targets (Phone, PC, added peers with their tokens),
//! the active target, agent, effects and agent colours. Same meaning as the web app's
//! localStorage keys (`web/src/App.tsx` `loadTargets`), stored as `settings.json` in
//! [`crate::platform::data_dir`]. Loading is lenient: anything missing or broken falls back to
//! the defaults, and the built-in Phone and PC targets always exist.

use crate::Effects;
use crate::backdrop::{Agent, Link};
pub use crate::chat_fold::FilesFoldMode;
use crate::chat_subagents::SubagentVisibility;
pub use crate::look::{CornerStyle, LookPrefs};
use naron_proto::direct_api::ApiProvider;
use naron_proto::{Backend, Target};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TargetKind {
    Phone,
    Pc,
}

/// One bridge Naron can connect to. `url` is `http://host:port` like the web app's
/// (`ws://` is accepted too).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BridgeTarget {
    pub id: String,
    pub kind: TargetKind,
    pub label: String,
    pub url: String,
    #[serde(default)]
    pub hide_url: bool,
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub fingerprint: Option<String>,
    #[serde(default)]
    pub deck_paired: bool,
    #[serde(default)]
    pub default_workspace: String,
}

pub const PHONE_ID: &str = "phone";
pub const PC_ID: &str = "pc";
const TERMUX_HOME: &str = "/data/data/com.termux/files/home";

impl BridgeTarget {
    /// The built-in PC entry before anyone set it up: its address is only an example.
    pub fn is_placeholder(&self) -> bool {
        let example = Self::pc();
        self.kind == TargetKind::Pc && self.url == example.url && self.token.trim().is_empty() && self.fingerprint.is_none()
    }

    pub fn phone() -> Self {
        Self {
            id: PHONE_ID.into(),
            kind: TargetKind::Phone,
            label: "Phone".into(),
            url: format!("http://127.0.0.1:{}", crate::platform::local_port()),
            hide_url: false,
            deck_paired: false,
            fingerprint: None,
            token: String::new(),
            default_workspace: TERMUX_HOME.into(),
        }
    }

    pub fn pc() -> Self {
        Self {
            id: PC_ID.into(),
            kind: TargetKind::Pc,
            label: "PC".into(),
            url: "https://192.168.1.100:8787".into(),
            hide_url: false,
            deck_paired: false,
            fingerprint: None,
            token: String::new(),
            default_workspace: String::new(),
        }
    }

    /// Phone and PC are built in: they can be edited but not removed or renamed.
    pub fn is_builtin(&self) -> bool {
        self.id == PHONE_ID || self.id == PC_ID
    }

    pub fn is_localhost(&self) -> bool {
        let rest = self.url.trim().split_once("://").map_or(self.url.trim(), |(_, r)| r);
        let host = rest.split(['/', '?']).next().unwrap_or("");
        let host = host.rsplit_once(':').filter(|(h, _)| !h.ends_with(':') && *h != "[").map_or(host, |(h, _)| h);
        matches!(host, "127.0.0.1" | "localhost" | "[::1]")
    }

    /// The Termux bridge on this phone: the only one Naron can start itself.
    pub fn is_this_phone(&self) -> bool {
        self.id == PHONE_ID && self.is_localhost()
    }

    /// Colour shift for this target (`linkMode` in the web app).
    pub fn link(&self) -> Link {
        match self.kind {
            TargetKind::Phone if self.is_this_phone() => Link::Phone,
            TargetKind::Phone => Link::PeerPhone,
            TargetKind::Pc => Link::Pc,
        }
    }

    /// What [`naron_proto::BridgeClient`] connects to: `http(s)://` becomes `ws(s)://`, a bare
    /// `host:port` gets `ws://`.
    pub fn ws_target(&self) -> Target {
        let url = self.url.trim().trim_end_matches('/');
        let ws = if let Some(rest) = strip_prefix_ci(url, "http://") {
            format!("ws://{rest}")
        } else if let Some(rest) = strip_prefix_ci(url, "https://") {
            format!("wss://{rest}")
        } else if url.contains("://") {
            url.to_owned()
        } else {
            format!("ws://{url}")
        };
        let token = self.token.trim();
        Target { base_url: ws, token: (!token.is_empty()).then(|| token.to_owned()), fingerprint: self.fingerprint.clone() }
    }

    /// Encodes this target in the `orbit://pair?...` format so another device can pair
    /// by scanning the QR code or pasting the link (PLAN Z3).
    pub fn pairing_link(&self) -> String {
        let mut qs = format!("url={}", percent_encode(self.url.trim()));
        let tok = self.token.trim();
        if !self.deck_paired && !self.is_localhost() && !tok.is_empty() {
            qs.push_str(&format!("&token={}", percent_encode(tok)));
        }
        if let Some(pin) = &self.fingerprint {
            qs.push_str(&format!("&fingerprint={}", percent_encode(pin)));
        }
        let kind = match self.kind {
            TargetKind::Phone => "phone",
            TargetKind::Pc => "pc",
        };
        qs.push_str(&format!("&kind={kind}"));
        let label = self.label.trim();
        if !label.is_empty() {
            qs.push_str(&format!("&label={}", percent_encode(label)));
        }
        format!("orbit://pair?{qs}")
    }
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let (head, tail) = s.split_at_checked(prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then_some(tail)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum LauncherIcon {
    #[default]
    Claude,
    Agy,
    Codex,
    Kimi,
    Local,
    /// Naron Testing's own; Naron doesn't offer it.
    Testing,
}

impl LauncherIcon {
    const ALL: [LauncherIcon; 6] = [
        LauncherIcon::Testing,
        LauncherIcon::Claude,
        LauncherIcon::Agy,
        LauncherIcon::Codex,
        LauncherIcon::Kimi,
        LauncherIcon::Local,
    ];

    /// The ones this app can be shown with.
    pub fn offered() -> impl Iterator<Item = Self> {
        Self::ALL.into_iter().filter(|icon| *icon != Self::Testing || crate::platform::is_testing())
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|icon| icon.id() == id)
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Agy => "agy",
            Self::Codex => "codex",
            Self::Kimi => "kimi",
            Self::Local => "local",
            Self::Testing => "testing",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Testing => "Testing",
            Self::Claude => "Claude",
            Self::Agy => "agy",
            Self::Codex => "Codex",
            Self::Kimi => "Kimi",
            Self::Local => "Local",
        }
    }

    /// The agent it is coloured for.
    pub fn backend(self) -> Option<Backend> {
        Some(match self {
            Self::Claude => Backend::Claude,
            Self::Agy => Backend::Agy,
            Self::Codex => Backend::Codex,
            Self::Kimi => Backend::Kimi,
            Self::Local => Backend::Local,
            Self::Testing => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ThemeMode {
    #[default]
    Dark,
    BlackHole,
    Light,
    LightColor,
    Slate,
    Laptop,
    Custom,
}

impl ThemeMode {
    pub const ALL: [ThemeMode; 6] = [
        ThemeMode::Dark,
        ThemeMode::BlackHole,
        ThemeMode::Light,
        ThemeMode::LightColor,
        ThemeMode::Slate,
        ThemeMode::Laptop,
    ];

    pub fn id(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::BlackHole => "black-hole",
            ThemeMode::Light => "light",
            ThemeMode::LightColor => "light-color",
            ThemeMode::Slate => "slate",
            ThemeMode::Laptop => "laptop",
            ThemeMode::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ThemeMode::Dark => "Naron (Dark)",
            ThemeMode::BlackHole => "Black Hole",
            ThemeMode::Light => "Starlight (Light)",
            ThemeMode::LightColor => "Aurora Light",
            ThemeMode::Slate => "Slate (Dark Gray)",
            ThemeMode::Laptop => "Laptop",
            ThemeMode::Custom => "Custom",
        }
    }

    pub fn is_light(self) -> bool {
        matches!(self, ThemeMode::Light | ThemeMode::LightColor | ThemeMode::Laptop)
    }

    /// Base agent palette used when "Agent colours" is off (user: "for aurora the default is local").
    pub fn base_agent(self) -> Agent {
        match self {
            ThemeMode::LightColor => Agent::Local,
            _ => Agent::Agy,
        }
    }

    pub fn next(self) -> Self {
        let i = Self::ALL.iter().position(|t| *t == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FontMode {
    #[default]
    #[serde(alias = "orbit", alias = "naron")]
    Default,
    Geometric,
    Mono,
    System,
}

impl FontMode {
    pub const ALL: [Self; 4] = [Self::Default, Self::Geometric, Self::Mono, Self::System];

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Naron",
            Self::Geometric => "Geometric",
            Self::Mono => "Mono",
            Self::System => "System",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Default => "Body: Inter · Headings: Space Grotesk · Code: JetBrains Mono",
            Self::Geometric => "Body & Headings: Space Grotesk · Code: JetBrains Mono",
            Self::Mono => "Body, Headings & Code: JetBrains Mono",
            Self::System => "Body & Headings: OS UI font · Code: JetBrains Mono",
        }
    }
}

/// One agent's own colours in the Custom theme, `#rrggbb` in `fx::TOKENS` order (agent-1..3,
/// agent-ink, fill-1..3, bg-1..3). An empty entry keeps the theme's default.
pub type AgentScheme = [String; 10];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomTheme {
    pub id: String,
    pub name: String,
    pub base: ThemeMode,
    pub look: LookPrefs,
    pub palette: CustomPalette,
    pub follow_agent: bool,
    pub font: FontMode,
    pub effects: String,
}

impl Default for CustomTheme {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: "Custom theme".into(),
            base: ThemeMode::Custom,
            look: LookPrefs::default(),
            palette: CustomPalette::default(),
            follow_agent: true,
            font: FontMode::Default,
            effects: "full".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomPalette {
    pub bg: String,
    pub surface: String,
    pub accent: String,
    pub text: String,
    pub agy: AgentScheme,
    pub claude: AgentScheme,
    pub codex: AgentScheme,
    pub kimi: AgentScheme,
    pub local: AgentScheme,
}

impl CustomPalette {
    pub fn scheme(&self, agent: Agent) -> &AgentScheme {
        match agent {
            Agent::Agy => &self.agy,
            Agent::Claude => &self.claude,
            Agent::Codex => &self.codex,
            Agent::Kimi => &self.kimi,
            Agent::Local => &self.local,
        }
    }

    pub fn scheme_mut(&mut self, agent: Agent) -> &mut AgentScheme {
        match agent {
            Agent::Agy => &mut self.agy,
            Agent::Claude => &mut self.claude,
            Agent::Codex => &mut self.codex,
            Agent::Kimi => &mut self.kimi,
            Agent::Local => &mut self.local,
        }
    }
}

impl Default for CustomPalette {
    fn default() -> Self {
        Self {
            bg: "#32303c".into(),
            surface: "#423f50".into(),
            accent: "#a855f7".into(),
            text: "#f3effa".into(),
            agy: Default::default(),
            claude: Default::default(),
            codex: Default::default(),
            kimi: Default::default(),
            local: Default::default(),
        }
    }
}

/// One model discovered via a provider's `/models` endpoint.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CachedModel {
    pub id: String,
    pub name: String,
}

/// Configuration for one direct HTTPS API provider (no bridge or CLI needed).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DirectApiEntry {
    pub enabled: bool,
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub cached_models: Vec<CachedModel>,
}

impl DirectApiEntry {
    pub fn effective_model(&self, provider: ApiProvider) -> String {
        let m = self.model.trim();
        if m.is_empty() { provider.default_model().to_owned() } else { m.to_owned() }
    }

    pub fn effective_base_url(&self, provider: ApiProvider) -> String {
        let u = self.base_url.trim();
        if u.is_empty() { provider.default_base_url().to_owned() } else { u.to_owned() }
    }

    /// Ready to send requests without a bridge.
    pub fn is_ready(&self, provider: ApiProvider) -> bool {
        if !self.enabled {
            return false;
        }
        match provider {
            ApiProvider::Custom => {
                !self.base_url.trim().is_empty() && !self.model.trim().is_empty()
            }
            _ => !self.api_key.trim().is_empty(),
        }
    }
}

/// Direct API configurations for all five agent slots.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DirectApiSettings {
    pub gemini: DirectApiEntry,
    pub anthropic: DirectApiEntry,
    pub openai: DirectApiEntry,
    pub kimi: DirectApiEntry,
    pub custom: DirectApiEntry,
}

impl DirectApiSettings {
    pub fn entry(&self, provider: ApiProvider) -> &DirectApiEntry {
        match provider {
            ApiProvider::Gemini => &self.gemini,
            ApiProvider::Anthropic => &self.anthropic,
            ApiProvider::OpenAi => &self.openai,
            ApiProvider::Kimi => &self.kimi,
            ApiProvider::Custom => &self.custom,
        }
    }

    pub fn entry_mut(&mut self, provider: ApiProvider) -> &mut DirectApiEntry {
        match provider {
            ApiProvider::Gemini => &mut self.gemini,
            ApiProvider::Anthropic => &mut self.anthropic,
            ApiProvider::OpenAi => &mut self.openai,
            ApiProvider::Kimi => &mut self.kimi,
            ApiProvider::Custom => &mut self.custom,
        }
    }

    pub fn for_backend(&self, backend: Backend) -> &DirectApiEntry {
        self.entry(ApiProvider::from_backend(backend))
    }

    pub fn is_ready(&self, backend: Backend) -> bool {
        let p = ApiProvider::from_backend(backend);
        self.entry(p).is_ready(p)
    }

    pub fn any_ready(&self) -> bool {
        ApiProvider::ALL.into_iter().any(|p| self.entry(p).is_ready(p))
    }
}

/// Persistent per-agent startup defaults (matching Acrux's Settings > Agents + Startup).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentDefaults {
    /// Remember the last mode chosen in the composer across restarts.
    pub persist_mode: bool,
    /// Last-used mode per backend (`agy`, `claude`, `codex`, `kimi`, `local`).
    pub last_modes: HashMap<String, String>,
    /// Explicit per-agent startup mode override; absent = "Use usual mode".
    pub startup_modes: HashMap<String, String>,
    /// Global default reasoning effort (`low`, `medium`, `high`, `xhigh`, `max`).
    pub default_effort: String,
    /// Optional per-model effort override (`model_id -> effort`).
    pub model_efforts: HashMap<String, String>,
    /// Optional default model ID per backend (`agy`, `claude`, `codex`, `kimi`, `local`).
    pub default_models: HashMap<String, String>,
    /// Optional Ollama server URL for PC local LLM sessions.
    pub ollama_url: String,
    pub runtime_note: bool,
    pub custom_instructions: String,
    /// Ask the model to generate a short title on the first turn of a new conversation.
    pub auto_title: bool,
    /// Custom prompt for model-generated titles (blank uses `naron_core::title::DEFAULT_TITLE_PROMPT`).
    pub title_prompt: String,
    /// Token budgets as typed ("25M", "500k"; empty = automatic): Antigravity 5 h and 7 d, then
    /// Claude 5 h and 7 d, as in Acrux's Settings > Agents > Usage budgets.
    pub usage_budgets: [String; 4],
}

/// Puts `item` at the front of a most-recent-first list of at most `max`.
pub fn push_recent(list: &mut Vec<String>, item: &str, max: usize) {
    list.retain(|known| known != item);
    list.insert(0, item.to_owned());
    list.truncate(max);
}

/// Names of the four usage budgets, in `AgentDefaults::usage_budgets` order.
pub const BUDGET_NAMES: [&str; 4] = ["Antigravity, 5 hours", "Antigravity, 7 days", "Claude, 5 hours", "Claude, 7 days"];

/// A token count typed as `25M`, `500k` or `25000000`, copied from Acrux's `parse_token_cap`.
pub fn parse_token_cap(s: &str) -> Option<u64> {
    let t = s.trim().to_ascii_lowercase();
    if let Some(m) = t.strip_suffix('m') {
        return m.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).map(|v| (v * 1_000_000.0).round() as u64);
    }
    if let Some(k) = t.strip_suffix('k') {
        return k.parse::<f64>().ok().filter(|v| v.is_finite() && *v >= 0.0).map(|v| (v * 1_000.0).round() as u64);
    }
    t.parse::<u64>().ok()
}

impl Default for AgentDefaults {
    fn default() -> Self {
        Self {
            persist_mode: true,
            last_modes: HashMap::new(),
            startup_modes: HashMap::new(),
            default_effort: "medium".into(),
            model_efforts: HashMap::new(),
            default_models: HashMap::new(),
            ollama_url: String::new(),
            runtime_note: true,
            custom_instructions: String::new(),
            auto_title: true,
            title_prompt: String::new(),
            usage_budgets: Default::default(),
        }
    }
}

impl AgentDefaults {
    /// The four budgets in tokens; `None` is automatic (empty or not a number).
    pub fn budgets(&self) -> [Option<u64>; 4] {
        self.usage_budgets.each_ref().map(|text| parse_token_cap(text).filter(|n| *n > 0))
    }

    /// Mode a new session for `backend` should start in: explicit startup mode wins, then
    /// remembered last mode (when `persist_mode` is on), else `fallback`.
    pub fn effective_mode<'a>(&'a self, backend: Backend, fallback: &'a str) -> &'a str {
        let key = backend.as_str();
        if let Some(m) = self.startup_modes.get(key).map(String::as_str).filter(|s| !s.is_empty()) {
            return m;
        }
        if self.persist_mode
            && let Some(m) = self.last_modes.get(key).map(String::as_str).filter(|s| !s.is_empty())
        {
            return m;
        }
        fallback
    }

    pub fn set_last_mode(&mut self, backend: Backend, mode: &str) {
        if self.persist_mode && !mode.is_empty() {
            self.last_modes.insert(backend.as_str().to_owned(), mode.to_owned());
        }
    }

    /// Reasoning effort for `model`: per-model override if set, else `default_effort`.
    pub fn effective_effort(&self, model: &str) -> &str {
        if let Some(e) = self.model_efforts.get(model).map(String::as_str).filter(|s| !s.is_empty()) {
            return e;
        }
        let d = self.default_effort.trim();
        if d.is_empty() { "medium" } else { d }
    }

    pub fn default_model(&self, backend: Backend) -> Option<&str> {
        self.default_models
            .get(backend.as_str())
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
    }

    /// Drop blank entries and trim strings before saving.
    pub fn clean(&mut self) {
        self.default_effort = {
            let e = self.default_effort.trim();
            if e.is_empty() { "medium".into() } else { e.to_owned() }
        };
        self.startup_modes.retain(|_, v| {
            *v = v.trim().to_owned();
            !v.is_empty()
        });
        self.default_models.retain(|_, v| {
            *v = v.trim().to_owned();
            !v.is_empty()
        });
        self.model_efforts.retain(|_, v| {
            *v = v.trim().to_owned();
            !v.is_empty()
        });
        self.ollama_url = self.ollama_url.trim().to_owned();
        for budget in &mut self.usage_budgets {
            *budget = budget.trim().to_owned();
        }
        self.title_prompt = naron_core::title::normalize_prompt_for_storage(&self.title_prompt);
    }

    pub fn effective_title_prompt(&self) -> &str {
        naron_core::title::effective_prompt(&self.title_prompt)
    }
}

/// How far first-time setup got, so it goes on after a restart. An unknown word (from a newer
/// Naron) starts over rather than making the whole file unreadable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", from = "String")]
pub enum SetupStep {
    /// Finished, or never needed: settings files from before first-time setup have no step.
    #[default]
    Done,
    /// Choosing where agents run.
    Welcome,
    Computer,
    Phone,
    Api,
}

impl From<String> for SetupStep {
    fn from(word: String) -> Self {
        match word.as_str() {
            "done" => Self::Done,
            "computer" => Self::Computer,
            "phone" => Self::Phone,
            "api" => Self::Api,
            _ => Self::Welcome,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub targets: Vec<BridgeTarget>,
    pub active_target: String,
    pub agent: Backend,
    /// `"full"` / `"fast"` / `"none"` like `<html data-effects>`.
    pub effects: String,
    /// Falling snow overlay; also offered seasonally (see `snow.rs`).
    pub snow: bool,
    pub snow_season_offered: bool,
    pub snow_offseason_offered: bool,
    /// Agent colours on (the palette follows the agent) or off (the theme's base palette).
    pub follow_agent: bool,
    pub theme: ThemeMode,
    /// Saved user themes, kept separate from the built-in `ThemeMode::ALL` themes.
    pub custom_themes: Vec<CustomTheme>,
    /// Selected entry in `custom_themes`; `None` means `theme` is an unmodified stock theme.
    pub active_custom_theme: Option<String>,
    /// Legacy pre-`look` corners setting; migrated into `look.corners` on load.
    #[serde(skip_serializing)]
    pub corners: CornerStyle,
    /// Visual customisation overrides (corners, surface finish, borders, backdrop, accent, scale, speech bubble).
    pub look: LookPrefs,
    pub font: FontMode,
    pub launcher_icon: LauncherIcon,
    pub custom_palette: CustomPalette,
    pub recent_cwds: Vec<String>,
    /// The repository chosen in the Git tab for a folder, instead of the folder's own.
    pub git_repos: BTreeMap<String, String>,
    pub recent_repos: Vec<String>,
    pub recent_files: Vec<String>,
    /// Cloud conversations (web localStorage `naron.cloud.v1`); saving also sends
    /// `configure_request()`. Settings > Sync and the drawer's Cloud section.
    pub cloud: naron_proto::sync::CloudConfig,
    /// Fraction of the drawer's session area used for local sessions.
    pub session_split: f32,
    /// The composer is folded to one row in compact windows (its chevron).
    pub composer_collapsed: bool,
    /// Replies are read aloud (the loudspeaker in the composer).
    pub read_aloud: bool,
    /// Where speech is recognised and made (`/speech`).
    pub speech_engine: crate::voice::speech::Engine,
    /// The spoken language as a tag; empty = the phone's, or whatever the computer hears.
    pub speech_language: String,
    /// A dictated message is sent when the speaker stops.
    pub speech_auto_send: bool,
    /// Agent config git sync (web `naron.sync.v1`); saving also sends `configure_request()`.
    pub sync: naron_proto::sync::SyncConfig,
    /// Preferred terminal editor (web `naron.editor.v1`): `auto` or a command name.
    pub editor_pref: String,
    /// Shell tabs run bash on hosts whose default shell is another one.
    pub shell_bash: bool,
    /// Agents run on this phone in Termux (true) or on a PC bridge (false: the PC is the default
    /// target and the connection card shows the PC bridge guide instead of the Termux setup).
    pub run_on_phone: bool,
    /// Whether skills/tools used lists in chat messages start expanded (`true`) or collapsed (`false`).
    pub expand_tools_by_default: bool,
    /// Which sub-agents are visible before expanding the section in chat.
    pub subagent_visibility: SubagentVisibility,
    /// Default collapse mode for file lists in chat messages.
    #[serde(alias = "expandFilesByDefault")]
    pub files_fold_default: FilesFoldMode,
    /// Terms of Service keys the user has accepted (`cli:agy`, `api:anthropic`, ...).
    pub accepted_tos: Vec<String>,
    /// Announcements the user closed or used (`news.rs`).
    pub dismissed_news: Vec<String>,
    /// Direct HTTPS API keys and endpoints (standalone chat without Termux / bridge / CLIs).
    pub direct_api: DirectApiSettings,
    /// Per-agent startup defaults (effort, startup/remembered modes, default models, Ollama URL).
    pub agents: AgentDefaults,
    /// Custom hardware-keyboard shortcut overrides (canonical default chord -> new chord).
    pub shortcuts: BTreeMap<String, String>,
    /// Naron app config in Git (`config_host`): repository URL and dedicated branch.
    pub config_host: crate::config_host::AppConfigSync,
    /// Native Android background notifications when an agent finishes, asks, or needs approval.
    pub notifications_enabled: bool,
    /// Continue a turn an interruption cut off (the bridge restarting, its agent process exiting), as
    /// Acrux's Autoresume. Off by default. The host does it (`flow:options`), so it holds with the app closed.
    pub autoresume: bool,
    /// Where first-time setup is; `Done` on every installation that already had settings.
    pub setup_step: SetupStep,
    /// No bridge was set up (yet, or at all with only an API key): Naron neither connects to nor
    /// starts one until the user asks for it.
    pub no_bridge: bool,
    /// The agent chosen on the phone installer's first step: what it installs and signs in to.
    pub setup_agent: Option<Backend>,
    /// Every agent picked on that step, in the order Naron installs and signs them in (the chosen
    /// ones are combined on this phone). `setup_agent` is the one being set up now.
    #[serde(default)]
    pub setup_agents: Vec<Backend>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            targets: vec![BridgeTarget::phone(), BridgeTarget::pc()],
            active_target: PHONE_ID.into(),
            agent: Backend::Claude,
            effects: "full".into(),
            snow: false,
            snow_season_offered: cfg!(test),
            snow_offseason_offered: false,
            follow_agent: true,
            theme: ThemeMode::Dark,
            custom_themes: Vec::new(),
            active_custom_theme: None,
            corners: CornerStyle::Theme,
            look: LookPrefs::default(),
            font: FontMode::Default,
            launcher_icon: LauncherIcon::default(),
            custom_palette: CustomPalette::default(),
            recent_cwds: Vec::new(),
            git_repos: BTreeMap::new(),
            recent_repos: Vec::new(),
            recent_files: Vec::new(),
            cloud: Default::default(),
            session_split: 0.5,
            composer_collapsed: false,
            read_aloud: false,
            speech_engine: Default::default(),
            speech_language: String::new(),
            speech_auto_send: true,
            sync: Default::default(),
            editor_pref: "auto".into(),
            shell_bash: false,
            run_on_phone: true,
            expand_tools_by_default: false,
            subagent_visibility: SubagentVisibility::default(),
            files_fold_default: FilesFoldMode::default(),
            accepted_tos: Vec::new(),
            dismissed_news: Vec::new(),
            direct_api: DirectApiSettings::default(),
            agents: AgentDefaults::default(),
            shortcuts: BTreeMap::new(),
            config_host: crate::config_host::AppConfigSync::default(),
            notifications_enabled: true,
            autoresume: false,
            setup_step: SetupStep::Done,
            no_bridge: false,
            setup_agent: None,
            setup_agents: Vec::new(),
        }
    }
}

impl Settings {
    const FILE: &'static str = "settings.json";

    /// Reads `settings.json` from `dir`; defaults when it's missing or unreadable.
    pub fn load(dir: &Path) -> Self {
        Self::load_with(dir, cfg!(target_os = "android"))
    }

    /// `first_run_setup`: a missing file starts first-time setup. Only a missing one: Naron writes
    /// the file on its first launch, so a damaged file still means an installation in use.
    fn load_with(dir: &Path, first_run_setup: bool) -> Self {
        let read = std::fs::read_to_string(dir.join(Self::FILE));
        let fresh = first_run_setup && matches!(&read, Err(e) if e.kind() == std::io::ErrorKind::NotFound);
        let mut s = read.ok().and_then(|s| serde_json::from_str::<Settings>(&s).ok()).unwrap_or_default();
        if fresh {
            s.setup_step = SetupStep::Welcome;
            s.no_bridge = true;
        }
        for p in ApiProvider::ALL {
            let entry = s.direct_api.entry_mut(p);
            if !entry.api_key.is_empty() {
                entry.api_key = crate::platform::decrypt_secret(&entry.api_key);
            }
        }
        s.repair();
        if s.ensure_phone_token() || fresh {
            // A failed write only means a new token next launch; Termux gets that one then.
            let _ = s.save(dir);
        }
        s.share_phone_token();
        s
    }

    /// Any app on the phone can reach the Termux bridge, so it gets a token of its own.
    /// True if one was just made.
    fn ensure_phone_token(&mut self) -> bool {
        let Some(phone) = self.target_mut(PHONE_ID).filter(|t| cfg!(target_os = "android") && t.token.trim().is_empty()) else {
            return false;
        };
        let mut bytes = [0u8; 32];
        if std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes)).is_err() {
            return false;
        }
        phone.token = bytes.iter().map(|b| format!("{b:02x}")).collect();
        true
    }

    fn share_phone_token(&self) {
        if let Some(phone) = self.target(PHONE_ID) {
            crate::platform::set_phone_token(&phone.token);
        }
    }

    /// Writes `settings.json` (to a temp file first, so a crash never leaves half a file).
    /// Direct API keys are encrypted with `AndroidKeyStore` on Android before writing. A key it
    /// cannot encrypt is left out (and [`crate::platform::take_key_store_failure`] says so).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        self.share_phone_token();
        std::fs::create_dir_all(dir)?;
        let mut to_save = self.clone();
        for p in ApiProvider::ALL {
            let entry = to_save.direct_api.entry_mut(p);
            if !entry.api_key.is_empty() {
                entry.api_key = crate::platform::seal_secret(&entry.api_key);
            }
        }
        let tmp: PathBuf = dir.join(format!("{}.tmp", Self::FILE));
        let json = serde_json::to_string_pretty(&to_save).map_err(std::io::Error::other)?;
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, dir.join(Self::FILE))
    }

    /// Built-in targets present (first), ids unique, active target valid.
    pub(crate) fn repair(&mut self) {
        let mut seen = std::collections::HashSet::new();
        self.targets.retain(|t| !t.id.is_empty() && seen.insert(t.id.clone()));
        for (i, builtin) in [BridgeTarget::phone(), BridgeTarget::pc()].into_iter().enumerate() {
            match self.targets.iter().position(|t| t.id == builtin.id) {
                Some(pos) => {
                    let mut t = self.targets.remove(pos);
                    t.kind = builtin.kind;
                    t.label = builtin.label;
                    // Settings that came from the other app (Naron or Naron Testing, through a
                    // backup) name that one's bridge, which refuses this app.
                    if t.is_this_phone() && t.url.trim().trim_end_matches('/').ends_with(&format!(":{}", crate::platform::sibling_port())) {
                        t.url = builtin.url;
                    }
                    self.targets.insert(i, t);
                }
                None => self.targets.insert(i, builtin),
            }
        }
        if !self.targets.iter().any(|t| t.id == self.active_target) {
            self.active_target = self.home_target().into();
        }
        if !matches!(self.effects.as_str(), "fast" | "none") {
            self.effects = "full".into();
        }
        if self.corners != CornerStyle::Theme && self.look.corners == CornerStyle::Theme {
            self.look.corners = self.corners;
        }
        self.corners = CornerStyle::Theme;
        self.repair_custom_themes();
    }

    pub fn active_custom(&self) -> Option<&CustomTheme> {
        let id = self.active_custom_theme.as_deref()?;
        self.custom_themes.iter().find(|t| t.id == id)
    }

    pub fn theme_display_name(&self) -> String {
        self.active_custom()
            .map(|t| t.name.clone())
            .unwrap_or_else(|| self.theme.label().to_owned())
    }

    pub fn select_stock_theme(&mut self, mode: ThemeMode) {
        self.active_custom_theme = None;
        self.theme = mode;
        self.look = LookPrefs::default();
        self.custom_palette = CustomPalette::default();
        self.follow_agent = true;
        self.font = FontMode::Default;
        self.effects = "full".into();
    }

    pub fn select_custom_theme(&mut self, id: &str) -> bool {
        let Some(t) = self.custom_themes.iter().find(|t| t.id == id).cloned() else {
            return false;
        };
        self.theme = t.base;
        self.look = t.look;
        self.custom_palette = t.palette;
        self.follow_agent = t.follow_agent;
        self.font = t.font;
        self.effects = t.effects;
        self.active_custom_theme = Some(t.id);
        true
    }

    pub fn sync_active_custom_theme(&mut self) {
        let Some(id) = self.active_custom_theme.clone() else { return };
        if let Some(t) = self.custom_themes.iter_mut().find(|t| t.id == id) {
            t.look = self.look.clone();
            t.palette = self.custom_palette.clone();
            t.follow_agent = self.follow_agent;
            t.font = self.font;
            t.effects = self.effects.clone();
        }
    }

    fn unique_theme_name(&self, wanted: &str, except_id: Option<&str>) -> String {
        let base = wanted.trim();
        let base = if base.is_empty() { "Custom theme" } else { base };
        let mut name = base.to_owned();
        let mut n = 2;
        while self.custom_themes.iter().any(|t| {
            t.name.eq_ignore_ascii_case(&name) && Some(t.id.as_str()) != except_id
        }) {
            name = format!("{base} {n}");
            n += 1;
        }
        name
    }

    fn unique_theme_id(&self) -> String {
        let mut n = self.custom_themes.len() + 1;
        loop {
            let id = format!("custom-{n}");
            if !self.custom_themes.iter().any(|t| t.id == id) {
                return id;
            }
            n += 1;
        }
    }

    pub fn create_custom_theme(&mut self, name: &str) -> String {
        let id = self.unique_theme_id();
        let name = self.unique_theme_name(name, None);
        self.theme = ThemeMode::Custom;
        let t = CustomTheme {
            id: id.clone(),
            name,
            base: ThemeMode::Custom,
            look: self.look.clone(),
            palette: self.custom_palette.clone(),
            follow_agent: self.follow_agent,
            font: self.font,
            effects: self.effects.clone(),
        };
        self.custom_themes.push(t);
        self.active_custom_theme = Some(id.clone());
        id
    }

    pub fn fork_current_as_custom(&mut self) -> String {
        let base = if self.theme == ThemeMode::Custom { ThemeMode::Dark } else { self.theme };
        let id = self.unique_theme_id();
        let name = self.unique_theme_name(&format!("{} custom", base.label()), None);
        let t = CustomTheme {
            id: id.clone(),
            name,
            base: self.theme,
            look: self.look.clone(),
            palette: self.custom_palette.clone(),
            follow_agent: self.follow_agent,
            font: self.font,
            effects: self.effects.clone(),
        };
        self.custom_themes.push(t);
        self.active_custom_theme = Some(id.clone());
        id
    }

    pub fn rename_custom_theme(&mut self, id: &str, name: &str) {
        let unique = self.unique_theme_name(name, Some(id));
        if let Some(t) = self.custom_themes.iter_mut().find(|t| t.id == id) {
            t.name = unique;
        }
    }

    pub fn cycle_theme(&mut self, step: isize) {
        let len = ThemeMode::ALL.len() + self.custom_themes.len();
        if len == 0 { return }
        let pos = if let Some(id) = self.active_custom_theme.as_deref() {
            self.custom_themes.iter().position(|t| t.id == id).map(|i| ThemeMode::ALL.len() + i)
        } else {
            ThemeMode::ALL.iter().position(|t| *t == self.theme)
        }.unwrap_or(0);
        let next = (pos as isize + step).rem_euclid(len as isize) as usize;
        if next < ThemeMode::ALL.len() {
            self.select_stock_theme(ThemeMode::ALL[next]);
        } else {
            let id = self.custom_themes[next - ThemeMode::ALL.len()].id.clone();
            self.select_custom_theme(&id);
        }
    }

    fn repair_custom_themes(&mut self) {
        let mut i = 0;
        while i < self.custom_themes.len() {
            if self.custom_themes[i].id.is_empty()
                || self.custom_themes.iter().take(i).any(|p| p.id == self.custom_themes[i].id)
            {
                self.custom_themes[i].id = self.unique_theme_id();
            }
            let id = self.custom_themes[i].id.clone();
            let raw = self.custom_themes[i].name.clone();
            self.custom_themes[i].name = self.unique_theme_name(&raw, Some(&id));
            i += 1;
        }
        if let Some(id) = self.active_custom_theme.clone() {
            if self.select_custom_theme(&id) {
                return;
            }
            self.active_custom_theme = None;
        }
        if self.theme == ThemeMode::Custom
            || self.look != LookPrefs::default()
            || self.custom_palette != CustomPalette::default()
            || self.font != FontMode::Default
            || self.effects != "full"
            || !self.follow_agent
        {
            self.fork_current_as_custom();
        }
    }

    /// The target to fall back to: Phone, or PC when agents run on a PC bridge.
    pub fn home_target(&self) -> &'static str {
        if self.run_on_phone { PHONE_ID } else { PC_ID }
    }

    pub fn effects(&self) -> Effects {
        match self.effects.as_str() {
            "fast" => Effects::Fast,
            "none" => Effects::None,
            _ => Effects::Full,
        }
    }

    pub fn set_effects(&mut self, e: Effects) {
        self.effects = match e {
            Effects::Full => "full",
            Effects::Fast => "fast",
            Effects::None => "none",
        }
        .into();
    }

    pub fn target(&self, id: &str) -> Option<&BridgeTarget> {
        self.targets.iter().find(|t| t.id == id)
    }

    pub fn target_mut(&mut self, id: &str) -> Option<&mut BridgeTarget> {
        self.targets.iter_mut().find(|t| t.id == id)
    }

    pub fn active(&self) -> &BridgeTarget {
        self.target(&self.active_target).unwrap_or(&self.targets[0])
    }

    pub fn has_accepted_tos(&self, key: &str) -> bool {
        self.accepted_tos.iter().any(|k| k == key)
    }

    pub fn accept_tos(&mut self, key: &str) {
        if !self.has_accepted_tos(key) {
            self.accepted_tos.push(key.to_owned());
        }
    }

    /// Adds a peer ("PC 2", "Phone 2", ...) and returns its id.
    pub fn add_peer(&mut self, kind: TargetKind, init: Option<Pairing>) -> String {
        let n = self.targets.iter().filter(|t| t.kind == kind).count() + 1;
        let mut id = format!("peer-{}-{n}", if kind == TargetKind::Phone { "phone" } else { "pc" });
        while self.target(&id).is_some() {
            id.push('x');
        }
        let init = init.unwrap_or_default();
        let label = init.label.unwrap_or_else(|| if kind == TargetKind::Phone { format!("Phone {n}") } else { format!("PC {n}") });
        self.targets.push(BridgeTarget {
            id: id.clone(),
            kind,
            label,
            url: init.url.unwrap_or_else(|| "https://192.168.1.100:8787".into()),
            hide_url: false,
            deck_paired: false,
            fingerprint: init.fingerprint,
            token: init.token.unwrap_or_default(),
            default_workspace: if kind == TargetKind::Phone { TERMUX_HOME.into() } else { String::new() },
        });
        id
    }

    /// Adds a device that just accepted this one, or renews its token and certificate if it is
    /// known already. Returns its target id.
    pub fn adopt_paired(&mut self, mut paired: Pairing) -> String {
        let kind = paired.kind.unwrap_or(TargetKind::Pc);
        let known = self.targets.iter_mut().find(|t| t.kind == kind && Some(&t.url) == paired.url.as_ref());
        let id = if let Some(t) = known {
            t.token = paired.token.take().unwrap_or_default();
            t.fingerprint = paired.fingerprint.take();
            t.id.clone()
        } else {
            self.add_peer(kind, Some(paired))
        };
        if let Some(t) = self.target_mut(&id) {
            t.deck_paired = true;
        }
        id
    }

    /// Removes a peer (not Phone or PC); the active target falls back to Phone.
    pub fn remove(&mut self, id: &str) {
        if self.target(id).is_some_and(|t| !t.is_builtin()) {
            self.targets.retain(|t| t.id != id);
            if self.active_target == id {
                self.active_target = self.home_target().into();
            }
        }
    }

    /// Applies a pasted pairing link (web `applyPairing`): onto the PC target when that's being
    /// edited and the link is for a PC, else as a new peer. Returns the target id it went to.
    pub fn apply_pairing(&mut self, editing: &str, p: Pairing) -> String {
        let kind = p.kind.unwrap_or_else(|| self.target(editing).map_or(TargetKind::Pc, |t| t.kind));
        if kind == TargetKind::Pc
            && editing == PC_ID
            && let Some(pc) = self.target_mut(PC_ID)
        {
            if let Some(url) = p.url {
                pc.url = url;
            }
            if let Some(token) = p.token {
                pc.token = token;
                pc.deck_paired = false;
            }
            pc.fingerprint = p.fingerprint;
            return PC_ID.into();
        }
        self.add_peer(kind, Some(p))
    }
}

// ---------------------------------------------------------------------------------------------
// Cloud / config sync drafts (web `SettingsSheet.tsx` `ensureCloudLocations`, `ensureSyncTargets`,
// `buildCleanCloudConfig`, `buildCleanSyncConfig`; App.tsx `syncDefaults` adoption)

use naron_proto::sync::{CloudConfig, CloudLocation, SetupSyncTarget, SyncConfig, SyncDefaults};

/// The setup-sync agents in the web's order: (key, label, config dir, default branch).
pub const SYNC_AGENTS: [(&str, &str, &str, &str); 3] = [
    ("claude", "Claude", "~/.claude", "main"),
    ("gemini", "Gemini", "~/.gemini", "gemini"),
    ("codex", "Codex", "~/.codex", "codex"),
];

/// At least one location, a valid active id, and the top-level mirror fields of the active one.
pub fn ensure_cloud_locations(cfg: &CloudConfig) -> CloudConfig {
    let mut out = cfg.clone();
    if out.locations.is_empty() {
        out.locations = vec![CloudLocation {
            id: "primary".into(),
            name: "Primary".into(),
            repo_url: cfg.repo_url.clone(),
            branch: if cfg.branch.is_empty() {
                "main".into()
            } else {
                cfg.branch.clone()
            },
            local_path: Some(String::new()),
            enabled: true,
            auto_sync: Some(cfg.auto_sync),
        }];
    } else {
        for l in &mut out.locations {
            if l.id.is_empty() {
                l.id = "primary".into();
            }
            if l.name.is_empty() {
                l.name = "Primary".into();
            }
            if l.branch.is_empty() {
                l.branch = "main".into();
            }
            l.local_path.get_or_insert_with(String::new);
            l.auto_sync = Some(l.auto_sync.unwrap_or(false));
        }
    }
    if !out.locations.iter().any(|l| l.id == out.active_location_id) {
        out.active_location_id = out.locations[0].id.clone();
    }
    mirror_active_location(&mut out);
    out
}

/// `repoUrl`, `branch`, `autoSync` follow the active location (web keeps them in sync).
pub fn mirror_active_location(cfg: &mut CloudConfig) {
    if let Some(a) = cfg
        .locations
        .iter()
        .find(|l| l.id == cfg.active_location_id)
        .or(cfg.locations.first())
        .cloned()
    {
        cfg.repo_url = a.repo_url;
        cfg.branch = a.branch;
        cfg.auto_sync = a.auto_sync.unwrap_or(false);
    }
}

/// Trimmed names/URLs/branches with defaults (web `buildCleanCloudConfig`).
pub fn clean_cloud(cfg: &CloudConfig) -> CloudConfig {
    let mut out = cfg.clone();
    for l in &mut out.locations {
        l.name = l.name.trim().to_owned();
        if l.name.is_empty() {
            l.name = "Primary".into();
        }
        l.repo_url = l.repo_url.trim().to_owned();
        l.branch = l.branch.trim().to_owned();
        if l.branch.is_empty() {
            l.branch = "main".into();
        }
        l.local_path = Some(l.local_path.as_deref().unwrap_or("").trim().to_owned());
    }
    if !out.locations.iter().any(|l| l.id == out.active_location_id)
        && let Some(first) = out.locations.first()
    {
        out.active_location_id = first.id.clone();
    }
    mirror_active_location(&mut out);
    out
}

/// Every agent has a target; `branch`/`geminiBranch`/`syncGemini` mirror them (web `ensureSyncTargets`).
pub fn ensure_sync_targets(cfg: &SyncConfig) -> SyncConfig {
    let mut out = cfg.clone();
    if out.base_agent.is_empty() {
        out.base_agent = "claude".into();
    }
    let get = |k: &str| cfg.targets.get(k).cloned();
    let claude = get("claude").map_or_else(
        || SetupSyncTarget {
            enabled: true,
            branch: if cfg.branch.is_empty() {
                "main".into()
            } else {
                cfg.branch.clone()
            },
        },
        |t| SetupSyncTarget {
            branch: if t.branch.is_empty() {
                "main".into()
            } else {
                t.branch
            },
            ..t
        },
    );
    let gemini = get("gemini").map_or_else(
        || SetupSyncTarget {
            enabled: cfg.sync_gemini,
            branch: if cfg.gemini_branch.is_empty() {
                "gemini".into()
            } else {
                cfg.gemini_branch.clone()
            },
        },
        |t| SetupSyncTarget {
            branch: if t.branch.is_empty() {
                "gemini".into()
            } else {
                t.branch
            },
            ..t
        },
    );
    let codex = get("codex").map_or_else(
        || SetupSyncTarget {
            enabled: false,
            branch: "codex".into(),
        },
        |t| SetupSyncTarget {
            branch: if t.branch.is_empty() {
                "codex".into()
            } else {
                t.branch
            },
            ..t
        },
    );
    out.branch = claude.branch.clone();
    out.gemini_branch = gemini.branch.clone();
    out.sync_gemini = gemini.enabled;
    out.targets = [("claude", claude), ("gemini", gemini), ("codex", codex)]
        .into_iter()
        .map(|(k, t)| (k.to_owned(), t))
        .collect();
    out
}

/// Trimmed with defaults (web `buildCleanSyncConfig`).
pub fn clean_sync(cfg: &SyncConfig) -> SyncConfig {
    let mut out = ensure_sync_targets(cfg);
    out.repo_url = out.repo_url.trim().to_owned();
    for (k, _, _, default) in SYNC_AGENTS {
        if let Some(t) = out.targets.get_mut(k) {
            t.branch = t.branch.trim().to_owned();
            if t.branch.is_empty() {
                t.branch = default.into();
            }
        }
    }
    out.sync_peer_branch = out.sync_peer_branch.trim().to_owned();
    ensure_sync_targets(&out)
}

impl Settings {
    /// `bridge:hello` `syncDefaults`: adopted only when the user has no repo yet (web App.tsx).
    /// Returns whether anything changed.
    pub fn adopt_sync_defaults(&mut self, sd: &SyncDefaults) -> bool {
        let mut changed = false;
        let has_locs = sd.cloud_locations.iter().any(|l| !l.repo_url.is_empty());
        let has_user_loc = !self.cloud.repo_url.is_empty()
            || self.cloud.locations.iter().any(|l| !l.repo_url.is_empty());
        if (!sd.cloud_repo_url.is_empty() || !sd.cloud_locations.is_empty()) && !has_user_loc {
            let cfg = CloudConfig {
                enabled: !sd.cloud_repo_url.is_empty() || has_locs,
                repo_url: sd.cloud_repo_url.clone(),
                branch: if sd.cloud_branch.is_empty() {
                    "main".into()
                } else {
                    sd.cloud_branch.clone()
                },
                auto_sync: sd.auto_sync_cloud,
                locations: sd.cloud_locations.clone(),
                active_location_id: if sd.active_cloud_location_id.is_empty() {
                    "primary".into()
                } else {
                    sd.active_cloud_location_id.clone()
                },
            };
            self.cloud = ensure_cloud_locations(&cfg);
            changed = true;
        }
        if !sd.setup_repo_url.is_empty() && self.sync.repo_url.is_empty() {
            let cfg = SyncConfig {
                enabled: true,
                repo_url: sd.setup_repo_url.clone(),
                branch: if sd.claude_branch.is_empty() {
                    "main".into()
                } else {
                    sd.claude_branch.clone()
                },
                gemini_branch: if sd.gemini_branch.is_empty() {
                    "gemini".into()
                } else {
                    sd.gemini_branch.clone()
                },
                sync_gemini: sd.setup_targets.get("gemini").is_none_or(|t| t.enabled),
                auto_sync: sd.auto_sync_agent_setup,
                base_agent: if sd.setup_base_agent.is_empty() {
                    "claude".into()
                } else {
                    sd.setup_base_agent.clone()
                },
                targets: sd.setup_targets.clone(),
                sync_peer_branch: String::new(),
            };
            self.sync = ensure_sync_targets(&cfg);
            changed = true;
        }
        changed
    }
}

/// What a pairing link carries.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pairing {
    pub url: Option<String>,
    pub token: Option<String>,
    pub kind: Option<TargetKind>,
    pub label: Option<String>,
    pub invite: Option<String>,
    pub fingerprint: Option<String>,
}

/// Parses `orbit://pair?url=..&token=..&kind=..&label=..` (the current form; `naron://pair?...` is still
/// accepted for compatibility with installed versions) or a `<url> [token]` line (web `parsePairingInput`).
pub fn parse_pairing(raw: &str) -> Option<Pairing> {
    let s = raw.trim();
    let lower = s.to_ascii_lowercase();
    if !(lower.starts_with("naron://") || lower.starts_with("orbit://") || lower.starts_with("http://") || lower.starts_with("https://")) {
        return None;
    }
    if let Some((_, query)) = s.split_once('?') {
        let params: Vec<(String, String)> = query
            .split('&')
            .filter_map(|kv| {
                let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
                Some((percent_decode(k)?, percent_decode(v)?))
            })
            .collect();
        let get = |k: &str| params.iter().find(|(pk, _)| pk == k).map(|(_, v)| v.clone()).filter(|v| !v.is_empty());
        if let Some(url) = get("url") {
            let kind = if get("kind").as_deref() == Some("phone") { TargetKind::Phone } else { TargetKind::Pc };
            let label = get("label").unwrap_or_else(|| if kind == TargetKind::Phone { "Linked Phone".into() } else { "Linked PC".into() });
            return Some(Pairing { url: Some(url), token: Some(get("token").unwrap_or_default()), kind: Some(kind), label: Some(label), invite: get("invite"), fingerprint: get("fingerprint") });
        }
    }
    let mut parts = s.split_whitespace();
    let url = parts.next()?.to_owned();
    Some(Pairing { url: Some(url), token: Some(parts.next().unwrap_or_default().to_owned()), kind: None, label: None, invite: None, fingerprint: None })
}

/// `%XX` and `+` decoding; `None` for invalid UTF-8.
fn percent_decode(s: &str) -> Option<String> {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match (b[i], b.get(i + 1).copied().and_then(hex), b.get(i + 2).copied().and_then(hex)) {
            (b'+', ..) => out.push(b' '),
            (b'%', Some(hi), Some(lo)) => {
                out.push(hi << 4 | lo);
                i += 2;
            }
            (c, ..) => out.push(c),
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_repair() {
        let mut s: Settings = serde_json::from_str(r#"{"targets":[{"id":"peer-pc-2","kind":"pc","label":"Work","url":"http://10.0.0.2:8787"}],"activeTarget":"gone","effects":"weird"}"#).unwrap();
        s.repair();
        let ids: Vec<_> = s.targets.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["phone", "pc", "peer-pc-2"]);
        assert_eq!(s.active_target, "phone");
        assert_eq!(s.effects(), Effects::Full);
        assert!(s.run_on_phone, "older settings files keep agents on the phone");
    }

    #[test]
    fn the_phone_never_points_at_the_other_apps_bridge() {
        let mut s = Settings::default();
        let own = s.targets[0].url.clone();
        s.targets[0].url = format!("http://127.0.0.1:{}/", crate::platform::sibling_port());
        s.repair();
        assert_eq!(s.targets[0].url, own);
        // Another port, or another computer, is a choice.
        for url in ["http://127.0.0.1:9000", "http://192.168.1.5:8797"] {
            s.targets[0].url = url.into();
            s.repair();
            assert_eq!(s.targets[0].url, url);
        }
    }

    #[test]
    fn custom_themes_fork_stock_rename_and_never_overwrite() {
        let mut s = Settings::default();
        assert_eq!(ThemeMode::ALL.len(), 6);
        s.look.corners = CornerStyle::Rounded;
        s.fork_current_as_custom();
        let first_id = s.active_custom_theme.clone().unwrap();
        assert_eq!(s.theme, ThemeMode::Dark);
        s.look.corners = CornerStyle::Sharp;
        s.sync_active_custom_theme();
        assert_eq!(s.custom_themes.len(), 1);

        s.select_stock_theme(ThemeMode::Dark);
        assert_eq!(s.look.corners, CornerStyle::Theme);
        s.look.corners = CornerStyle::Crisp;
        s.fork_current_as_custom();
        let second_id = s.active_custom_theme.clone().unwrap();
        assert_ne!(first_id, second_id);
        assert_eq!(s.custom_themes.len(), 2);
        assert_ne!(s.custom_themes[0].name, s.custom_themes[1].name);

        s.rename_custom_theme(&second_id, &s.custom_themes[0].name.clone());
        assert_ne!(s.custom_themes[0].name, s.custom_themes[1].name);
        s.rename_custom_theme(&second_id, "My theme");
        assert_eq!(s.active_custom().unwrap().name, "My theme");

        s.create_custom_theme("My theme");
        assert_eq!(s.custom_themes.len(), 3);
        assert_eq!(s.custom_themes[2].name, "My theme 2");
        assert_eq!(s.theme, ThemeMode::Custom);
        assert_ne!(s.active_custom_theme.as_deref(), Some(first_id.as_str()));
        assert!(s.select_custom_theme(&first_id));
        assert_eq!(s.look.corners, CornerStyle::Sharp);
        s.cycle_theme(1);
        assert_eq!(s.active_custom_theme.as_deref(), Some(second_id.as_str()));
        s.cycle_theme(2);
        assert_eq!(s.active_custom_theme, None);
        assert_eq!(s.theme, ThemeMode::Dark);
        s.cycle_theme(-1);
        assert_eq!(s.active_custom().map(|t| t.name.as_str()), Some("My theme 2"));
    }

    #[test]
    fn pc_bridge_mode_falls_back_to_the_pc() {
        let mut s: Settings = serde_json::from_str(r#"{"activeTarget":"gone","runOnPhone":false}"#).unwrap();
        s.repair();
        assert_eq!(s.active_target, PC_ID);
        let id = s.add_peer(TargetKind::Pc, None);
        s.active_target = id.clone();
        s.remove(&id);
        assert_eq!(s.active_target, PC_ID);
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = std::env::temp_dir().join(format!("naron-native-test-{}", std::process::id()));
        let mut s = Settings::default();
        let id = s.add_peer(TargetKind::Pc, None);
        s.target_mut(&id).unwrap().token = "secret".into();
        s.active_target = id.clone();
        s.set_effects(Effects::Fast);
        s.follow_agent = false;
        s.fork_current_as_custom();
        s.session_split = 0.65;
        s.composer_collapsed = true;
        s.read_aloud = true;
        s.save(&dir).unwrap();
        let back = Settings::load(&dir);
        assert_eq!(back, s);
        assert!(!back.follow_agent);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(Settings::load(&dir), Settings::default(), "missing file = defaults");
    }

    #[test]
    fn only_a_missing_file_starts_first_time_setup() {
        let dir = std::env::temp_dir().join(format!("naron-first-run-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let first = Settings::load_with(&dir, true);
        assert_eq!((first.setup_step, first.no_bridge), (SetupStep::Welcome, true));
        // The step is on disk at once, so a killed app goes on with setup.
        assert_eq!(Settings::load_with(&dir, true).setup_step, SetupStep::Welcome);
        // Settings from before this version, and damaged ones, belong to installations in use.
        for text in [r#"{"activeTarget":"pc"}"#, "not json"] {
            std::fs::write(dir.join(Settings::FILE), text).unwrap();
            let old = Settings::load_with(&dir, true);
            assert_eq!((old.setup_step, old.no_bridge), (SetupStep::Done, false), "{text}");
        }
        // A step this version doesn't know starts over and keeps the rest.
        std::fs::write(dir.join(Settings::FILE), r#"{"setupStep":"later","activeTarget":"pc"}"#).unwrap();
        let newer = Settings::load_with(&dir, true);
        assert_eq!((newer.setup_step, newer.active_target.as_str()), (SetupStep::Welcome, PC_ID));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pairing_again_renews_the_same_device() {
        let link = |token: &str| Pairing { url: Some("https://10.0.0.5:8787".into()), token: Some(token.into()), ..Default::default() };
        let mut s = Settings::default();
        let id = s.adopt_paired(link("one"));
        assert_eq!(s.adopt_paired(link("two")), id);
        let t = s.target(&id).unwrap();
        assert!(t.deck_paired && t.token == "two");
        assert_eq!(s.targets.len(), 3);
    }

    #[test]
    fn the_example_pc_is_not_a_configured_one() {
        assert!(BridgeTarget::pc().is_placeholder());
        assert!(!BridgeTarget::phone().is_placeholder());
        let mut pc = BridgeTarget::pc();
        pc.token = "t".into();
        assert!(!pc.is_placeholder());
    }

    #[test]
    fn ws_targets_and_links() {
        let phone = BridgeTarget::phone();
        assert_eq!(phone.ws_target(), Target { base_url: "ws://127.0.0.1:8787".into(), token: None, fingerprint: None });
        assert_eq!(phone.link(), Link::Phone);
        let mut pc = BridgeTarget::pc();
        pc.url = "HTTPS://box.lan:9000/".into();
        pc.token = " t0k ".into();
        assert_eq!(pc.ws_target(), Target { base_url: "wss://box.lan:9000".into(), token: Some("t0k".into()), fingerprint: None });
        assert_eq!(pc.link(), Link::Pc);
        pc.url = "serveré.local:9000".into();
        assert_eq!(pc.ws_target().base_url, "ws://serveré.local:9000");
        let mut other_phone = BridgeTarget::phone();
        other_phone.url = "192.168.1.7:8787".into();
        assert_eq!(other_phone.ws_target().base_url, "ws://192.168.1.7:8787");
        assert_eq!(other_phone.link(), Link::PeerPhone);
        other_phone.url = "http://localhost:8787".into();
        assert!(other_phone.is_this_phone());
    }

    #[test]
    fn pairing_links() {
        let p = parse_pairing("orbit://pair?url=http%3A%2F%2F10.0.0.5%3A8787&token=abc&kind=phone").unwrap();
        assert_eq!(p.url.as_deref(), Some("http://10.0.0.5:8787"));
        assert_eq!((p.token.as_deref(), p.kind, p.label.as_deref()), (Some("abc"), Some(TargetKind::Phone), Some("Linked Phone")));
        let compat_p = parse_pairing("naron://pair?url=http%3A%2F%2F10.0.0.5%3A8787&token=abc&kind=phone").unwrap();
        assert_eq!(compat_p.url.as_deref(), Some("http://10.0.0.5:8787"));
        let p = parse_pairing("http://10.0.0.9:8787 tok").unwrap();
        assert_eq!((p.url.as_deref(), p.token.as_deref(), p.kind), (Some("http://10.0.0.9:8787"), Some("tok"), None));
        assert!(parse_pairing("hello").is_none());

        let mut s = Settings::default();
        let to = s.apply_pairing(PC_ID, parse_pairing("orbit://pair?url=http://10.1.1.1:8787&token=x").unwrap());
        assert_eq!(to, PC_ID);
        assert_eq!((s.active().id.as_str(), s.target(PC_ID).unwrap().token.as_str()), ("phone", "x"));
        let to = s.apply_pairing(PHONE_ID, parse_pairing("orbit://pair?url=http://10.1.1.2:8787&kind=phone").unwrap());
        assert_eq!(s.target(&to).unwrap().label, "Linked Phone");
        s.remove(&to);
        s.remove(PC_ID);
        assert_eq!(s.targets.len(), 2, "built-ins stay");
    }

    #[test]
    fn cloud_and_sync_drafts() {
        let c = ensure_cloud_locations(&CloudConfig { locations: vec![], repo_url: "r".into(), active_location_id: "gone".into(), ..Default::default() });
        assert_eq!((c.locations.len(), c.active_location_id.as_str(), c.repo_url.as_str()), (1, "primary", "r"));
        let mut d = c.clone();
        d.locations[0].name = "  ".into();
        d.locations[0].branch = " dev ".into();
        let clean = clean_cloud(&d);
        assert_eq!((clean.locations[0].name.as_str(), clean.branch.as_str()), ("Primary", "dev"));

        let mut s = SyncConfig::default();
        s.targets.remove("codex");
        s.targets.get_mut("gemini").unwrap().branch = " ".into();
        let clean = clean_sync(&s);
        assert_eq!(clean.targets["gemini"].branch, "gemini");
        assert!(!clean.targets["codex"].enabled);

        let mut st = Settings::default();
        let sd = SyncDefaults { cloud_repo_url: "https://g/x.git".into(), setup_repo_url: "https://g/s.git".into(), ..Default::default() };
        assert!(st.adopt_sync_defaults(&sd));
        assert!(st.cloud.enabled && st.sync.enabled);
        assert_eq!(st.cloud.locations[0].repo_url, "https://g/x.git");
        st.cloud.locations[0].repo_url = "mine".into();
        st.sync.repo_url = "mine".into();
        assert!(!st.adopt_sync_defaults(&sd), "own repos win");
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("a%20b+c%zz%").as_deref(), Some("a b c%zz%"));
    }

    #[test]
    fn deck_credentials_are_not_in_exported_links() {
        let mut pc = BridgeTarget::pc();
        pc.deck_paired = true;
        pc.token = "credential".into();
        let pin = "ab".repeat(32);
        pc.fingerprint = Some(pin.clone());
        assert_eq!(parse_pairing(&pc.pairing_link()).unwrap().fingerprint, Some(pin.clone()));
        assert_eq!(pc.ws_target().fingerprint.as_deref(), Some(pin.as_str()));
        assert!(!pc.pairing_link().contains("credential"));
        assert_eq!(pc.ws_target().token.as_deref(), Some("credential"));
    }

    #[test]
    fn pairing_link_round_trips() {
        let mut pc = BridgeTarget::pc();
        pc.url = "http://100.64.0.12:8787".into();
        pc.token = "tok+1/2=3".into();
        let link = pc.pairing_link();
        assert!(link.starts_with("orbit://pair?url="));
        let parsed = parse_pairing(&link).unwrap();
        assert_eq!(parsed.url.as_deref(), Some("http://100.64.0.12:8787"));
        assert_eq!(parsed.token.as_deref(), Some("tok+1/2=3"));
        assert_eq!(parsed.kind, Some(TargetKind::Pc));
        assert_eq!(parsed.label.as_deref(), Some("PC"));
    }

    #[test]
    fn chat_fold_defaults_and_json_round_trip() {
        let legacy: Settings = serde_json::from_str(r#"{"theme":"dark"}"#).unwrap();
        assert!(!legacy.expand_tools_by_default);
        assert_eq!(legacy.files_fold_default, FilesFoldMode::CollapsedChangedOnly);
        assert_eq!(legacy.subagent_visibility, SubagentVisibility::ActiveOrIdle);

        let legacy_bool_true: Settings = serde_json::from_str(r#"{"expandFilesByDefault":true}"#).unwrap();
        assert_eq!(legacy_bool_true.files_fold_default, FilesFoldMode::Expanded);
        let legacy_bool_false: Settings = serde_json::from_str(r#"{"expandFilesByDefault":false}"#).unwrap();
        assert_eq!(legacy_bool_false.files_fold_default, FilesFoldMode::Collapsed);

        let custom = Settings {
            expand_tools_by_default: true,
            files_fold_default: FilesFoldMode::ChangedOnly,
            ..Default::default()
        };
        let json = serde_json::to_string(&custom).unwrap();
        assert!(json.contains("\"expandToolsByDefault\":true"));
        assert!(json.contains("\"filesFoldDefault\":\"changed-only\""));
        let decoded: Settings = serde_json::from_str(&json).unwrap();
        assert!(decoded.expand_tools_by_default);
        assert_eq!(decoded.files_fold_default, FilesFoldMode::ChangedOnly);
    }

    #[test]
    fn effects_none_and_legacy_corners_migrate_into_look() {
        let mut legacy: Settings = serde_json::from_str(r#"{"effects":"none","corners":"crisp"}"#).unwrap();
        legacy.repair();
        assert_eq!(legacy.effects(), Effects::None);
        assert_eq!(legacy.look.corners, CornerStyle::Crisp);

        let mut custom = Settings::default();
        custom.set_effects(Effects::None);
        custom.look.surface = crate::look::SurfaceFinish::Framed;
        custom.look.accent = crate::look::AccentPreset::PaperBlue;
        custom.look.ui_scale = crate::look::UiScale::S110;
        let json = serde_json::to_string(&custom).unwrap();
        let mut decoded: Settings = serde_json::from_str(&json).unwrap();
        decoded.repair();
        assert_eq!(decoded.effects(), Effects::None);
        assert_eq!(decoded.look.surface, crate::look::SurfaceFinish::Framed);
        assert_eq!(decoded.look.accent, crate::look::AccentPreset::PaperBlue);
        assert_eq!(decoded.look.ui_scale, crate::look::UiScale::S110);
    }

    #[test]
    fn agent_defaults_prioritize_startup_mode_and_model_effort() {
        let mut a = AgentDefaults::default();
        assert_eq!(a.effective_mode(Backend::Claude, "auto"), "auto");
        a.set_last_mode(Backend::Claude, "plan");
        assert_eq!(a.effective_mode(Backend::Claude, "auto"), "plan");
        a.startup_modes.insert("claude".into(), "manual".into());
        assert_eq!(a.effective_mode(Backend::Claude, "auto"), "manual");
        a.startup_modes.clear();
        a.persist_mode = false;
        assert_eq!(a.effective_mode(Backend::Claude, "auto"), "auto");

        a.default_effort = "high".into();
        a.model_efforts.insert("claude-opus-4-6".into(), "max".into());
        assert_eq!(a.effective_effort("claude-sonnet-4-6"), "high");
        assert_eq!(a.effective_effort("claude-opus-4-6"), "max");

        assert!(a.auto_title);
        assert_eq!(a.effective_title_prompt(), naron_core::title::DEFAULT_TITLE_PROMPT);
        a.title_prompt = "  3 words in Polish  ".into();
        a.clean();
        assert_eq!(a.title_prompt, "3 words in Polish");
        assert_eq!(a.effective_title_prompt(), "3 words in Polish");
        a.title_prompt = naron_core::title::DEFAULT_TITLE_PROMPT.into();
        a.clean();
        assert_eq!(a.title_prompt, "");
    }
}
