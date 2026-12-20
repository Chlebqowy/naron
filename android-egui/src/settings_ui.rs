//! The Settings sheet, ported 1:1 from `web/src/components/SettingsSheet.tsx` + `styles.css`
//! (`.modal-backdrop`, `.modal-sheet`, `.modal-sheet-top`, `.settings-tabs`, `.sync-section`,
//! `.field`, `.pairing-box`, `.peer-pill-btn`, `.segmented`, `.checkbox-row`, `.auth-row`,
//! `.version-footer`, `.modal-actions`).
//!
//! Same tabs in the same order (Accounts, Bridges, Editor, Look, Sync, About), same sections,
//! labels and hints, and the same draft model: bridge targets, cloud/config sync, the editor
//! command and the custom palette are drafts applied by **Save settings** (Cancel, the scrim,
//! the close button and Back discard them); theme, font, effects, editor pills and custom colours
//! apply live like the web. The backdrop scrolls (not the sheet), the header is sticky, and the
//! sheet floats in / sinks out (`fx::presence`).
//!
//! Native-only features, organised into the web's sections in the same look: Bridges -> QR code in
//! the pairing box, connection status / Use / Reconnect and the Termux controls (pairing boxes);
//! Look -> Agent colours (next to the themes) and the Termux appearance section; About -> renderer
//! fps row in the versions grid.

mod agents_ui;
mod budgets;
mod direct_api_ui;
mod keys_ui;
mod launcher;
mod search;
mod termux_appearance;
mod tos_modal;

use crate::chat_subagents::SubagentVisibility;
use crate::connection::Status;
use crate::fonts::{Family, TextStyle, Weight};
use crate::fx::{self, Floating, Motion};
use crate::settings::{
    self, BridgeTarget, CustomPalette, FilesFoldMode, FontMode, LauncherIcon, Settings, TargetKind,
    ThemeMode,
};
use crate::style::{Icon, Palette, paint_icon};
use crate::text_field::{FieldKind, TextFieldOptions, text_field};
use crate::theme::{self, Gradient, Tone, fade, mix};
use crate::{Effects, NaronApp, platform};
use egui::{
    Color32, Id, Rect, Response, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2,
};
use naron_proto::pair::{PairClient, PairEvent};
use naron_proto::sync::{
    BranchSyncDirection, ClaudeRcStatus, CloudConfig, CloudLocation, SyncConfig,
};
use naron_proto::{Backend, ClientEvent, ServerEvent, request};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingsTab {
    Accounts,
    Agents,
    Bridges,
    Editor,
    Keys,
    Look,
    ConversationUi,
    Sync,
    About,
}

impl SettingsTab {
    pub const ALL: [SettingsTab; 9] = [
        Self::Accounts,
        Self::Agents,
        Self::Bridges,
        Self::Editor,
        Self::Keys,
        Self::Look,
        Self::ConversationUi,
        Self::Sync,
        Self::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Accounts => "Accounts",
            Self::Agents => "Agents",
            Self::Bridges => "Bridges",
            Self::Editor => "Editor",
            Self::Keys => "Keys",
            Self::Look => "Look",
            Self::ConversationUi => "Conversation UI",
            Self::Sync => "Sync",
            Self::About => "About",
        }
    }

    /// Hash / CLI name (`settings-tab=`); `diagnostics` is the old name of About.
    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        if name == "conversation-ui" {
            return Some(Self::ConversationUi);
        }
        if name == "diagnostics" {
            return Some(Self::About);
        }
        Self::ALL
            .into_iter()
            .find(|t| t.label().eq_ignore_ascii_case(&name))
    }
}

/// Bridges -> Link type (`BridgeLinkType`; not persisted, like the web).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkType {
    Bridge,
    Claude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LogView {
    Events,
    Terminal,
    Crashes,
}

/// The open sheet: tab, drafts (web `useState` drafts) and transient inputs.
pub struct SettingsSheet {
    pub tab: SettingsTab,
    /// Close requested: the sheet plays its exit motion, then `sheet` becomes `None`.
    pub closing: bool,
    /// Which target the Bridges fields edit (`editingId`); Save makes it the active one.
    pub editing: String,
    pub targets: Vec<BridgeTarget>,
    /// Draft of `Settings::run_on_phone`.
    pub run_on_phone: bool,
    pub sync: SyncConfig,
    pub cloud: CloudConfig,
    pub palette: CustomPalette,
    pub editor: String,
    pub pair: String,
    deck_pair: Option<DeckPair>,
    pub rc_input: String,
    pub link_type: LinkType,
    /// The link type list is expanded (inline, so it never covers a native field).
    pub link_open: bool,
    pub url_error: String,
    pub auth_reply: String,
    pub log_view: Option<LogView>,
    /// The app's own crash log, read when its view opens.
    app_crashes: String,
    /// The Termux "Restore backup" menu is open over the sheet.
    restore_menu: bool,
    /// Terms of Service consent modal open over the sheet.
    tos_modal: Option<tos_modal::PendingTos>,
    /// Drafts for Direct API providers (Settings > Accounts).
    pub direct_api: settings::DirectApiSettings,
    direct_api_tab: naron_proto::direct_api::ApiProvider,
    /// In-flight "Test & fetch models" probe for Direct APIs.
    api_probe: Option<(
        naron_proto::direct_api::ApiProvider,
        naron_proto::direct_api::DirectApiProbe,
    )>,
    api_probe_status: Option<(naron_proto::direct_api::ApiProvider, Result<usize, String>)>,
    acrux_probe: Option<naron_proto::https::HttpsProbe>,
    pub(crate) acrux_checked: bool,
    pub(crate) acrux_available: bool,
    scroll_to_tab: bool,
    reset_scroll: bool,
    /// Native fields are mounted (not while the sheet moves: they can't follow the transform).
    fields_live: bool,
    /// Which agent's custom colour scheme Look shows (index into [`SCHEME_AGENTS`]).
    scheme_agent: usize,
    /// Search query in the Settings header; while non-empty, the sheet body shows matching items.
    pub query: String,
    /// Drafts for Settings > Agents.
    pub default_agent: Backend,
    pub agents: settings::AgentDefaults,
    /// Drafts for Settings > Keys.
    pub shortcuts: crate::keyboard::ShortcutOverrides,
    pub keys_error: String,
    /// Draft for Settings > Sync > Naron config in Git.
    pub config_host: crate::config_host::AppConfigSync,
}

struct DeckPair {
    client: PairClient,
    target: settings::Pairing,
    code: Option<String>,
    confirmed: bool,
}

/// The agents with their own colour scheme in the Custom theme.
const SCHEME_AGENTS: [Backend; 5] = [
    Backend::Agy,
    Backend::Claude,
    Backend::Codex,
    Backend::Kimi,
    Backend::Local,
];
/// Field labels of a scheme, in `settings::AgentScheme` order.
const SCHEME_LABELS: [&str; 10] = [
    "Accent 1", "Accent 2", "Accent 3", "Ink", "Fill 1", "Fill 2", "Fill 3", "Sky 1", "Sky 2",
    "Sky 3",
];

/// Bridge-backed settings state that persists across sheet open/close.
#[derive(Default)]
pub struct SettingsLive {
    pub auth_status: HashMap<Backend, bool>,
    pub version_info: Option<Value>,
    pub setup_running: bool,
    pub setup_logs: String,
    pub auth_running: bool,
    pub auth_backend: Option<Backend>,
    pub auth_url: String,
    pub auth_url_auto: Option<String>,
    pub auth_url_manual: Option<String>,
    pub auth_url_device: Option<String>,
    pub auth_device_code: Option<String>,
    pub auth_prompt: Option<String>,
    pub auth_logs: String,
    pub logs_events: String,
    pub logs_terminal: String,
    pub logs_crashes: String,
    pub terminal_log_enabled: bool,
    pub logs_loading: bool,
    pub termux_supported: bool,
    pub termux_applied: bool,
    pub termux_has_backup: bool,
    pub termux_has_previous: bool,
    pub termux_sync_paused: bool,
    pub termux_theme: Option<String>,
    pub termux_busy: bool,
    pub termux_log: String,
    pub pairing_uri: Option<String>,
    pub pairing_is_lan: bool,
    pub pairing_primary_url: Option<String>,
    pub pairing_token: Option<String>,
    /// Another device is asking this host to let it in.
    pub pair_code: Option<String>,
    /// `claude:rc_status` (PC bridges; Termux answers `bridge:error` and this stays `None`).
    pub claude_rc: Option<ClaudeRcStatus>,
    rc_status_req: Option<u64>,
    rc_start_req: Option<u64>,
    rc_stop_req: Option<u64>,
    lan_req: Option<u64>,
    pub sync_busy: bool,
    pub sync_log: String,
    sync_req: Option<u64>,
    /// (base branch, other branch) of a running `sync:merge_branch`.
    sync_branch: Option<(String, String)>,
    pub cloud_busy: bool,
    pub cloud_log: String,
    cloud_req: Option<u64>,
    /// (action, location name) of the running cloud request.
    cloud_job: (String, String),
    pub config_host_busy: bool,
    pub config_host_log: String,
    config_host_req: Option<u64>,
    toasts: Vec<String>,
}

impl SettingsLive {
    pub fn reset_for_target(&mut self) {
        *self = Self::default();
    }

    fn ingest_pairing_value(&mut self, p: &Value) {
        let s = |k: &str| {
            p.get(k)
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        };
        self.pairing_is_lan = p.get("isLan").and_then(Value::as_bool).unwrap_or(false);
        self.pairing_primary_url = s("primaryUrl");
        self.pairing_uri = s("pairingUri");
        self.pairing_token = s("token");
        self.pair_code = s("pairCode");
    }

    fn set_auth(&mut self, s: &naron_proto::sync::AuthStatus) {
        for b in Backend::ALL {
            self.auth_status.insert(b, s.get(b));
        }
    }

    /// Folds bridge events into the settings state (toasts are queued for the app).
    pub fn ingest(&mut self, events: &[ClientEvent]) {
        for ev in events {
            let ClientEvent::Event { event, req_id } = ev else {
                continue;
            };
            let req = *req_id;
            let is = |r: Option<u64>| req.is_some() && req == r;
            match event {
                ServerEvent::Hello(h) => {
                    self.auth_status
                        .extend(h.auth_status.iter().map(|(k, v)| (*k, *v)));
                    if h.version_info.is_some() {
                        self.version_info = h.version_info.clone();
                    }
                    self.termux_supported = h.platform != "win32";
                    if let Some(p) = &h.pairing {
                        self.ingest_pairing_value(p);
                    }
                }
                ServerEvent::AuthStatus(s) => self.set_auth(s),
                ServerEvent::AuthDone { ok, auth_status } => {
                    self.auth_running = false;
                    self.auth_prompt = None;
                    if *ok {
                        self.auth_device_code = None;
                    }
                    if let Some(s) = auth_status {
                        self.set_auth(s);
                    }
                    self.toasts.push(
                        if *ok {
                            "Sign-in complete"
                        } else {
                            "Sign-in finished (check the log)"
                        }
                        .into(),
                    );
                }
                ServerEvent::PairingInfo(p) => {
                    self.pairing_is_lan = p.is_lan;
                    self.pairing_primary_url =
                        Some(p.primary_url.clone()).filter(|s| !s.is_empty());
                    self.pairing_uri = Some(p.pairing_uri.clone()).filter(|s| !s.is_empty());
                    self.pairing_token = Some(p.token.clone()).filter(|s| !s.is_empty());
                }
                ServerEvent::ClaudeRc(rc) => {
                    self.claude_rc = Some(rc.clone());
                    if is(self.rc_start_req) {
                        self.toasts
                            .push("Starting Claude Remote Control on PC…".into());
                    } else if is(self.rc_stop_req) {
                        self.toasts.push("Stopped Claude Remote Control".into());
                    }
                }
                ServerEvent::SetupStarted(s) => {
                    self.setup_running = true;
                    let name = match s.target {
                        Some(Backend::Claude) => "Claude Code",
                        Some(Backend::Codex) => "OpenAI Codex CLI",
                        Some(Backend::Kimi) => "Kimi Code CLI",
                        _ => "Antigravity CLI",
                    };
                    self.setup_logs = format!(
                        "{} {name}…\n",
                        if s.update { "Updating" } else { "Installing" }
                    );
                }
                ServerEvent::SetupLog { text } => {
                    self.setup_logs.push_str(text);
                    trim_log(&mut self.setup_logs);
                }
                ServerEvent::SetupDone(d) => {
                    self.setup_running = false;
                    let ok = d.ok && d.available != Some(false);
                    self.toasts.push(if ok {
                        "Setup finished".into()
                    } else {
                        format!(
                            "Setup failed (code {})",
                            d.exit_code.map_or("?".into(), |c| c.to_string())
                        )
                    });
                }
                ServerEvent::SyncResult(r) => {
                    self.sync_busy = false;
                    self.sync_log = if r.log.is_empty() {
                        if r.ok {
                            "Done.".into()
                        } else {
                            "Sync failed.".into()
                        }
                    } else {
                        r.log.clone()
                    };
                    let a = &r.action;
                    self.toasts.push(if r.ok {
                        format!("Setup sync ({a}) complete")
                    } else {
                        format!("Setup sync ({a}) failed")
                    });
                }
                ServerEvent::SyncBranchResult(r) => {
                    self.sync_busy = false;
                    self.sync_log = if r.log.is_empty() {
                        if r.ok {
                            "Branch sync complete.".into()
                        } else {
                            "Branch sync failed.".into()
                        }
                    } else {
                        r.log.clone()
                    };
                    let (base, other) = self.sync_branch.take().unwrap_or_default();
                    let other = if other.is_empty() {
                        r.other_branch.clone()
                    } else {
                        other
                    };
                    self.toasts.push(if r.ok {
                        format!("Synced {base} ↔ {other}")
                    } else {
                        format!("Branch sync failed ({other})")
                    });
                }
                ServerEvent::SyncAllResult(r) => {
                    if !r.summary.is_empty() {
                        self.toasts.push(r.summary.clone());
                    }
                }
                ServerEvent::CloudResult(r) => self.cloud_done(r.ok, &r.log),
                ServerEvent::CloudInited(r) => self.cloud_done(r.ok, &r.log),
                ServerEvent::Error { message } if req.is_some() => {
                    if is(self.rc_status_req) {
                        self.claude_rc = None; // Termux: no Claude Remote Control
                    } else if is(self.rc_start_req) || is(self.rc_stop_req) {
                        self.toasts.push(if message.is_empty() {
                            "Could not start claude rc".into()
                        } else {
                            message.clone()
                        });
                    } else if is(self.lan_req) {
                        self.toasts.push(if message.is_empty() {
                            "Failed to enable LAN hosting".into()
                        } else {
                            message.clone()
                        });
                    } else if is(self.sync_req) {
                        self.sync_busy = false;
                        self.sync_branch = None;
                        self.sync_log = message.clone();
                        self.toasts.push(message.clone());
                    } else if is(self.cloud_req) {
                        self.cloud_busy = false;
                        self.cloud_log = message.clone();
                        self.toasts.push(message.clone());
                    } else if is(self.config_host_req) {
                        self.config_host_busy = false;
                        self.config_host_req = None;
                        self.config_host_log = message.clone();
                        self.toasts.push(message.clone());
                    }
                }
                ServerEvent::Other { kind, value } => match kind.as_str() {
                    "bridge:versions" => {
                        if let Some(v) = value.get("versionInfo") {
                            self.version_info = Some(v.clone());
                        }
                    }
                    "auth:started" => {
                        self.auth_running = true;
                        self.auth_backend = value
                            .get("backend")
                            .and_then(Value::as_str)
                            .and_then(Backend::parse)
                            .or(self.auth_backend);
                        self.auth_url.clear();
                        self.auth_url_auto = None;
                        self.auth_url_manual = None;
                        self.auth_url_device = None;
                        self.auth_device_code = None;
                        self.auth_prompt = None;
                        self.auth_logs = format!(
                            "Running {}…\n",
                            value
                                .get("command")
                                .and_then(Value::as_str)
                                .unwrap_or("auth")
                        );
                    }
                    "auth:url" => {
                        if let Some(url) = value
                            .get("url")
                            .and_then(Value::as_str)
                            .filter(|u| !u.is_empty())
                        {
                            self.auth_url = url.to_owned();
                            match value.get("kind").and_then(Value::as_str) {
                                Some("device") => self.auth_url_device = Some(url.to_owned()),
                                Some("auto") => self.auth_url_auto = Some(url.to_owned()),
                                _ => self.auth_url_manual = Some(url.to_owned()),
                            }
                            self.toasts
                                .push("Sign-in link ready: tap Open sign-in page".into());
                        }
                    }
                    "auth:device_code" => {
                        if let Some(code) = value
                            .get("code")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|c| !c.is_empty())
                        {
                            self.auth_device_code = Some(code.to_owned());
                            self.toasts
                                .push(format!("One-time code ready: {code}"));
                        }
                    }
                    "auth:prompt" => {
                        let p = value
                            .get("prompt")
                            .and_then(Value::as_str)
                            .filter(|p| matches!(*p, "theme" | "method" | "code" | "retry"));
                        if let Some(p) = p {
                            self.auth_prompt = Some(p.to_owned());
                            if p == "retry" {
                                self.auth_url.clear();
                                self.auth_url_auto = None;
                                self.auth_url_manual = None;
                            }
                        }
                    }
                    "auth:log" => {
                        if let Some(t) = value.get("text").and_then(Value::as_str) {
                            self.auth_logs.push_str(t);
                            trim_log(&mut self.auth_logs);
                        }
                    }
                    "auth:cancelled" => {
                        self.auth_running = false;
                        self.auth_prompt = None;
                        self.auth_device_code = None;
                    }
                    "logs:content" => {
                        self.logs_loading = false;
                        self.logs_events = value
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        self.logs_terminal = value
                            .get("terminal")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        self.logs_crashes = value
                            .get("crashes")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        self.terminal_log_enabled = value
                            .get("terminalLogEnabled")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        if let Some(v) = value.get("versionInfo").filter(|x| !x.is_null()) {
                            self.version_info = Some(v.clone());
                        }
                    }
                    "logs:terminal_state" => {
                        self.terminal_log_enabled = value
                            .get("terminalLogEnabled")
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                    }
                    "pair:request" => {
                        self.pair_code = value.get("code").and_then(Value::as_str).map(str::to_owned);
                        self.toasts.push("A device wants to pair: check its code in Bridges".into());
                    }
                    "pair:ended" => {
                        if let Some(p) = value.get("pairing") {
                            self.ingest_pairing_value(p);
                        }
                        self.pair_code = None;
                        let linked = value.get("linked").and_then(Value::as_bool).unwrap_or(false);
                        self.toasts.push(if linked { "Device paired" } else { "Pairing ended without linking" }.into());
                    }
                    "pair:forgotten" => self.toasts.push("Forgot every paired device".into()),
                    "bridge:lan_enabling" => {
                        if let Some(p) = value.get("pairing") {
                            self.ingest_pairing_value(p);
                            self.toasts
                                .push("LAN hosting enabled — restarting bridge with token…".into());
                        }
                    }
                    "termux:appearance_status" | "termux:appearance_result" => {
                        self.termux_busy = false;
                        if let Some(v) = value.get("supported").and_then(Value::as_bool) {
                            self.termux_supported = v;
                        }
                        self.termux_applied = value
                            .get("applied")
                            .and_then(Value::as_bool)
                            .unwrap_or(self.termux_applied);
                        self.termux_has_backup = value
                            .get("hasBackup")
                            .and_then(Value::as_bool)
                            .unwrap_or(self.termux_has_backup);
                        self.termux_has_previous = value.get("backups").and_then(Value::as_array)
                            .is_some_and(|backups| backups.iter().any(|backup| backup["id"] == "previous"));
                        self.termux_sync_paused = value["syncPaused"].as_bool().unwrap_or(false);
                        self.termux_theme = value
                            .get("theme")
                            .and_then(Value::as_str)
                            .map(str::to_owned);
                        if let Some(log) = value.get("log").and_then(Value::as_str) {
                            self.termux_log = log.to_owned();
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }

    fn cloud_done(&mut self, ok: bool, log: &str) {
        self.cloud_busy = false;
        let (action, name) = std::mem::take(&mut self.cloud_job);
        self.cloud_log = if !log.is_empty() {
            log.to_owned()
        } else if ok {
            if action == "init" {
                "Repository initialized.".into()
            } else {
                "Synced.".into()
            }
        } else {
            format!("Cloud {action} failed.")
        };
        self.toasts.push(match (ok, action.as_str()) {
            (true, "init") => format!("Initialized cloud repo ({name})"),
            (true, _) => format!("Cloud {action} complete ({name})"),
            (false, _) => format!("Cloud {action} failed ({name})"),
        });
    }
}

fn trim_log(s: &mut String) {
    if s.len() > 6000 {
        let mut cut = s.len() - 6000;
        while !s.is_char_boundary(cut) {
            cut += 1;
        }
        *s = s[cut..].to_owned();
    }
}

fn valid_hex(s: &str) -> Option<Color32> {
    let h = s.trim().strip_prefix('#')?;
    (h.len() == 6)
        .then(|| u32::from_str_radix(h, 16).ok())
        .flatten()
        .map(theme::hex)
}

/// `Date.now().toString(36)`.
fn time36() -> String {
    let mut n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let mut out = Vec::new();
    while n > 0 {
        out.push(b"0123456789abcdefghijklmnopqrstuvwxyz"[(n % 36) as usize]);
        n /= 36;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

// =============================================================================================
// App wiring
// =============================================================================================

impl NaronApp {
    pub(crate) fn open_settings(&mut self, tab: SettingsTab) {
        self.dismiss_drawer();
        self.composer.close_popups();
        if self.conn.status() == Status::Connected {
            if tab == SettingsTab::Look {
                self.conn.send(request::termux_appearance_status());
            }
            self.settings_live.rc_status_req = self.conn.send(request::claude_rc_status());
        }
        let s = &self.settings;
        self.sheet = Some(SettingsSheet {
            tab,
            closing: false,
            editing: s.active_target.clone(),
            targets: s.targets.clone(),
            run_on_phone: s.run_on_phone,
            sync: settings::ensure_sync_targets(&s.sync),
            cloud: settings::ensure_cloud_locations(&s.cloud),
            palette: s.custom_palette.clone(),
            editor: s.editor_pref.clone(),
            pair: String::new(),
            deck_pair: None,
            rc_input: String::new(),
            link_type: LinkType::Bridge,
            link_open: false,
            url_error: String::new(),
            auth_reply: String::new(),
            log_view: None,
            app_crashes: String::new(),
            restore_menu: false,
            tos_modal: None,
            direct_api: s.direct_api.clone(),
            direct_api_tab: naron_proto::direct_api::ApiProvider::from_backend(s.agent),
            api_probe: None,
            api_probe_status: None,
            acrux_probe: None,
            acrux_checked: false,
            acrux_available: false,
            scroll_to_tab: true,
            reset_scroll: true,
            fields_live: false,
            scheme_agent: SCHEME_AGENTS
                .iter()
                .position(|b| *b == s.agent)
                .unwrap_or(0),
            query: String::new(),
            default_agent: s.agent,
            agents: {
                let mut agents = s.agents.clone();
                if agents.title_prompt.trim().is_empty() {
                    agents.title_prompt = naron_core::title::DEFAULT_TITLE_PROMPT.to_owned();
                }
                agents
            },
            shortcuts: s.shortcuts.clone(),
            keys_error: String::new(),
            config_host: s.config_host.clone(),
        });
    }

    /// Closes the sheet (Cancel: drafts are dropped); it sinks out, then unmounts.
    pub(crate) fn close_sheet(&mut self, ctx: &egui::Context) {
        if let Some(s) = self.sheet.as_mut() {
            s.closing = true;
            s.deck_pair = None;
        }
        self.save_if_due(ctx, true);
    }

    /// Every frame (lib.rs): bridge events -> settings state, toasts, `syncDefaults`, LAN token,
    /// setup availability, the delayed Claude `/login`.
    pub(crate) fn ingest_settings(&mut self, events: &[ClientEvent]) {
        self.settings_live.ingest(events);
        for ev in events {
            let ClientEvent::Event { event, req_id } = ev else {
                continue;
            };
            match event {
                ServerEvent::Hello(h) => {
                    if let Some(sd) = &h.sync_defaults
                        && self.settings.adopt_sync_defaults(sd)
                    {
                        self.mark_dirty();
                    }
                    if self.settings_live.claude_rc.is_none() {
                        self.settings_live.rc_status_req =
                            self.conn.send(request::claude_rc_status());
                    }
                }
                ServerEvent::SetupDone(d) => {
                    if let (Some(avail), Some(h)) = (d.available, self.conn.hello.as_mut()) {
                        h.available.insert(d.target, avail);
                    }
                }
                ServerEvent::Other { kind, .. }
                    if kind == "bridge:lan_enabling" && *req_id == self.settings_live.lan_req =>
                {
                    if let Some(tok) = self.settings_live.pairing_token.clone() {
                        let id = self.settings.active_target.clone();
                        if let Some(t) = self.settings.target_mut(&id) {
                            t.token = tok;
                            self.mark_dirty();
                        }
                    }
                }
                ServerEvent::ConfigHostResult(r)
                    if req_id.is_some() && *req_id == self.settings_live.config_host_req =>
                {
                    self.settings_live.config_host_busy = false;
                    self.settings_live.config_host_req = None;
                    if r.action == "pull" && r.ok {
                        match r
                            .content
                            .as_deref()
                            .ok_or_else(|| "Bridge returned empty config payload.".to_owned())
                            .and_then(crate::config_host::PortableSettings::from_json)
                        {
                            Ok(portable) => {
                                portable.apply_to(&mut self.settings);
                                self.apply_reloaded_settings();
                                self.settings_live.config_host_log = r.message.clone();
                                self.toast(r.message.clone());
                            }
                            Err(err) => {
                                self.settings_live.config_host_log = err.clone();
                                self.toast(err);
                            }
                        }
                    } else {
                        self.settings_live.config_host_log = r.message.clone();
                        self.toast(r.message.clone());
                    }
                }
                _ => {}
            }
        }
        for t in std::mem::take(&mut self.settings_live.toasts) {
            self.toast(t);
        }
    }

    pub(crate) fn start_auth(&mut self, backend: Backend) {
        if backend == Backend::Local {
            self.toast("Local LLM needs no login");
            return;
        }
        let l = &mut self.settings_live;
        l.auth_running = true;
        l.auth_backend = Some(backend);
        l.auth_url.clear();
        l.auth_url_auto = None;
        l.auth_url_manual = None;
        l.auth_url_device = None;
        l.auth_device_code = None;
        l.auth_prompt = None;
        l.auth_logs = format!("Starting {} sign-in…\n", backend.as_str());
        self.conn.send(request::auth_start(backend));
    }

    pub(crate) fn send_termux_appearance(&mut self, sync_only: bool) {
        self.settings_live.termux_busy = !sync_only;
        // Resolve the target palette immediately (no backdrop spring lag, no stale frame palette).
        let mut target_bg = crate::backdrop::Backdrop::new(
            crate::agent_of(self.settings.agent),
            self.settings.active().link(),
        );
        target_bg.set_theme(self.settings.theme, &self.settings.custom_palette, true);
        target_bg.set_follow_agent(self.settings.follow_agent, true);
        let pal = Palette::resolve(self.settings.theme, &self.settings.custom_palette, |i| target_bg.token(i));
        let hex = |c: Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
        let (bg, fg) = crate::theme::work_area_colors(&pal);
        let pal_json = serde_json::json!({
            "bg": hex(bg),
            "fg": hex(fg),
            "accent": hex(pal.agent[0]),
            "accent2": hex(pal.agent[1]),
            "accent3": hex(pal.agent[2]),
        });
        self.conn.send(request::termux_appearance_apply(
            self.settings.theme.id(),
            self.settings.agent.as_str(),
            Some(pal_json),
            sync_only,
        ));
    }

    fn connected(&self) -> bool {
        self.conn.status() == Status::Connected
    }

    fn copy(&mut self, ctx: &egui::Context, text: &str, label: &str) {
        platform::copy_to_clipboard(ctx, text);
        self.toast(format!("Copied {label}"));
    }

    fn fx_tokens(&self, pal: &Palette) -> fx::Tokens {
        let c = &self.settings.custom_palette;
        let custom = valid_hex(&c.surface).zip(valid_hex(&c.bg));
        fx::Tokens::resolve(self.settings.theme, pal, custom)
    }

    /// web `describeSelectedModel(..).shortModel`.
    fn account_model(&self, b: Backend) -> String {
        let id = self.composer.selected_model(b, None).to_owned();
        if let Some(m) = self
            .conn
            .hello
            .as_ref()
            .and_then(|h| h.models.get(&b))
            .and_then(|ms| ms.iter().find(|m| m.id == id))
            .filter(|m| !m.name.is_empty())
        {
            return m.name.clone();
        }
        crate::composer::fallback_models_for(b)
            .iter()
            .find(|m| m.id == id)
            .map_or(id, |m| m.label.to_owned())
    }

    fn active_cwd(&self) -> Option<String> {
        let cwd = self
            .active_session
            .as_ref()
            .and_then(|id| self.conn.sessions.iter().find(|s| &s.id == id))
            .map(|s| s.cwd.clone())
            .filter(|c| !c.is_empty());
        cwd.or_else(|| {
            Some(self.settings.active().default_workspace.clone()).filter(|c| !c.is_empty())
        })
    }

    // ---------------------------------------------------------------------------------------
    // Sheet frame: scrim, presence, scrolling backdrop, sticky header, body
    // ---------------------------------------------------------------------------------------

    pub(crate) fn settings_sheet(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        safe: Rect,
        pal: &Palette,
    ) {
        let Some(mut s) = self.sheet.take() else {
            return;
        };
        let open = !s.closing;
        let scrim = fx::presence(ctx, Id::unique("settings-scrim"), open, Motion::Scrim);
        let p = fx::presence(
            ctx,
            Id::unique("settings-sheet-presence"),
            open,
            Motion::Sheet,
        );
        if !p.mounted {
            return; // exit finished: unmounted
        }
        s.fields_live = open && !p.animating && !s.restore_menu && s.tos_modal.is_none();
        let fxc = fx::Fx::of(ctx);

        // .modal-backdrop (scrim-in 220 ms; fades on exit)
        let scrim_alpha = if p.exiting { p.opacity } else { scrim.opacity };
        let dim = egui::Area::new(Id::unique("settings-scrim-area"))
            .order(egui::Order::Middle)
            .fixed_pos(screen.min)
            .show(ctx, |ui| {
                let (r, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
                ui.painter()
                    .rect_filled(r, 0.0, pal.scrim.gamma_multiply(scrim_alpha));
                resp
            });
        let mut close = dim.inner.clicked() && open;

        let area_id = Id::unique("settings-sheet-area");
        let layer = egui::LayerId::new(egui::Order::Foreground, area_id);
        ctx.set_transform_layer(layer, p.transform(screen));
        let sheet_alpha = if p.exiting {
            p.opacity
        } else {
            p.opacity * scrim.opacity
        };
        let tokens = self.fx_tokens(pal);
        let env = fx::Env {
            t: &tokens,
            frost: None,
            busy: false,
            launching: false,
            fx: fxc,
        };

        // .modal-sheet geometry: phone = margin-top max(8dvh, safe-top), min-height fills to bottom;
        // desktop/landscape >= 900px = margin: 6dvh auto, min-height: 0.
        let wide_sheet = screen.width() >= 900.0;
        let v_margin = screen.height() * if wide_sheet { 0.06 } else { 0.08 };
        let abs_top = screen.top() + v_margin.max(safe.top() - screen.top());
        let view = Rect::from_min_max(pos2(screen.left(), safe.top()), screen.max);
        let sheet_w = screen.width().min(520.0);
        let x0 = screen.center().x - sheet_w / 2.0;
        let min_h = if wide_sheet { 0.0 } else { screen.bottom() - abs_top };
        let bottom_pad = (screen.bottom() - safe.bottom()).max(32.0);
        let h_mem = Id::unique("settings-sheet-height");
        let prev_h: f32 = ctx.data(|d| d.get_temp(h_mem)).unwrap_or(min_h);

        egui::Area::new(area_id)
            .order(egui::Order::Foreground)
            .fixed_pos(view.min)
            .constrain(false)
            .show(ctx, |ui| {
                ui.set_opacity(sheet_alpha);
                ui.scope_builder(UiBuilder::new().max_rect(view), |ui| {
                    // Prevent rubber-band overscroll so the user cannot pull past the bottom of the sheet.
                    ui.spacing_mut().scroll.kinetic.rubber_band = false;
                    let header_h = 121.0;
                    let mut header_top = abs_top.max(view.top());
                    let mut scroll = egui::ScrollArea::vertical()
                        .id_salt("settings-backdrop-scroll")
                        .auto_shrink([false, false])
                        .max_height(view.height());
                    if s.reset_scroll {
                        scroll = scroll.vertical_scroll_offset(0.0);
                        s.reset_scroll = false;
                    }
                    scroll.show_viewport(ui, |ui, _viewport| {
                        Self::keyboard_scroll(ui);
                        let origin = ui.min_rect().min;
                        let sheet_top = origin.y + (abs_top - view.top());
                        header_top = sheet_top.max(view.top());
                        // outside the sheet = the backdrop: tap closes
                        let bg = ui.interact(
                            Rect::from_min_size(
                                origin,
                                vec2(view.width(), prev_h + sheet_top - origin.y),
                            ),
                            Id::unique("settings-backdrop-hit"),
                            Sense::click(),
                        );
                        let sheet_rect =
                            Rect::from_min_size(pos2(x0, sheet_top), vec2(sheet_w, prev_h));
                        let swallow = ui.interact(
                            sheet_rect,
                            Id::unique("settings-sheet-hit"),
                            Sense::click(),
                        );
                        if bg.clicked() && !swallow.hovered() && open {
                            close = true;
                        }
                        fx::floating(ui.painter(), sheet_rect, Floating::ModalSheet, &env);

                        // .modal-sheet-body: padding 12 16 max(32, safe-bottom); gap 16
                        let header_bottom = header_top + header_h;
                        let body_top = sheet_top + header_h + 12.0;
                        let body_rect = Rect::from_min_max(
                            pos2(x0 + 16.0, body_top),
                            pos2(x0 + sheet_w - 16.0, body_top + 100_000.0),
                        );
                        let body =
                            ui.scope_builder(UiBuilder::new().max_rect(body_rect), |ui| {
                                let clip = ui.clip_rect().intersect(Rect::from_min_max(
                                    pos2(f32::NEG_INFINITY, header_bottom),
                                    pos2(f32::INFINITY, f32::INFINITY),
                                ));
                                ui.set_clip_rect(clip);
                                ui.set_width(body_rect.width());
                                ui.spacing_mut().item_spacing = vec2(8.0, 16.0);
                                self.sheet_body(ui, &mut s, pal);
                            });
                        let content_h =
                            header_h + 12.0 + body.response.rect.height() + bottom_pad;
                        let h = content_h.max(min_h);
                        if (h - prev_h).abs() > 0.5 {
                            ui.ctx().data_mut(|d| d.insert_temp(h_mem, h));
                            ui.ctx().request_repaint();
                        }
                        ui.allocate_rect(
                            Rect::from_min_size(
                                origin,
                                vec2(view.width(), sheet_top - origin.y + h),
                            ),
                            Sense::hover(),
                        );
                    });

                    // Paint the sticky header outside the ScrollArea so it never inflates
                    // the scroll content height when scrolled down.
                    let header =
                        Rect::from_min_size(pos2(x0, header_top), vec2(sheet_w, header_h));
                    if self.sheet_header(ui, &mut s, header, &env, pal) {
                        close = true;
                    }
                });
            });
        if open {
            self.restore_menu(ctx, screen, &mut s, &env, pal);
            self.tos_modal(ctx, screen, &mut s, &env, pal);
        }
        if close {
            s.closing = true;
            self.save_if_due(ctx, true);
        }
        self.sheet = Some(s);
    }

    /// `.modal-sheet-top`: handle, title, close button, tab strip. Returns "close".
    fn sheet_header(
        &mut self,
        ui: &mut Ui,
        s: &mut SettingsSheet,
        rect: Rect,
        env: &fx::Env<'_>,
        pal: &Palette,
    ) -> bool {
        let painter = ui.painter().clone();
        // swallow taps on the header background
        ui.interact(rect, Id::unique("settings-header-hit"), Sense::click());
        fx::sheet_header(&painter, rect, env);
        // .sheet-handle 40x4
        painter.rect_filled(
            Rect::from_center_size(pos2(rect.center().x, rect.top() + 14.0), vec2(40.0, 4.0)),
            2.0,
            pal.border_strong,
        );
        // .modal-head (44 tall): .modal-title + close .btn-ghost.btn-icon
        let head = Rect::from_min_size(
            pos2(rect.left() + 16.0, rect.top() + 24.0),
            vec2(rect.width() - 32.0, 44.0),
        );
        let title =
            TextStyle::new(Family::Display, Weight::W700, 20.0).galley(ui, "Settings", pal.text);
        let title_w = title.size().x;
        painter.galley(
            pos2(head.left(), head.center().y - title.size().y / 2.0),
            title,
            pal.text,
        );
        let close_r = Rect::from_min_size(pos2(head.right() - 44.0, head.top()), vec2(44.0, 44.0));
        let search_r = Rect::from_min_max(
            pos2(head.left() + title_w + 12.0, head.center().y - 18.0),
            pos2(close_r.left() - 8.0, head.center().y + 18.0),
        );
        if let Some(target_tab) = search::header_field(ui, search_r, &mut s.query, s.fields_live, pal) {
            s.tab = target_tab;
            s.query.clear();
            s.scroll_to_tab = true;
            s.reset_scroll = true;
        }
        let resp = ui.interact(close_r, Id::unique("settings-close"), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Close settings"));
        let hot = resp.hovered() || resp.is_pointer_button_down_on();
        if hot {
            painter.rect_filled(close_r, 8.0, pal.surface_raised);
        }
        paint_icon(
            &painter,
            Icon::Close,
            close_r.center(),
            18.0,
            if hot { pal.text } else { pal.text_secondary },
        );
        let close = resp.clicked();

        // .settings-tabs: margin 0 -16, padding 4 16 0, gap 4, scrolls sideways
        let strip = Rect::from_min_size(
            pos2(rect.left(), rect.top() + 76.0),
            vec2(rect.width(), 36.0),
        );
        ui.scope_builder(UiBuilder::new().max_rect(strip), |ui| {
            ui.set_clip_rect(strip.intersect(ui.clip_rect()));
            egui::ScrollArea::horizontal()
                .id_salt("settings-tabs")
                .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                        ui.add_space(12.0); // 16 padding - 4 item spacing
                        for tab in SettingsTab::ALL {
                            ui.add_space(0.0);
                            let selected = s.tab == tab;
                            let r = settings_tab(ui, pal, tab.label(), selected);
                            if selected && s.scroll_to_tab {
                                if !ui.clip_rect().contains_rect(r.rect) {
                                    r.scroll_to_me_animation(None, egui::style::ScrollAnimation::none());
                                }
                                s.scroll_to_tab = false;
                            }
                            if r.clicked() && !selected {
                                s.tab = tab;
                                s.query.clear();
                                s.link_open = false;
                                s.reset_scroll = true;
                                if tab == SettingsTab::Look && self.connected() {
                                    self.conn.send(request::termux_appearance_status());
                                }
                            }
                        }
                        ui.add_space(12.0);
                    });
                });
        });
        close
    }

    fn sheet_body(&mut self, ui: &mut Ui, s: &mut SettingsSheet, pal: &Palette) {
        if !s.query.trim().is_empty() {
            if let Some(target_tab) = search::results(ui, &s.query, pal) {
                s.tab = target_tab;
                s.query.clear();
                s.scroll_to_tab = true;
                s.reset_scroll = true;
            }
            return;
        }
        match s.tab {
            SettingsTab::Accounts => self.accounts_tab(ui, s, pal),
            SettingsTab::Agents => self.agents_tab(ui, s, pal),
            SettingsTab::Bridges => self.bridges_tab(ui, s, pal),
            SettingsTab::Editor => self.editor_tab(ui, s, pal),
            SettingsTab::Keys => self.keys_tab(ui, s, pal),
            SettingsTab::Look => self.look_tab(ui, s, pal),
            SettingsTab::ConversationUi => self.conversation_ui_tab(ui, pal),
            SettingsTab::Sync => self.sync_tab(ui, s, pal),
            SettingsTab::About => self.about_tab(ui, s, pal),
        }
        if !matches!(s.tab, SettingsTab::Accounts | SettingsTab::ConversationUi | SettingsTab::About) {
            // .modal-actions with subtle top divider
            ui.add_space(4.0);
            let sep_y = ui.cursor().top();
            ui.painter().hline(ui.available_rect_before_wrap().x_range(), sep_y, Stroke::new(1.0, pal.border));
            ui.add_space(12.0);
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
            let ctx = ui.ctx().clone();
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(row)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                    if btn(ui, pal, Kind::Secondary, Size::Md, None, "Cancel", true).clicked() {
                        s.closing = true;
                    }
                    if btn(
                        ui,
                        pal,
                        Kind::Primary,
                        Size::Md,
                        None,
                        "Save settings",
                        true,
                    )
                    .clicked()
                    {
                        self.save_sheet(s, &ctx);
                    }
                },
            );
            ui.add_space(8.0);
        }
    }

    /// web `handleSave`: validate the edited URL, then apply every draft and close.
    fn save_sheet(&mut self, s: &mut SettingsSheet, ctx: &egui::Context) {
        let url = s
            .targets
            .iter()
            .find(|t| t.id == s.editing)
            .map(|t| t.url.trim().to_owned())
            .unwrap_or_default();
        let lower = url.to_ascii_lowercase();
        let ok = ["http://", "https://"]
            .iter()
            .any(|p| lower.starts_with(p) && url.len() > p.len());
        if !ok {
            s.url_error = "Enter a full URL starting with http:// or https:// (e.g. https://100.64.0.12:8787).".into();
            s.tab = SettingsTab::Bridges; // the error shows under Bridge URL
            s.scroll_to_tab = true;
            return;
        }
        if let Err(err) = crate::keyboard::shortcuts::apply(&s.shortcuts) {
            s.keys_error = err;
            s.tab = SettingsTab::Keys;
            s.scroll_to_tab = true;
            return;
        }
        s.keys_error.clear();
        let mut next = Settings {
            targets: s.targets.clone(),
            active_target: s.editing.clone(),
            run_on_phone: s.run_on_phone,
            ..Settings::default()
        };
        next.repair();
        if next.active_target != self.settings.active_target {
            self.settings_live.reset_for_target();
        }
        self.settings.targets = next.targets;
        self.settings.active_target = next.active_target;
        self.settings.run_on_phone = s.run_on_phone;
        self.settings.sync = settings::clean_sync(&s.sync);
        self.settings.cloud = settings::clean_cloud(&s.cloud);
        self.conn.send(self.settings.sync.configure_request());
        self.conn.send(self.settings.cloud.configure_request());
        apply_palette(&mut self.settings.custom_palette, &s.palette);
        let ed = s.editor.trim();
        self.settings.editor_pref = if ed.is_empty() {
            "auto".into()
        } else {
            ed.to_owned()
        };
        self.settings.agent = s.default_agent;
        let mut agents = s.agents.clone();
        agents.clean();
        for b in Backend::ALL {
            if let Some(m) = agents.default_model(b) {
                self.composer.set_model_pref(b, m);
            }
        }
        let active_model = self.composer.selected_model(self.settings.agent, None).to_owned();
        self.composer.effort_pref = agents.effective_effort(&active_model).to_owned();
        let fallback_mode = self.composer.mode_pref.clone();
        self.composer.mode_pref = agents.effective_mode(self.settings.agent, &fallback_mode).to_owned();
        self.settings.agents = agents;
        self.settings.shortcuts = crate::keyboard::shortcuts::clean(&s.shortcuts);
        crate::keyboard::set_shortcuts(&self.settings.shortcuts);
        let mut ch = s.config_host.clone();
        ch.clean();
        self.settings.config_host = ch;
        self.mark_dirty();
        self.save_if_due(ctx, true);
        self.toast("Saved settings");
        s.closing = true;
    }

    // ---------------------------------------------------------------------------------------
    // Accounts
    // ---------------------------------------------------------------------------------------

    fn accounts_tab(&mut self, ui: &mut Ui, s: &mut SettingsSheet, pal: &Palette) {
        let connected = self.connected();
        let ctx = ui.ctx().clone();
        section_head(
            ui,
            pal,
            Tone::Edit,
            Icon::Shield,
            "Agent accounts (Sign in)",
            None,
        );

        // .auth-list
        col(ui, 8.0, |ui| {
            for (b, name) in [
                (Backend::Agy, "Antigravity (agy)"),
                (Backend::Claude, "Claude Code"),
                (Backend::Codex, "OpenAI Codex"),
                (Backend::Kimi, "Kimi Code"),
            ] {
                let signed_in = self
                    .settings_live
                    .auth_status
                    .get(&b)
                    .copied()
                    .unwrap_or(false);
                let running =
                    self.settings_live.auth_running && self.settings_live.auth_backend == Some(b);
                let info = self
                    .settings_live
                    .version_info
                    .as_ref()
                    .and_then(|v| v.get("agents"))
                    .and_then(|a| a.get(b.as_str()));
                let installed = info
                    .and_then(|i| i.get("installed"))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let ver = info
                    .and_then(|i| i.get("version"))
                    .and_then(Value::as_str)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned);
                let model = self.account_model(b);
                let row = AuthRow {
                    b,
                    name,
                    signed_in,
                    running,
                    installed,
                    ver,
                    model,
                };
                let setup_ok = connected && !self.settings_live.setup_running;
                let auth_ok = connected && !self.settings_live.auth_running;
                match auth_row(ui, pal, &row, setup_ok, auth_ok) {
                    Some(AuthAction::Setup) => {
                        self.request_tos_or_run(
                            s,
                            crate::tos::TosSubject::Cli(b),
                            crate::tos::TosAction::InstallCli {
                                backend: b,
                                update: installed,
                            },
                        );
                    }
                    Some(AuthAction::SignIn) if b == Backend::Kimi => {
                        self.switch_backend(b);
                        self.active_tab = crate::ViewTab::Shell;
                        self.show_agent_tui = true;
                        self.sheet = None;
                    }
                    Some(AuthAction::SignIn) => self.start_auth(b),
                    None => {}
                }
            }
        });

        if self.settings_live.setup_running || !self.settings_live.setup_logs.is_empty() {
            pbox(ui, pal, |ui| {
                field_label(
                    ui,
                    pal,
                    if self.settings_live.setup_running {
                        "Installing / updating…"
                    } else {
                        "Last install / update"
                    },
                );
                pre(
                    ui,
                    pal,
                    "setup-log",
                    &self.settings_live.setup_logs,
                    280.0,
                    11.0,
                );
            });
        }

        let l = &self.settings_live;
        if l.auth_running || !l.auth_url.is_empty() || !l.auth_logs.is_empty() || l.auth_device_code.is_some() {
            let mut act = None;
            pbox(ui, pal, |ui| {
                let l = &self.settings_live;
                let device_code = l.auth_device_code.clone();
                let is_device_auth = l.auth_url_device.is_some() || device_code.is_some();
                if let Some(code) = &device_code {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                        let code_g = TextStyle::web(Family::Mono, Weight::W700, 16.0)
                            .tracking(0.08)
                            .galley(ui, code, pal.text);
                        let pad = vec2(12.0, 6.0);
                        let (cr, _) = ui.allocate_exact_size(code_g.size() + pad * 2.0, Sense::hover());
                        ui.painter().rect(
                            cr,
                            8.0,
                            pal.surface_raised,
                            Stroke::new(1.0, pal.agent_line),
                            egui::StrokeKind::Inside,
                        );
                        ui.painter().galley(cr.min + pad, code_g, pal.text);
                        if btn(ui, pal, Kind::Primary, Size::Sm, Some(Icon::Copy), "Copy code", true)
                            .clicked()
                        {
                            act = Some(("copy_code", code.clone()));
                        }
                    });
                }
                if !l.auth_url.is_empty() {
                    let prefer_auto = self.settings.active().is_this_phone();
                    let primary = l
                        .auth_url_device
                        .clone()
                        .or_else(|| {
                            if prefer_auto {
                                l.auth_url_auto.clone().or(l.auth_url_manual.clone())
                            } else {
                                l.auth_url_manual.clone().or(l.auth_url_auto.clone())
                            }
                        })
                        .unwrap_or_else(|| l.auth_url.clone());
                    let primary_is_device = Some(&primary) == l.auth_url_device.as_ref();
                    let secondary = if primary_is_device {
                        None
                    } else if Some(&primary) == l.auth_url_auto.as_ref() {
                        l.auth_url_manual.clone()
                    } else {
                        l.auth_url_auto.clone()
                    };
                    let primary_is_manual = !primary_is_device && Some(&primary) == l.auth_url_manual.as_ref();
                    let secondary_is_manual = secondary.is_some() && secondary == l.auth_url_manual;
                    actions(ui, |ui| {
                        if btn(
                            ui,
                            pal,
                            Kind::Primary,
                            Size::Sm,
                            None,
                            "Open sign-in page",
                            true,
                        )
                        .clicked()
                        {
                            platform::open_url(&ctx, &primary);
                        }
                        if btn(ui, pal, Kind::Secondary, Size::Sm, None, "Copy link", true)
                            .clicked()
                        {
                            act = Some(("copy", primary.clone()));
                        }
                        if let Some(sec) = &secondary {
                            let label = if secondary_is_manual {
                                "Use a code instead"
                            } else {
                                "Auto sign-in link"
                            };
                            if btn(ui, pal, Kind::Ghost, Size::Sm, None, label, true).clicked() {
                                platform::open_url(&ctx, sec);
                            }
                        }
                    });
                    hint(
                        ui,
                        pal,
                        if primary_is_device {
                            "Copy the one-time code above, open the sign-in page, and enter it. Naron finishes automatically."
                        } else if primary_is_manual {
                            "After signing in, copy the code the page shows and paste it below."
                        } else {
                            "Sign in in the browser; Naron finishes the login automatically."
                        },
                    );
                }
                if !l.auth_logs.is_empty() {
                    pre(ui, pal, "auth-log", &l.auth_logs.clone(), 140.0, 12.0);
                }
                let l = &self.settings_live;
                if l.auth_running
                    && let Some(b) = l.auth_backend.filter(|b| *b != Backend::Local)
                {
                    let prompt = l.auth_prompt.clone();
                    // .auth-inline-form
                    inline_form(ui, |ui, w| {
                        if b == Backend::Claude
                            && let Some(p) = prompt.as_deref().filter(|p| *p != "code")
                        {
                            let label = match p {
                                "theme" => "Use default theme",
                                "method" => "Use Claude subscription",
                                _ => "Retry Claude sign-in",
                            };
                            if btn(ui, pal, Kind::Secondary, Size::Sm, None, label, true).clicked()
                            {
                                act = Some(("prompt", String::new()));
                            }
                        }
                        if !is_device_auth && (b != Backend::Claude || prompt.as_deref() == Some("code")) {
                            let send_w = btn_width(ui, Size::Sm, None, "Send");
                            let stop_w = btn_width(ui, Size::Sm, None, "Stop");
                            let field_w = (w - send_w - stop_w - 16.0).max(60.0);
                            let out = ui
                                .allocate_ui(vec2(field_w, 44.0), |ui| {
                                    input(
                                        ui,
                                        pal,
                                        s.fields_live,
                                        "auth-code",
                                        &mut s.auth_reply,
                                        "Paste auth code (if prompted)…",
                                        FieldKind::Secret,
                                        true,
                                    )
                                })
                                .inner;
                            let can = !s.auth_reply.trim().is_empty();
                            if (btn(ui, pal, Kind::Secondary, Size::Sm, None, "Send", can)
                                .clicked()
                                || out.submitted)
                                && can
                            {
                                act = Some(("code", s.auth_reply.trim().to_owned()));
                                s.auth_reply.clear();
                            }
                        }
                        if btn(ui, pal, Kind::Ghost, Size::Sm, None, "Stop", true).clicked() {
                            act = Some(("stop", String::new()));
                        }
                    });
                    let _ = b;
                }
            });
            if let Some((what, text)) = act {
                let b = self.settings_live.auth_backend.unwrap_or(Backend::Claude);
                match what {
                    "copy" => self.copy(&ctx, &text, "Sign-in link"),
                    "copy_code" => self.copy(&ctx, &text, "One-time code"),
                    "prompt" | "code" => {
                        self.settings_live.auth_prompt = None;
                        self.conn.send(request::auth_input(b, &text));
                    }
                    _ => {
                        self.settings_live.auth_running = false;
                        self.settings_live.auth_prompt = None;
                        self.settings_live.auth_device_code = None;
                        self.conn.send(request::auth_cancel(b));
                    }
                }
            }
        }

        // Direct HTTPS API linking (standalone, no bridge or CLI needed)
        self.direct_api_section(ui, s, pal);
    }

    // ---------------------------------------------------------------------------------------
    // Bridges
    // ---------------------------------------------------------------------------------------

    fn bridges_tab(&mut self, ui: &mut Ui, s: &mut SettingsSheet, pal: &Palette) {
        let ctx = ui.ctx().clone();
        let connected = self.connected();
        if !s.targets.iter().any(|t| t.id == s.editing) {
            s.editing = s
                .targets
                .first()
                .map(|t| t.id.clone())
                .unwrap_or_else(|| settings::PHONE_ID.into());
        }
        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Exec,
                Icon::Laptop,
                "Where agents run",
                Some("On this phone in Termux, or on a computer running Naron's bridge"),
            );
            let cur = if s.run_on_phone { 0 } else { 1 };
            if let Some(i) = segmented(ui, pal, "run-where", &["This phone (Termux)", "A PC bridge"], cur) {
                s.run_on_phone = i == 0;
                let home = if s.run_on_phone { settings::PHONE_ID } else { settings::PC_ID };
                if s.editing == settings::PHONE_ID || s.editing == settings::PC_ID {
                    s.editing = home.into();
                }
            }
            let editing_pc = s.targets.iter().any(|t| t.id == s.editing && t.kind == TargetKind::Pc);
            if s.run_on_phone && !editing_pc {
                hint(ui, pal, "Naron installs the agents in Termux on this phone (Termux from F-Droid or GitHub). A PC bridge needs no Termux.");
            } else {
                tinted_box(ui, pal, Tone::Read, |ui| {
                    line(ui, ts(Family::Sans, Weight::W600, 12.0), "Run the bridge on your PC", pal.text);
                    let w = ui.available_width();
                    crate::guide::pc_bridge_steps(ui, pal, w, true);
                });
            }
        });
        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Read,
                Icon::Orbit,
                "Bridge peers & pairing auth",
                None,
            );

            // .peer-pills
            let mut pick = None;
            let mut add = None;
            pills_row(ui, |ui| {
                for t in &s.targets {
                    if peer_pill(ui, pal, &t.label, None, t.id == s.editing).clicked() {
                        pick = Some(t.id.clone());
                    }
                }
                if peer_pill(ui, pal, "PC", Some(Icon::Plus), false)
                    .on_hover_text("Add another PC bridge (PC↔PC or multi-PC)")
                    .clicked()
                {
                    add = Some(TargetKind::Pc);
                }
                if peer_pill(ui, pal, "Phone", Some(Icon::Plus), false)
                    .on_hover_text("Add another Phone bridge (Phone↔Phone via --lan)")
                    .clicked()
                {
                    add = Some(TargetKind::Phone);
                }
            });
            if let Some(id) = pick {
                s.editing = id;
            }
            if let Some(kind) = add {
                add_draft_peer(s, kind, None);
            }

            // Link type (select)
            field(ui, pal, &[("Link type", false)], |ui| {
                let options = [
                    (LinkType::Bridge, "Naron bridge"),
                    (LinkType::Claude, "Claude Remote Control"),
                ];
                if let Some(v) = select(
                    ui,
                    pal,
                    "link-type",
                    &options,
                    s.link_type,
                    &mut s.link_open,
                ) {
                    s.link_type = v;
                }
            });

            if s.link_type == LinkType::Bridge {
                field(
                    ui,
                    pal,
                    &[(
                        "Quick pair (paste pairing link from another Phone or PC)",
                        false,
                    )],
                    |ui| {
                        hint(
                            ui,
                            pal,
                            "Paste a pairing link from Acrux, Meissa or another phone.",
                        );
                        let mut apply = false;
                        inline_form(ui, |ui, w| {
                            let bw = btn_width(ui, Size::Sm, None, "Apply");
                            let out = ui
                                .allocate_ui(vec2(w - bw - 8.0, 44.0), |ui| {
                                    input(
                                        ui,
                                        pal,
                                        s.fields_live,
                                        "pair",
                                        &mut s.pair,
                                        "orbit://pair?url=http://...&token=...",
                                        FieldKind::Url,
                                        true,
                                    )
                                })
                                .inner;
                            apply = btn(ui, pal, Kind::Secondary, Size::Sm, None, "Apply", true)
                                .clicked()
                                || out.submitted;
                        });
                        if apply {
                            Self::apply_pair_input(s, &ctx);
                        }
                    },
                );
            } else {
                pbox(ui, pal, |ui| {
                    field_label(ui, pal, "Claude Remote Control link");
                    hint(
                        ui,
                        pal,
                        "Run /rc in Claude Code on your PC, then paste the session link to join in Claude Code on the web.",
                    );
                    let mut join = false;
                    inline_form(ui, |ui, w| {
                        let bw = btn_width(ui, Size::Sm, None, "Join session");
                        let out = ui
                            .allocate_ui(vec2(w - bw - 8.0, 44.0), |ui| {
                                input(
                                    ui,
                                    pal,
                                    s.fields_live,
                                    "rc-link",
                                    &mut s.rc_input,
                                    "https://claude.ai/code/…",
                                    FieldKind::Url,
                                    false,
                                )
                            })
                            .inner;
                        let can = !s.rc_input.trim().is_empty();
                        join = (btn(
                            ui,
                            pal,
                            Kind::Secondary,
                            Size::Sm,
                            None,
                            "Join session",
                            can,
                        )
                        .clicked()
                            || out.submitted)
                            && can;
                    });
                    if join && self.open_claude_rc(&ctx, &s.rc_input.clone()) {
                        s.rc_input.clear();
                    }
                });
            }

            self.deck_pairing_box(ui, s, pal, &ctx);
            self.pairing_box(ui, s, pal, &ctx);

            let editing = s.editing.clone();
            let Some(idx) = s.targets.iter().position(|t| t.id == editing) else {
                return;
            };
            let builtin = s.targets[idx].is_builtin();
            let phone = editing == settings::PHONE_ID;
            let kind = s.targets[idx].kind;
            let live = s.fields_live;
            let deck_paired = s.targets[idx].deck_paired;
            if !builtin {
                field(ui, pal, &[("Peer name", false)], |ui| {
                    input(
                        ui,
                        pal,
                        live,
                        format!("label-{editing}"),
                        &mut s.targets[idx].label,
                        "Work PC / Second Phone",
                        FieldKind::Text,
                        false,
                    );
                });
            }
            field(ui, pal, &[("Bridge URL", false)], |ui| {
                let h = if phone {
                    "http://127.0.0.1:8787"
                } else {
                    "https://100.64.0.12:8787"
                };
                if deck_paired {
                    hint(ui, pal, &s.targets[idx].url);
                    hint(ui, pal, "Paste a new pairing link to pair again.");
                } else if input(
                    ui,
                    pal,
                    live,
                    format!("url-{editing}"),
                    &mut s.targets[idx].url,
                    h,
                    FieldKind::Url,
                    false,
                )
                .changed
                {
                    s.url_error.clear();
                }
                if !s.url_error.is_empty() {
                    para(
                        ui,
                        ts(Family::Sans, Weight::W400, 12.0),
                        &s.url_error,
                        pal.danger,
                    );
                }
            });
            let token_label = if phone {
                "Auth token (optional on localhost; auto-filled via pairing link)"
            } else {
                "Auth token (printed by start-pc.ps1 or pairing link)"
            };
            if !deck_paired {
                field(ui, pal, &[(token_label, false)], |ui| {
                    input(
                        ui,
                        pal,
                        live,
                        format!("token-{editing}"),
                        &mut s.targets[idx].token,
                        "Paste bearer token",
                        FieldKind::Secret,
                        false,
                    );
                });
            }
            field(
                ui,
                pal,
                &[(
                    "Default workspace path (optional — uses bridge default if blank)",
                    false,
                )],
                |ui| {
                    let h = if kind == TargetKind::Phone {
                        "/data/data/com.termux/files/home"
                    } else {
                        "~/projects"
                    };
                    input(
                        ui,
                        pal,
                        live,
                        format!("cwd-{editing}"),
                        &mut s.targets[idx].default_workspace,
                        h,
                        FieldKind::Url,
                        true,
                    );
                },
            );
            checkbox_row(
                ui,
                pal,
                &mut s.targets[idx].hide_url,
                "Hide this address in the sidebar (it may be a public IP)",
                false,
                true,
            );

            if phone {
                termux_req_box(ui, pal);
                if platform::can_start_termux() {
                    self.termux_box(ui, pal, &ctx);
                }
            }
            if !builtin && btn(ui, pal, Kind::Danger, Size::Sm, None, "Remove peer", true).clicked()
            {
                s.targets.retain(|t| t.id != editing);
                s.editing = s
                    .targets
                    .first()
                    .map_or_else(|| settings::PHONE_ID.into(), |t| t.id.clone());
            }

            self.connection_box(ui, s, pal, &ctx);

            if connected
                && let Some(rc) = self
                    .settings_live
                    .claude_rc
                    .clone()
                    .filter(|rc| rc.available)
            {
                pbox(ui, pal, |ui| {
                    let state = if rc.running {
                        "· Running"
                    } else {
                        "· Stopped"
                    };
                    label_parts(
                        ui,
                        pal,
                        &[
                            ("Claude Remote Control on PC (", false),
                            ("claude rc", true),
                            (&format!(") {state}"), false),
                        ],
                    );
                    actions(ui, |ui| {
                        if rc.running {
                            if btn(
                                ui,
                                pal,
                                Kind::Danger,
                                Size::Sm,
                                None,
                                "Stop claude rc",
                                true,
                            )
                            .clicked()
                            {
                                self.settings_live.rc_stop_req =
                                    self.conn.send(request::claude_rc_stop());
                            }
                        } else if btn(
                            ui,
                            pal,
                            Kind::Primary,
                            Size::Sm,
                            None,
                            "Start claude rc",
                            true,
                        )
                        .clicked()
                        {
                            let cwd = self.active_cwd();
                            self.settings_live.rc_start_req =
                                self.conn.send(request::claude_rc_start(cwd.as_deref()));
                        }
                        if !rc.url.is_empty() {
                            if btn(
                                ui,
                                pal,
                                Kind::Secondary,
                                Size::Sm,
                                None,
                                "Join session",
                                true,
                            )
                            .clicked()
                            {
                                self.open_claude_rc(&ctx, &rc.url);
                            }
                            if btn(ui, pal, Kind::Ghost, Size::Sm, None, "Copy URL", true).clicked()
                            {
                                self.copy(&ctx, &rc.url, "Claude RC URL");
                            }
                        }
                    });
                    if !rc.log.is_empty() {
                        pre(ui, pal, "rc-log", &rc.log, 140.0, 12.0);
                    }
                });
            }
        });
    }

    /// Quick pair: starts the confirmed pairing for an invitation link, or fills in the
    /// edited target for a plain `<url> <token>` one. Sets `url_error` otherwise.
    pub(crate) fn apply_pair_input(s: &mut SettingsSheet, ctx: &egui::Context) {
        match settings::parse_pairing(&s.pair) {
            Some(p) if p.url.is_some() && p.invite.is_some() => {
                let mut target = BridgeTarget::pc();
                target.url = p.url.clone().unwrap_or_default();
                let repaint = ctx.clone();
                match PairClient::start(&target.ws_target().base_url, p.invite.as_deref().unwrap_or_default(), p.fingerprint.as_deref().unwrap_or_default(), move || repaint.request_repaint()) {
                    Ok(client) => {
                        s.deck_pair = Some(DeckPair { client, target: p, code: None, confirmed: false });
                        s.pair.clear();
                        s.url_error.clear();
                    }
                    Err(error) => s.url_error = error,
                }
            }
            Some(p) if p.url.is_some() => {
                let mut tmp = Settings {
                    targets: s.targets.clone(),
                    ..Settings::default()
                };
                s.editing = tmp.apply_pairing(&s.editing, p);
                s.targets = tmp.targets;
                s.pair.clear();
                s.url_error.clear();
            }
            _ => {
                s.url_error =
                    "Paste an orbit://pair?... link or \"<url> <token>\" line."
                        .into()
            }
        }
    }

    /// web `handleOpenClaudeRc`: only `https://claude.ai/code...` links.
    pub(crate) fn open_claude_rc(&mut self, ctx: &egui::Context, raw: &str) -> bool {
        let url = raw.trim();
        let ok = url.strip_prefix("https://claude.ai").is_some_and(|rest| {
            rest == "/code" || rest.starts_with("/code/") || rest.starts_with("/code?")
        });
        if ok {
            platform::open_url(ctx, url);
        } else {
            self.toast("Paste the https://claude.ai/code link from Claude Code");
        }
        ok
    }

    /// The web's "Share this device" pairing box (+ the native QR code); when there's no live
    /// pairing info, the native "Pair another device" box for the edited target.
    fn deck_pairing_box(&mut self, ui: &mut Ui, s: &mut SettingsSheet, pal: &Palette, ctx: &egui::Context) {
        let Some(pair) = s.deck_pair.as_mut() else { return };
        let mut outcome = None;
        for event in pair.client.poll() {
            match event {
                PairEvent::Code(code) => pair.code = Some(code),
                PairEvent::Linked(token) => outcome = Some(Ok(token)),
                PairEvent::Error(error) => outcome = Some(Err(error)),
            }
        }
        if let Some(result) = outcome {
            let mut paired = s.deck_pair.take().expect("active pairing").target;
            match result {
                Ok(token) => {
                    paired.token = Some(token);
                    paired.invite = None;
                    let mut draft = Settings { targets: std::mem::take(&mut s.targets), ..Settings::default() };
                    let kind = paired.kind.unwrap_or(TargetKind::Pc);
                    let matching = draft.targets.iter().find(|t| t.kind == kind && Some(&t.url) == paired.url.as_ref()).map(|t| t.id.clone());
                    let id = if let Some(id) = matching {
                        if let Some(t) = draft.target_mut(&id) {
                            t.token = paired.token.take().unwrap_or_default();
                            t.fingerprint = paired.fingerprint.take();
                        }
                        id
                    } else {
                        draft.add_peer(kind, Some(paired))
                    };
                    if let Some(t) = draft.target_mut(&id) {
                        t.deck_paired = true;
                    }
                    s.targets = draft.targets;
                    s.editing = id;
                    if let Some(target) = s.targets.iter().find(|t| t.id == s.editing).cloned() {
                        if let Some(existing) = self.settings.target_mut(&target.id) {
                            *existing = target;
                        } else {
                            self.settings.targets.push(target);
                        }
                        self.settings.active_target = s.editing.clone();
                        self.settings.run_on_phone = false;
                        self.settings_live.reset_for_target();
                        self.mark_dirty();
                        self.save_if_due(ctx, true);
                        self.toast("Paired");
                        s.closing = true;
                    }
                }
                Err(error) => s.url_error = error,
            }
            return;
        }

        let mut cancel = false;
        pbox(ui, pal, |ui| {
            field_label(ui, pal, "Confirm on both devices");
            if let Some(code) = &pair.code {
                field_label(ui, pal, code);
                hint(ui, pal, if pair.confirmed { "Waiting for the other device to confirm." } else { "Check that the other device shows the same code." });
            } else {
                hint(ui, pal, "Connecting…");
            }
            actions(ui, |ui| {
                if btn(ui, pal, Kind::Secondary, Size::Sm, None, "Confirm", pair.code.is_some() && !pair.confirmed).clicked()
                    && pair.code.is_some() && !pair.confirmed
                {
                    pair.client.confirm();
                    pair.confirmed = true;
                }
                cancel = btn(ui, pal, Kind::Ghost, Size::Sm, None, "Cancel pairing", true).clicked();
            });
        });
        if cancel {
            s.deck_pair = None;
        }
    }

    fn pairing_box(&mut self, ui: &mut Ui, s: &SettingsSheet, pal: &Palette, ctx: &egui::Context) {
        let connected = self.connected();
        let edited = s.targets.iter().find(|t| t.id == s.editing);
        if edited.is_some_and(|t| t.deck_paired) {
            return;
        }
        let live = connected && self.settings_live.pairing_uri.is_some();
        let mut act: Option<&str> = None;
        pbox(ui, pal, |ui| {
            let l = &self.settings_live;
            hint(ui, pal, PAIRING_WARNING);
            if live {
                field_label(
                    ui,
                    pal,
                    &format!(
                        "Share this device ({})",
                        if l.pairing_is_lan {
                            "LAN active"
                        } else {
                            "Localhost only"
                        }
                    ),
                );
                if l.pairing_is_lan {
                    pre(
                        ui,
                        pal,
                        "pair-url",
                        l.pairing_primary_url.as_deref().unwrap_or(""),
                        140.0,
                        12.0,
                    );
                    paint_qr_code(ui, l.pairing_uri.as_deref().unwrap_or(""));
                    // Only a phone host invites; a PC bridge's link carries its token.
                    let invites = l.pairing_uri.as_deref().is_some_and(|uri| uri.contains("invite="));
                    if let Some(code) = &l.pair_code {
                        field_label(ui, pal, &format!("A device wants to pair. Code: {code}"));
                        hint(ui, pal, "Accept only if that device shows the same code.");
                        actions(ui, |ui| {
                            if btn(ui, pal, Kind::Secondary, Size::Sm, None, "Codes match", true).clicked() {
                                act = Some("pair-accept");
                            }
                            if btn(ui, pal, Kind::Ghost, Size::Sm, None, "Reject", true).clicked() {
                                act = Some("pair-reject");
                            }
                        });
                    }
                    actions(ui, |ui| {
                        if invites && btn(ui, pal, Kind::Ghost, Size::Sm, None, "Forget phones", true).clicked() {
                            act = Some("pair-forget");
                        }
                        if btn(
                            ui,
                            pal,
                            Kind::Secondary,
                            Size::Sm,
                            None,
                            "Copy pairing link",
                            true,
                        )
                        .clicked()
                        {
                            act = Some("copy-link");
                        }
                        if l.pairing_token.is_some()
                            && btn(ui, pal, Kind::Ghost, Size::Sm, None, "Copy token", true)
                                .clicked()
                        {
                            act = Some("copy-token");
                        }
                    });
                } else {
                    actions(ui, |ui| {
                        if btn(
                            ui,
                            pal,
                            Kind::Secondary,
                            Size::Sm,
                            None,
                            "Enable LAN hosting (auto-generate token)",
                            true,
                        )
                        .clicked()
                        {
                            act = Some("lan");
                        }
                    });
                }
            } else {
                // native: QR for the edited target (works offline)
                let t = s.targets.iter().find(|t| t.id == s.editing);
                field_label(ui, pal, "Pair another device (QR code)");
                if let Some(t) = t {
                    let link = t.pairing_link();
                    if t.is_localhost() {
                        hint(
                            ui,
                            pal,
                            "This target uses localhost. Enable LAN hosting or set a LAN/Tailscale URL so another device can reach it.",
                        );
                    } else {
                        paint_qr_code(ui, &link);
                    }
                    actions(ui, |ui| {
                        if btn(
                            ui,
                            pal,
                            Kind::Secondary,
                            Size::Sm,
                            None,
                            "Copy pairing link",
                            true,
                        )
                        .clicked()
                        {
                            act = Some("copy-target");
                        }
                    });
                }
            }
        });
        match act {
            Some("copy-link") => {
                let uri = self.settings_live.pairing_uri.clone().unwrap_or_default();
                self.copy(ctx, &uri, "Pairing link");
            }
            Some(answer @ ("pair-accept" | "pair-reject")) => {
                self.settings_live.pair_code = None;
                self.conn.send(request::pair_decide(answer == "pair-accept"));
            }
            Some("pair-forget") => {
                self.conn.send(request::pair_forget());
            }
            Some("copy-token") => {
                let tok = self.settings_live.pairing_token.clone().unwrap_or_default();
                self.copy(ctx, &tok, "Auth token");
            }
            Some("copy-target") => {
                if let Some(t) = s.targets.iter().find(|t| t.id == s.editing) {
                    let link = t.pairing_link();
                    self.copy(ctx, &link, "Pairing link");
                }
            }
            Some("lan") => {
                if self.conn.is_demo() {
                    return;
                }
                self.settings_live.lan_req = self.conn.send(request::bridge_enable_lan());
            }
            _ => {}
        }
    }

    /// Native: which target is in use, its connection state, Use / Reconnect.
    fn connection_box(
        &mut self,
        ui: &mut Ui,
        s: &SettingsSheet,
        pal: &Palette,
        ctx: &egui::Context,
    ) {
        let saved = self.settings.target(&s.editing).cloned();
        let is_active = s.editing == self.settings.active_target;
        let mut act = None;
        pbox(ui, pal, |ui| {
            if is_active {
                let (state, colour) = match self.conn.status() {
                    Status::Connected => ("Connected", pal.success),
                    Status::StartingTermux => ("Starting Termux…", pal.info),
                    Status::Connecting => ("Connecting…", pal.info),
                    Status::Offline => ("Offline", pal.danger),
                };
                line(
                    ui,
                    ts(Family::Sans, Weight::W600, 12.0),
                    &format!("In use · {state}"),
                    colour,
                );
                if self.connected()
                    && let Some(h) = &self.conn.hello
                {
                    let what = [h.host.as_str(), h.platform.as_str(), h.version.as_str()]
                        .iter()
                        .filter(|s| !s.is_empty())
                        .copied()
                        .collect::<Vec<_>>()
                        .join(" · ");
                    if !what.is_empty() {
                        hint(ui, pal, &what);
                    }
                }
                actions(ui, |ui| {
                    if btn(
                        ui,
                        pal,
                        Kind::Secondary,
                        Size::Sm,
                        Some(Icon::Refresh),
                        "Reconnect",
                        true,
                    )
                    .clicked()
                    {
                        act = Some(true);
                    }
                });
            } else {
                field_label(ui, pal, "Not in use");
                hint(
                    ui,
                    pal,
                    "Save settings to switch to this peer, or use it now with its saved address.",
                );
                if let Some(t) = &saved {
                    actions(ui, |ui| {
                        if btn(
                            ui,
                            pal,
                            Kind::Primary,
                            Size::Sm,
                            None,
                            &format!("Use {}", t.label),
                            true,
                        )
                        .clicked()
                        {
                            act = Some(false);
                        }
                    });
                }
            }
        });
        match act {
            Some(true) => {
                let t = self.settings.active().clone();
                self.conn.connect(&t, ctx);
            }
            Some(false) => {
                if let Some(t) = saved {
                    self.settings.active_target = t.id.clone();
                    self.settings_live.reset_for_target();
                    self.conn.connect(&t, ctx);
                    self.mark_dirty();
                }
            }
            None => {}
        }
    }

    /// Native: start/restart/set up/open the Termux bridge on this phone.
    fn termux_box(&mut self, ui: &mut Ui, pal: &Palette, ctx: &egui::Context) {
        let mut act = None;
        pbox(ui, pal, |ui| {
            field_label(ui, pal, "Termux");
            hint(
                ui,
                pal,
                "The Phone bridge runs in Termux. Naron starts it when it connects.",
            );
            hint(ui, pal, crate::guide::KEEP_RUNNING_TIP);
            actions(ui, |ui| {
                if btn(
                    ui,
                    pal,
                    Kind::Secondary,
                    Size::Sm,
                    Some(Icon::Refresh),
                    "Restart bridge",
                    true,
                )
                .clicked()
                {
                    act = Some(0);
                }
                if btn(
                    ui,
                    pal,
                    Kind::Secondary,
                    Size::Sm,
                    None,
                    "Set up Termux",
                    true,
                )
                .clicked()
                {
                    act = Some(1);
                }
                if btn(ui, pal, Kind::Ghost, Size::Sm, None, "Open Termux", true).clicked() {
                    act = Some(2);
                }
            });
            hint(
                ui,
                pal,
                "Developer options are hidden until you tap Build number seven times in About phone.",
            );
            actions(ui, |ui| {
                for (i, label) in [(3, "Termux battery settings"), (4, "Developer options")] {
                    if btn(ui, pal, Kind::Secondary, Size::Sm, None, label, true).clicked() {
                        act = Some(i);
                    }
                }
            });
        });
        match act {
            Some(0) => {
                let target = self.settings.active().clone();
                let ok =
                    target.id == settings::PHONE_ID && self.conn.start_termux(&target, ctx, true);
                let ok = ok || platform::start_termux_bridge(true);
                self.toast(if ok {
                    "Sent restart command to Termux"
                } else {
                    "Could not reach Termux"
                });
            }
            Some(1) => {
                let ok = platform::bootstrap_termux();
                self.toast(if ok {
                    "Setting up Termux: watch it in Termux"
                } else {
                    "Could not start the Termux setup"
                });
            }
            Some(2) => {
                platform::open_termux();
            }
            Some(3) if !platform::open_termux_settings() => {
                self.toast("Could not open Termux's settings");
            }
            Some(4) if !platform::open_developer_options() => {
                self.toast("Could not open Developer options");
            }
            _ => {}
        }
    }

    // ---------------------------------------------------------------------------------------
    // Editor
    // ---------------------------------------------------------------------------------------

    fn editor_tab(&mut self, ui: &mut Ui, s: &mut SettingsSheet, pal: &Palette) {
        section(ui, pal, |ui| {
            // `editorInfo` isn't in naron_proto's Hello yet: the web's fallback texts/list
            section_head(
                ui,
                pal,
                Tone::Read,
                Icon::Terminal,
                "Terminal editor",
                Some("Used when tapping Edit on file cards"),
            );
            pills_row(ui, |ui| {
                for ed in ["auto", "micro", "nano", "nvim", "vim"] {
                    let label = if ed == "auto" { "Auto" } else { ed };
                    if peer_pill(ui, pal, label, None, s.editor == ed).clicked() {
                        s.editor = ed.into();
                    }
                }
            });
            field(
                ui,
                pal,
                &[
                    ("Custom command (leave as ", false),
                    ("auto", true),
                    (" to follow Termux ", false),
                    ("$VISUAL", true),
                    (" / ", false),
                    ("$EDITOR", true),
                    (")", false),
                ],
                |ui| {
                    input(
                        ui,
                        pal,
                        s.fields_live,
                        "editor-cmd",
                        &mut s.editor,
                        "auto (or micro, nano, nvim, vim)",
                        FieldKind::Url,
                        true,
                    );
                },
            );
        });
    }

    // ---------------------------------------------------------------------------------------
    // Look
    // ---------------------------------------------------------------------------------------

    fn look_tab(&mut self, ui: &mut Ui, s: &mut SettingsSheet, pal: &Palette) {
        let mut changed = false;
        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Web,
                Icon::Palette,
                "Appearance & Typography",
                None,
            );
            field(ui, pal, &[("Color theme", false)], |ui| {
                pills_row(ui, |ui| {
                    for t in ThemeMode::ALL {
                        if peer_pill(ui, pal, t.label(), None, self.settings.theme == t).clicked() {
                            self.settings.theme = t;
                            changed = true;
                        }
                    }
                });
            });
            if self.settings.theme == ThemeMode::Custom {
                // .custom-color-grid of .color-field (hex fields: Android has no colour input)
                let live = s.fields_live;
                let p = &mut s.palette;
                let mut cells = [
                    ("Background", &mut p.bg, "#32303c".to_owned()),
                    ("Surface", &mut p.surface, "#423f50".to_owned()),
                    ("Accent", &mut p.accent, "#a855f7".to_owned()),
                    ("Text", &mut p.text, "#f3effa".to_owned()),
                ];
                let mut any = color_grid(ui, pal, live, "theme", &mut cells);
                field(ui, pal, &[("Agent colour schemes", false)], |ui| {
                    let names = SCHEME_AGENTS.map(crate::agent_short);
                    if let Some(i) = segmented(ui, pal, "scheme-agent", &names, s.scheme_agent) {
                        s.scheme_agent = i;
                    }
                    let agent = crate::agent_of(SCHEME_AGENTS[s.scheme_agent]);
                    // each empty field shows the colour used without it
                    let mut unset = s.palette.clone();
                    *unset.scheme_mut(agent) = Default::default();
                    let defaults = theme::base_tokens(ThemeMode::Custom, agent, &unset);
                    let mut cells: Vec<_> = s
                        .palette
                        .scheme_mut(agent)
                        .iter_mut()
                        .zip(SCHEME_LABELS)
                        .zip(defaults)
                        .map(|((value, label), c)| (label, value, format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())))
                        .collect();
                    any |= color_grid(ui, pal, live, names[s.scheme_agent], &mut cells);
                    hint(
                        ui,
                        pal,
                        "Accent: highlights and gradients. Ink: coloured text and links. Fill: buttons. Sky: backdrop. Empty fields keep the default.",
                    );
                });
                if any && apply_palette(&mut self.settings.custom_palette, &s.palette) {
                    changed = true;
                }
            }
            // native: Agent colours, next to the themes
            field(ui, pal, &[("Agent colours", false)], |ui| {
                let mut on = self.settings.follow_agent;
                if checkbox_row(
                    ui,
                    pal,
                    &mut on,
                    "Colours follow the active agent",
                    true,
                    true,
                ) {
                    self.settings.follow_agent = on;
                    changed = true;
                }
                let base = if self.settings.theme == ThemeMode::LightColor {
                    "Local (Aurora default)"
                } else {
                    "Naron blue (agy)"
                };
                hint(
                    ui,
                    pal,
                    &format!("When off, every agent uses this theme's base palette: {base}."),
                );
            });
            field(ui, pal, &[("Quick accent override", false)], |ui| {
                pills_row(ui, |ui| {
                    for preset in crate::look::AccentPreset::ALL {
                        let selected = self.settings.look.accent == preset;
                        if peer_pill(ui, pal, preset.label(), None, selected).clicked() && !selected {
                            self.settings.look.accent = preset;
                            changed = true;
                        }
                    }
                });
                hint(
                    ui,
                    pal,
                    "Pick one accent ramp across the whole app without editing custom hex colours.",
                );
            });
            field(ui, pal, &[("App icon", false)], |ui| {
                pills_row(ui, |ui| {
                    for icon in LauncherIcon::ALL {
                        let active = self.settings.launcher_icon == icon;
                        if peer_pill(
                            ui,
                            pal,
                            icon.label(),
                            Some(Icon::agent(icon.backend())),
                            active,
                        )
                        .clicked()
                            && !active
                        {
                            if platform::can_change_launcher_icon() {
                                if let Err(message) = self.switch_launcher_icon(icon, platform::set_launcher_icon) {
                                    self.toast(message);
                                }
                            } else {
                                self.settings.launcher_icon = icon;
                                self.mark_dirty();
                            }
                        }
                    }
                });
                hint(
                    ui,
                    pal,
                    if platform::can_change_launcher_icon() {
                        "Pick an Naron launcher icon in any agent's colour (Claude orange is the default). Changing it restarts Naron."
                    } else {
                        "Custom launcher icons apply on Android."
                    },
                );
            });
            if platform::can_launch_apps() {
                let home = self.is_home_app();
                field(ui, pal, &[("Home app", false)], |ui| {
                    pills_row(ui, |ui| {
                        for (label, on) in [("Off", false), ("On", true)] {
                            if peer_pill(ui, pal, label, None, home == on).clicked() && home != on && !platform::set_home_app(on) {
                                self.toast("Could not open Android's home app settings");
                            }
                        }
                    });
                    hint(ui, pal, "Makes the Home button open Naron's Apps. On opens Android's settings, where you pick Naron as the home app. Off gives Home back to another launcher.");
                });
            }
            field(ui, pal, &[("Font", false)], |ui| {
                pills_row(ui, |ui| {
                    for mode in FontMode::ALL {
                        let selected = self.settings.font == mode;
                        if peer_pill(ui, pal, mode.label(), None, selected).clicked() && !selected {
                            self.settings.font = mode;
                            changed = true;
                        }
                    }
                });
                hint(ui, pal, self.settings.font.summary());
            });
            field(ui, pal, &[("Effects", false)], |ui| {
                let cur = match self.settings.effects() {
                    Effects::Full => 0,
                    Effects::Fast => 1,
                    Effects::None => 2,
                };
                if let Some(i) = segmented(ui, pal, "effects", &["Full", "Fast", "None"], cur) {
                    self.settings.set_effects(match i {
                        0 => Effects::Full,
                        1 => Effects::Fast,
                        _ => Effects::None,
                    });
                    changed = true;
                }
                hint(
                    ui,
                    pal,
                    match self.settings.effects() {
                        Effects::Full => "Moving blobs, flowing edges and glass blur.",
                        Effects::Fast => "Still decoration and no blur, for smoother scrolling on slower phones.",
                        Effects::None => "Flat colours with no gradients, blur or decorative motion.",
                    },
                );
            });
        });

        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Exec,
                Icon::Spark,
                "Shapes, surfaces & backdrop",
                Some("Fine-tune geometry, panel finish, borders, backdrop intensity and interface scale"),
            );
            field(ui, pal, &[("Corners", false)], |ui| {
                pills_row(ui, |ui| {
                    for choice in crate::look::CornerStyle::ALL {
                        let selected = self.settings.look.corners == choice;
                        if peer_pill(ui, pal, choice.label(), None, selected).clicked() && !selected {
                            self.settings.look.corners = choice;
                            changed = true;
                        }
                    }
                });
            });
            field(ui, pal, &[("Surface finish", false)], |ui| {
                pills_row(ui, |ui| {
                    for choice in crate::look::SurfaceFinish::ALL {
                        let selected = self.settings.look.surface == choice;
                        if peer_pill(ui, pal, choice.label(), None, selected).clicked() && !selected {
                            self.settings.look.surface = choice;
                            changed = true;
                        }
                    }
                });
            });
            field(ui, pal, &[("Borders", false)], |ui| {
                pills_row(ui, |ui| {
                    for choice in crate::look::BorderWeight::ALL {
                        let selected = self.settings.look.border == choice;
                        if peer_pill(ui, pal, choice.label(), None, selected).clicked() && !selected {
                            self.settings.look.border = choice;
                            changed = true;
                        }
                    }
                });
            });
            field(ui, pal, &[("Backdrop", false)], |ui| {
                pills_row(ui, |ui| {
                    for choice in crate::look::SkyStyle::ALL {
                        let selected = self.settings.look.sky == choice;
                        if peer_pill(ui, pal, choice.label(), None, selected).clicked() && !selected {
                            self.settings.look.sky = choice;
                            changed = true;
                        }
                    }
                });
            });
            field(ui, pal, &[("Interface scale", false)], |ui| {
                let labels = crate::look::UiScale::ALL.map(crate::look::UiScale::label);
                let cur = crate::look::UiScale::ALL
                    .iter()
                    .position(|s| *s == self.settings.look.ui_scale)
                    .unwrap_or(1);
                if let Some(i) = segmented(ui, pal, "ui-scale", &labels, cur) {
                    self.settings.look.ui_scale = crate::look::UiScale::ALL[i];
                    changed = true;
                }
            });
            if self.settings.look.has_overrides()
                && crate::style::button(
                    ui,
                    crate::style::ButtonKind::Secondary,
                    None,
                    "Reset shape & backdrop overrides",
                    pal,
                    true,
                )
                .clicked()
            {
                self.settings.look.reset_overrides();
                changed = true;
            }
        });

        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Edit,
                Icon::Chat,
                "Speech bubble",
                Some("Customise the shape, fill, alignment and colour of your messages"),
            );
            pbox(ui, pal, |ui| {
                crate::chat::show_user_bubble_preview(
                    ui,
                    pal,
                    "Can you refactor this module and add tests?",
                );
            });
            field(ui, pal, &[("Bubble shape", false)], |ui| {
                pills_row(ui, |ui| {
                    for choice in crate::look::BubbleShape::ALL {
                        let selected = self.settings.look.bubble.shape == choice;
                        if peer_pill(ui, pal, choice.label(), None, selected).clicked() && !selected {
                            self.settings.look.bubble.shape = choice;
                            changed = true;
                        }
                    }
                });
            });
            field(ui, pal, &[("Bubble style", false)], |ui| {
                pills_row(ui, |ui| {
                    for choice in crate::look::BubbleStyle::ALL {
                        let selected = self.settings.look.bubble.style == choice;
                        if peer_pill(ui, pal, choice.label(), None, selected).clicked() && !selected {
                            self.settings.look.bubble.style = choice;
                            changed = true;
                        }
                    }
                });
            });
            field(ui, pal, &[("Alignment", false)], |ui| {
                let labels = crate::look::BubbleAlign::ALL.map(crate::look::BubbleAlign::label);
                let cur = crate::look::BubbleAlign::ALL
                    .iter()
                    .position(|a| *a == self.settings.look.bubble.align)
                    .unwrap_or(0);
                if let Some(i) = segmented(ui, pal, "bubble-align", &labels, cur) {
                    self.settings.look.bubble.align = crate::look::BubbleAlign::ALL[i];
                    changed = true;
                }
            });
            field(ui, pal, &[("Bubble colour", false)], |ui| {
                pills_row(ui, |ui| {
                    for (label, hex) in crate::look::BUBBLE_SWATCHES {
                        let selected = self
                            .settings
                            .look
                            .bubble
                            .color
                            .trim()
                            .eq_ignore_ascii_case(hex);
                        if peer_pill(ui, pal, label, None, selected).clicked() && !selected {
                            self.settings.look.bubble.color = hex.to_owned();
                            changed = true;
                        }
                    }
                });
                let default_hex = {
                    let c = pal.user_grad.first();
                    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
                };
                let mut cells = [("Custom hex", &mut self.settings.look.bubble.color, default_hex)];
                if color_grid(ui, pal, s.fields_live, "bubble-color", &mut cells) {
                    changed = true;
                }
                hint(
                    ui,
                    pal,
                    "Leave empty for the theme's own bubble colour. Text contrast adjusts automatically.",
                );
            });
            if !self.settings.look.bubble.is_default()
                && crate::style::button(
                    ui,
                    crate::style::ButtonKind::Secondary,
                    None,
                    "Reset speech bubble",
                    pal,
                    true,
                )
                .clicked()
            {
                self.settings.look.bubble = Default::default();
                changed = true;
            }
        });

        self.termux_appearance_section(ui, s, pal);

        if changed {
            self.mark_dirty();
        }
    }

    fn conversation_ui_tab(&mut self, ui: &mut Ui, pal: &Palette) {
        let mut changed = false;
        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Other,
                Icon::Chat,
                "Conversation UI",
                Some("Choose what appears by default in each message"),
            );
            field(ui, pal, &[("Skills & tools used", false)], |ui| {
                let cur = usize::from(self.settings.expand_tools_by_default);
                if let Some(i) = segmented(ui, pal, "expand-tools", &["Collapsed", "Expanded"], cur) {
                    self.settings.expand_tools_by_default = i == 1;
                    changed = true;
                }
            });
            field(ui, pal, &[("Sub-agents", false)], |ui| {
                pills_row(ui, |ui| {
                    for (mode, label) in [
                        (SubagentVisibility::ActiveOnly, "Active only"),
                        (SubagentVisibility::ActiveOrIdle, "Active or idle"),
                        (SubagentVisibility::Collapsed, "Always collapsed"),
                    ] {
                        let selected = self.settings.subagent_visibility == mode;
                        if peer_pill(ui, pal, label, None, selected).clicked() && !selected {
                            self.settings.subagent_visibility = mode;
                            changed = true;
                        }
                    }
                });
                hint(ui, pal, "Tap the sub-agent pill in chat to show all sub-agents.");
            });
            field(ui, pal, &[("File list", false)], |ui| {
                pills_row(ui, |ui| {
                    for (mode, label) in [
                        (FilesFoldMode::CollapsedChangedOnly, "Collapsed, changed only"),
                        (FilesFoldMode::Collapsed, "Collapsed"),
                        (FilesFoldMode::ChangedOnly, "Changed only"),
                        (FilesFoldMode::Expanded, "Expanded"),
                    ] {
                        let selected = self.settings.files_fold_default == mode;
                        if peer_pill(ui, pal, label, None, selected).clicked() && !selected {
                            self.settings.files_fold_default = mode;
                            changed = true;
                        }
                    }
                });
                hint(
                    ui,
                    pal,
                    match self.settings.files_fold_default {
                        FilesFoldMode::CollapsedChangedOnly => "Hide all files until tapped, then show changed files only.",
                        FilesFoldMode::Collapsed => "Hide all files until tapped, then show every touched file.",
                        FilesFoldMode::ChangedOnly => "Start with only written, edited, or changed files visible.",
                        FilesFoldMode::Expanded => "Start with every touched file visible.",
                    },
                );
            });
        });

        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Exec,
                Icon::Refresh,
                "Interrupted turns",
                Some("When the bridge restarts or an agent process exits mid-turn"),
            );
            let mut on = self.settings.autoresume;
            if checkbox_row(ui, pal, &mut on, "Autoresume interrupted conversations", true, true) {
                self.settings.autoresume = on;
                self.flow_set_autoresume(on);
                changed = true;
            }
            hint(
                ui,
                pal,
                "The bridge continues the turn once, with \"Continue the interrupted work from where you left off.\". It never resends a prompt the agent already had, and skips a turn that waited for an answer, a usage limit, or a pause. A bridge you restart from Naron continues its turns regardless.",
            );
        });

        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Exec,
                Icon::Spark,
                "Notifications",
                Some("Alert while Naron is in the background"),
            );
            let mut on = self.settings.notifications_enabled;
            if checkbox_row(
                ui,
                pal,
                &mut on,
                "Background notifications (finished turn, question, or tool approval)",
                true,
                true,
            ) {
                self.settings.notifications_enabled = on;
                crate::notify::set_enabled(on);
                if on && platform::supports_notifications() && !platform::has_notification_permission() {
                    platform::request_notification_permission();
                }
                changed = true;
            }
            if platform::supports_notifications() {
                let granted = platform::has_notification_permission();
                hint(
                    ui,
                    pal,
                    if granted {
                        "Android notification permission is granted. Notifications clear automatically when you return to Naron."
                    } else {
                        "Android notification permission is not granted yet. Tap Allow notifications to enable alerts."
                    },
                );
                actions(ui, |ui| {
                    if !granted
                        && btn(ui, pal, Kind::Secondary, Size::Sm, None, "Allow notifications", true)
                            .clicked()
                    {
                        platform::request_notification_permission();
                    }
                    if btn(ui, pal, Kind::Ghost, Size::Sm, None, "Notification settings", true)
                        .clicked()
                    {
                        platform::open_notification_settings();
                    }
                });
            } else {
                hint(
                    ui,
                    pal,
                    "Native background notifications are delivered on Android when Naron is not in the foreground.",
                );
            }
        });

        if changed {
            self.mark_dirty();
        }
    }

    // ---------------------------------------------------------------------------------------
    // Sync
    // ---------------------------------------------------------------------------------------

    fn sync_tab(&mut self, ui: &mut Ui, s: &mut SettingsSheet, pal: &Palette) {
        let connected = self.connected();
        let live = s.fields_live;
        // ---- Global cloud conversations
        let mut cloud_act: Option<&str> = None;
        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Exec,
                Icon::Globe,
                "Global cloud conversations",
                Some("Sync chats across devices using one or more private Git locations"),
            );
            checkbox_row(
                ui,
                pal,
                &mut s.cloud.enabled,
                "Enable cloud conversation sync",
                false,
                true,
            );
            if !s.cloud.enabled {
                return;
            }
            col(ui, 12.0, |ui| {
                let active = s
                    .cloud
                    .locations
                    .iter()
                    .position(|l| l.id == s.cloud.active_location_id)
                    .unwrap_or(0);
                let mut pick = None;
                let mut add = false;
                pills_row(ui, |ui| {
                    for (i, l) in s.cloud.locations.iter().enumerate() {
                        let name = if l.name.is_empty() {
                            "Unnamed"
                        } else {
                            &l.name
                        };
                        if peer_pill(ui, pal, name, None, i == active).clicked() {
                            pick = Some(l.id.clone());
                        }
                    }
                    if peer_pill(ui, pal, "Location", Some(Icon::Plus), false)
                        .on_hover_text("Add another cloud location")
                        .clicked()
                    {
                        add = true;
                    }
                });
                if let Some(id) = pick {
                    s.cloud.active_location_id = id;
                    settings::mirror_active_location(&mut s.cloud);
                }
                if add {
                    let id = format!("loc-{}", time36());
                    let n = s.cloud.locations.len() + 1;
                    s.cloud.locations.push(CloudLocation {
                        id: id.clone(),
                        name: format!("Location {n}"),
                        repo_url: String::new(),
                        branch: "main".into(),
                        local_path: Some(String::new()),
                        enabled: true,
                        auto_sync: Some(false),
                    });
                    s.cloud.active_location_id = id;
                    settings::mirror_active_location(&mut s.cloud);
                }
                let n_locs = s.cloud.locations.len();
                let Some(ai) = s
                    .cloud
                    .locations
                    .iter()
                    .position(|l| l.id == s.cloud.active_location_id)
                else {
                    return;
                };
                let lid = s.cloud.locations[ai].id.clone();
                let busy = self.settings_live.cloud_busy;
                pbox(ui, pal, |ui| {
                    let loc = &mut s.cloud.locations[ai];
                    let cw = (ui.available_width() - 8.0) / 2.0;
                    let mut changed = false;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                        ui.allocate_ui_with_layout(
                            vec2(cw, 66.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                field(ui, pal, &[("Location name", false)], |ui| {
                                    changed |= input(
                                        ui,
                                        pal,
                                        live,
                                        format!("cloud-name-{lid}"),
                                        &mut loc.name,
                                        "Primary / Work",
                                        FieldKind::Text,
                                        false,
                                    )
                                    .changed;
                                });
                            },
                        );
                        ui.allocate_ui_with_layout(
                            vec2(cw, 66.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                field(ui, pal, &[("Branch", false)], |ui| {
                                    changed |= input(
                                        ui,
                                        pal,
                                        live,
                                        format!("cloud-branch-{lid}"),
                                        &mut loc.branch,
                                        "main",
                                        FieldKind::Url,
                                        true,
                                    )
                                    .changed;
                                });
                            },
                        );
                    });
                    field(ui, pal, &[("Private Git repository URL", false)], |ui| {
                        changed |= input(
                            ui,
                            pal,
                            live,
                            format!("cloud-repo-{lid}"),
                            &mut loc.repo_url,
                            "https://github.com/your-username/naron-cloud.git",
                            FieldKind::Url,
                            true,
                        )
                        .changed;
                    });
                    field(
                        ui,
                        pal,
                        &[(
                            "Local folder override (optional)",
                            false,
                        )],
                        |ui| {
                            let lp = loc.local_path.get_or_insert_with(String::new);
                            input(
                                ui,
                                pal,
                                live,
                                format!("cloud-path-{lid}"),
                                lp,
                                "Default cloud folder",
                                FieldKind::Url,
                                true,
                            );
                        },
                    );
                    checkbox_row(ui, pal, &mut loc.enabled, "Location enabled", true, true);
                    let mut auto = loc.auto_sync.unwrap_or(false);
                    if checkbox_row(
                        ui,
                        pal,
                        &mut auto,
                        "Auto-save & sync in background (on startup, after turns, every 5m)",
                        true,
                        true,
                    ) {
                        loc.auto_sync = Some(auto);
                        changed = true;
                    }
                    if changed {
                        settings::mirror_active_location(&mut s.cloud);
                    }
                    actions(ui, |ui| {
                        if btn(
                            ui,
                            pal,
                            Kind::Secondary,
                            Size::Sm,
                            None,
                            if busy { "Syncing…" } else { "Sync now" },
                            connected && !busy,
                        )
                        .clicked()
                        {
                            cloud_act = Some("sync");
                        }
                        if btn(
                            ui,
                            pal,
                            Kind::Secondary,
                            Size::Sm,
                            None,
                            "Initialize repo",
                            connected && !busy,
                        )
                        .on_hover_text(
                            "Initialize git repository, conversations/ folder, and README",
                        )
                        .clicked()
                        {
                            cloud_act = Some("init");
                        }
                        if btn(
                            ui,
                            pal,
                            Kind::Ghost,
                            Size::Sm,
                            None,
                            "Status",
                            connected && !busy,
                        )
                        .clicked()
                        {
                            cloud_act = Some("status");
                        }
                        if n_locs > 1
                            && btn(ui, pal, Kind::Danger, Size::Sm, None, "Remove", true).clicked()
                        {
                            cloud_act = Some("remove");
                        }
                    });
                });
                if !self.settings_live.cloud_log.is_empty() {
                    pre(
                        ui,
                        pal,
                        "cloud-log",
                        &self.settings_live.cloud_log.clone(),
                        140.0,
                        12.0,
                    );
                }
            });
        });
        if let Some(a) = cloud_act {
            if a == "remove" {
                let id = s.cloud.active_location_id.clone();
                s.cloud.locations.retain(|l| l.id != id);
                if let Some(first) = s.cloud.locations.first() {
                    s.cloud.active_location_id = first.id.clone();
                }
                settings::mirror_active_location(&mut s.cloud);
            } else {
                self.run_cloud(a, s);
            }
        }

        // ---- Config sync
        let mut sync_act: Option<(&str, Option<BranchSyncDirection>)> = None;
        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Search,
                Icon::Branch,
                "Config sync",
                Some("Choose a base agent config; other enabled agents sync as forks"),
            );
            checkbox_row(
                ui,
                pal,
                &mut s.sync.enabled,
                "Sync agent setup directories with Git (optional)",
                false,
                true,
            );
            if !s.sync.enabled {
                return;
            }
            let busy = self.settings_live.sync_busy;
            col(ui, 12.0, |ui| {
                field(ui, pal, &[("Git repository URL", false)], |ui| {
                    input(
                        ui,
                        pal,
                        live,
                        "sync-repo",
                        &mut s.sync.repo_url,
                        "https://github.com/your-username/agent-setup.git",
                        FieldKind::Url,
                        true,
                    );
                });
                field(ui, pal, &[("Base config agent", false)], |ui| {
                    let cur = settings::SYNC_AGENTS
                        .iter()
                        .position(|a| a.0 == s.sync.base_agent)
                        .unwrap_or(0);
                    let labels: Vec<&str> = settings::SYNC_AGENTS.iter().map(|a| a.1).collect();
                    if let Some(i) = segmented(ui, pal, "base-agent", &labels, cur) {
                        let key = settings::SYNC_AGENTS[i].0;
                        s.sync = settings::ensure_sync_targets(&s.sync);
                        s.sync.base_agent = key.into();
                        if let Some(t) = s.sync.targets.get_mut(key) {
                            t.enabled = true;
                        }
                        s.sync = settings::ensure_sync_targets(&s.sync);
                    }
                    hint(
                        ui,
                        pal,
                        "The base agent owns the primary config; other enabled agents sync as branches/forks. Leave unused agents unchecked to skip them cleanly.",
                    );
                });
                // .sync-targets-list
                col(ui, 8.0, |ui| {
                    for (key, label, dir, default_branch) in settings::SYNC_AGENTS {
                        let is_base = s.sync.base_agent == key;
                        let Some(t) = s.sync.targets.get_mut(key) else {
                            continue;
                        };
                        if sync_target_row(
                            ui,
                            pal,
                            live,
                            key,
                            label,
                            dir,
                            default_branch,
                            is_base,
                            t,
                        ) {
                            s.sync = settings::ensure_sync_targets(&s.sync);
                        }
                    }
                });
                checkbox_row(
                    ui,
                    pal,
                    &mut s.sync.auto_sync,
                    "Auto-sync enabled configs in background (startup + every 5m)",
                    true,
                    true,
                );
                actions(ui, |ui| {
                    if btn(
                        ui,
                        pal,
                        Kind::Secondary,
                        Size::Sm,
                        None,
                        if busy { "Syncing…" } else { "Pull & Apply" },
                        connected && !busy,
                    )
                    .clicked()
                    {
                        sync_act = Some(("pull", None));
                    }
                    if btn(
                        ui,
                        pal,
                        Kind::Secondary,
                        Size::Sm,
                        None,
                        "Commit & Push",
                        connected && !busy,
                    )
                    .clicked()
                    {
                        sync_act = Some(("push", None));
                    }
                    if btn(
                        ui,
                        pal,
                        Kind::Ghost,
                        Size::Sm,
                        None,
                        "Status",
                        connected && !busy,
                    )
                    .clicked()
                    {
                        sync_act = Some(("status", None));
                    }
                });
                pbox(ui, pal, |ui| {
                    let base_branch =
                        s.sync
                            .targets
                            .get(&s.sync.base_agent)
                            .map_or("main".to_owned(), |t| {
                                if t.branch.is_empty() {
                                    "main".into()
                                } else {
                                    t.branch.clone()
                                }
                            });
                    field(
                        ui,
                        pal,
                        &[
                            ("Sync base branch (", false),
                            (&base_branch, true),
                            (") with another branch", false),
                        ],
                        |ui| {
                            input(
                                ui,
                                pal,
                                live,
                                "sync-peer-branch",
                                &mut s.sync.sync_peer_branch,
                                "e.g. main-laptop, main-phone",
                                FieldKind::Url,
                                false,
                            );
                        },
                    );
                    let can = connected && !busy && !s.sync.sync_peer_branch.trim().is_empty();
                    let tip = |d: &str| {
                        if s.sync.sync_peer_branch.trim().is_empty() {
                            "Enter another branch name first".to_owned()
                        } else {
                            d.to_owned()
                        }
                    };
                    actions(ui, |ui| {
                        if btn(
                            ui,
                            pal,
                            Kind::Secondary,
                            Size::Sm,
                            None,
                            "Merge into base",
                            can,
                        )
                        .on_hover_text(tip("Merge the other branch into the base branch"))
                        .clicked()
                        {
                            sync_act = Some(("branch", Some(BranchSyncDirection::PullIntoBase)));
                        }
                        if btn(
                            ui,
                            pal,
                            Kind::Secondary,
                            Size::Sm,
                            None,
                            "Sync to branch",
                            can,
                        )
                        .on_hover_text(tip("Merge the base branch into the other branch"))
                        .clicked()
                        {
                            sync_act = Some(("branch", Some(BranchSyncDirection::PushToOther)));
                        }
                        if btn(ui, pal, Kind::Ghost, Size::Sm, None, "Two-way sync", can)
                            .on_hover_text(tip("Bidirectional sync between base and other branch"))
                            .clicked()
                        {
                            sync_act = Some(("branch", Some(BranchSyncDirection::Bidirectional)));
                        }
                    });
                });
                if !self.settings_live.sync_log.is_empty() {
                    pre(
                        ui,
                        pal,
                        "sync-log",
                        &self.settings_live.sync_log.clone(),
                        140.0,
                        12.0,
                    );
                }
            });
        });
        if let Some((a, dir)) = sync_act {
            self.run_setup_sync(a, dir, s);
        }

        // ---- Naron config in Git
        let mut config_host_act: Option<bool> = None;
        section(ui, pal, |ui| {
            section_head(
                ui,
                pal,
                Tone::Web,
                Icon::Globe,
                "Naron config in Git",
                Some("Upload or download settings, themes, look overrides, defaults, and shortcuts"),
            );
            let busy = self.settings_live.config_host_busy;
            col(ui, 12.0, |ui| {
                field(ui, pal, &[("Config repository", false)], |ui| {
                    input(
                        ui,
                        pal,
                        live,
                        "config-host-repo",
                        &mut s.config_host.repo_url,
                        "Uses Config sync / ~/.claude repo when blank",
                        FieldKind::Url,
                        true,
                    );
                });
                field(ui, pal, &[("Config branch", false)], |ui| {
                    input(
                        ui,
                        pal,
                        live,
                        "config-host-branch",
                        &mut s.config_host.branch,
                        crate::config_host::DEFAULT_BRANCH,
                        FieldKind::Url,
                        true,
                    );
                });
                actions(ui, |ui| {
                    if btn(
                        ui,
                        pal,
                        Kind::Secondary,
                        Size::Sm,
                        None,
                        if busy { "Working…" } else { "Upload" },
                        connected && !busy,
                    )
                    .clicked()
                    {
                        config_host_act = Some(false);
                    }
                    if btn(
                        ui,
                        pal,
                        Kind::Ghost,
                        Size::Sm,
                        None,
                        "Download & apply",
                        connected && !busy,
                    )
                    .clicked()
                    {
                        config_host_act = Some(true);
                    }
                });
                hint(
                    ui,
                    pal,
                    "Use a private repository and a dedicated branch (not main/master). Bridge tokens, Direct API keys, and machine-local targets are never uploaded.",
                );
                if !self.settings_live.config_host_log.is_empty() {
                    pre(
                        ui,
                        pal,
                        "config-host-log",
                        &self.settings_live.config_host_log.clone(),
                        120.0,
                        12.0,
                    );
                }
            });
        });
        if let Some(is_pull) = config_host_act {
            self.run_config_host(is_pull, s);
        }
    }

    fn run_config_host(&mut self, is_pull: bool, s: &mut SettingsSheet) {
        s.config_host.clean();
        self.settings.config_host = s.config_host.clone();
        self.mark_dirty();
        let repo = if s.config_host.repo_url.is_empty() {
            s.sync.repo_url.trim().to_owned()
        } else {
            s.config_host.repo_url.clone()
        };
        let branch = s.config_host.branch.clone();
        if self.conn.is_demo() {
            self.toast(if is_pull {
                "Downloaded Naron config (demo)"
            } else {
                "Uploaded Naron config (demo)"
            });
            return;
        }
        let req = if is_pull {
            request::config_host_pull(&repo, &branch)
        } else {
            match crate::config_host::PortableSettings::from_settings(&self.settings).to_json() {
                Ok(content) => request::config_host_push(&repo, &branch, &content),
                Err(err) => {
                    self.settings_live.config_host_log = err.clone();
                    self.toast(err);
                    return;
                }
            }
        };
        self.settings_live.config_host_busy = true;
        self.settings_live.config_host_log = if is_pull {
            format!("Downloading Naron config from {branch}…")
        } else {
            format!("Uploading Naron config to {branch}…")
        };
        self.settings_live.config_host_req = self.conn.send(req);
    }

    fn apply_reloaded_settings(&mut self) {
        self.backdrop
            .set_theme(self.settings.theme, &self.settings.custom_palette, false);
        self.backdrop.set_accent_preset(self.settings.look.accent, false);
        self.backdrop.set_follow_agent(self.settings.follow_agent, false);
        crate::keyboard::set_shortcuts(&self.settings.shortcuts);
        for b in Backend::ALL {
            if let Some(m) = self.settings.agents.default_model(b) {
                self.composer.set_model_pref(b, m);
            }
        }
        let active_model = self.composer.selected_model(self.settings.agent, None).to_owned();
        self.composer.effort_pref = self.settings.agents.effective_effort(&active_model).to_owned();
        let fallback_mode = self.composer.mode_pref.clone();
        self.composer.mode_pref = self
            .settings
            .agents
            .effective_mode(self.settings.agent, &fallback_mode)
            .to_owned();
        if let Some(sheet) = self.sheet.as_mut() {
            sheet.sync = settings::ensure_sync_targets(&self.settings.sync);
            sheet.cloud = settings::ensure_cloud_locations(&self.settings.cloud);
            sheet.palette = self.settings.custom_palette.clone();
            sheet.editor = self.settings.editor_pref.clone();
            sheet.default_agent = self.settings.agent;
            sheet.agents = self.settings.agents.clone();
            if sheet.agents.title_prompt.trim().is_empty() {
                sheet.agents.title_prompt = naron_core::title::DEFAULT_TITLE_PROMPT.to_owned();
            }
            sheet.shortcuts = self.settings.shortcuts.clone();
            sheet.keys_error.clear();
        }
        self.conn.send(self.settings.sync.configure_request());
        self.conn.send(self.settings.cloud.configure_request());
        self.mark_dirty();
    }

    /// web Sync now / Initialize repo / Status (save first, except Status).
    fn run_cloud(&mut self, action: &str, s: &mut SettingsSheet) {
        let clean = settings::clean_cloud(&s.cloud);
        if action != "status" {
            self.settings.cloud = clean.clone();
            self.conn.send(clean.configure_request());
            self.mark_dirty();
        }
        let loc = clean.active_location(Some(&s.cloud.active_location_id));
        if self.conn.is_demo() {
            self.toast(format!("Cloud {action} ({}) (demo)", loc.name));
            return;
        }
        let l = &mut self.settings_live;
        l.cloud_busy = true;
        l.cloud_log = format!(
            "Running cloud {action} ({} · {})…",
            loc.name,
            if loc.branch.is_empty() {
                "main"
            } else {
                &loc.branch
            }
        );
        l.cloud_job = (action.to_owned(), loc.name.clone());
        let msg = if action == "init" {
            request::cloud_init(&loc)
        } else {
            request::cloud_action(action, &loc)
        };
        l.cloud_req = self.conn.send(msg);
        if self.settings_live.cloud_req.is_none() {
            self.settings_live.cloud_busy = false;
            self.settings_live.cloud_log = format!("Cloud {action} failed: not connected");
        }
    }

    /// web Pull & Apply / Commit & Push / Status and the branch merges.
    pub(crate) fn run_setup_sync(
        &mut self,
        action: &str,
        dir: Option<BranchSyncDirection>,
        s: &mut SettingsSheet,
    ) {
        let clean = settings::clean_sync(&s.sync);
        if action != "status" {
            self.settings.sync = clean.clone();
            self.conn.send(clean.configure_request());
            self.mark_dirty();
        }
        let base_branch = clean
            .targets
            .get(&clean.base_agent)
            .map_or("main".to_owned(), |t| t.branch.clone());
        let other = clean.sync_peer_branch.clone();
        if self.conn.is_demo() {
            self.toast(match dir {
                Some(d) => format!("Branch sync ({other}, {}) (demo)", d.as_str()),
                None => format!("Sync {action} (demo)"),
            });
            return;
        }
        let l = &mut self.settings_live;
        l.sync_busy = true;
        let msg = match dir {
            Some(d) => {
                l.sync_log = format!("Syncing {base_branch} ↔ {other} ({})…", d.as_str());
                l.sync_branch = Some((base_branch, other.clone()));
                request::sync_merge_branch(&clean, &other, d)
            }
            None => {
                l.sync_log = format!(
                    "Running git {action} ({} · {base_branch})…",
                    clean.base_agent
                );
                request::sync_action(action, &clean, None)
            }
        };
        l.sync_req = self.conn.send(msg);
        if self.settings_live.sync_req.is_none() {
            self.settings_live.sync_busy = false;
            self.settings_live.sync_log = "Sync failed: not connected".into();
        }
    }

    // ---------------------------------------------------------------------------------------
    // About: diagnostics + versions footer
    // ---------------------------------------------------------------------------------------

    fn about_tab(&mut self, ui: &mut Ui, s: &mut SettingsSheet, pal: &Palette) {
        const ACRUX_URL: &str = "https://chlebqowy.github.io/acrux";
        if !s.acrux_checked && s.acrux_probe.is_none() {
            let ctx = ui.ctx().clone();
            s.acrux_probe = Some(naron_proto::https::HttpsProbe::start(
                ACRUX_URL,
                move || ctx.request_repaint(),
            ));
        }
        if let Some(available) = s.acrux_probe.as_ref().and_then(|probe| probe.poll()) {
            s.acrux_available = available;
            s.acrux_checked = true;
            s.acrux_probe = None;
        }
        const SUPPORT_EMAIL: Option<&str> = None;
        const TRACKER: &str = "https://github.com/Chlebqowy/naron/issues";
        section(ui, pal, |ui| {
            section_head(ui, pal, Tone::Web, Icon::Spark, "Report an issue", None);
            if SUPPORT_EMAIL.is_none() {
                hint(ui, pal, "Email reporting is not configured yet.");
            }
            actions(ui, |ui| {
                if btn(ui, pal, Kind::Primary, Size::Sm, None, "Report on GitHub", true).clicked() {
                    platform::open_url(ui.ctx(), &format!("{TRACKER}/new"));
                }
                if btn(ui, pal, Kind::Secondary, Size::Sm, None, "View issues", true).clicked() {
                    platform::open_url(ui.ctx(), TRACKER);
                }
                if btn(ui, pal, Kind::Secondary, Size::Sm, None, "Email", SUPPORT_EMAIL.is_some()).clicked()
                    && let Some(address) = SUPPORT_EMAIL
                {
                    let version = crate::version::display(env!("CARGO_PKG_VERSION"));
                    let body = format!("Naron {version} ({} {})\r\n\r\nWhat happened?\r\n\r\nSteps to reproduce\r\n\r\nExpected result\r\n", std::env::consts::OS, std::env::consts::ARCH);
                    let body = crate::pct_encode(&body);
                    platform::open_url(ui.ctx(), &format!("mailto:{address}?subject=Naron%20issue&body={body}"));
                }
            });
        });
        if s.acrux_available {
            section(ui, pal, |ui| {
                section_head(
                    ui,
                    pal,
                    Tone::Web,
                    Icon::Spark,
                    "Acrux on desktop",
                    Some("Explore Acrux, the desktop companion for Naron."),
                );
                if btn(ui, pal, Kind::Secondary, Size::Sm, None, "Visit Acrux", true).clicked() {
                    platform::open_url(ui.ctx(), ACRUX_URL);
                }
            });
        }
        let connected = self.connected();
        let ctx = ui.ctx().clone();
        section(ui, pal, |ui| {
            section_head(ui, pal, Tone::Search, Icon::Terminal, "Diagnostics", None);
            hint(
                ui,
                pal,
                "The event log records agent CLI checks, installs and sign-ins. The crash log keeps app and bridge crashes. The terminal log (off by default) records what the terminal editor and shell printed.",
            );
            let mut rec = self.settings_live.terminal_log_enabled;
            if checkbox_row(
                ui,
                pal,
                &mut rec,
                "Record terminal sessions to a separate log",
                false,
                connected,
            ) {
                self.settings_live.terminal_log_enabled = rec;
                self.conn.send(request::logs_set_terminal(rec));
            }
            let busy = self.settings_live.logs_loading;
            let mut toggle = None;
            let mut copy = false;
            actions(ui, |ui| {
                for (view, label) in [
                    (LogView::Events, "Event log"),
                    (LogView::Terminal, "Terminal log"),
                    (LogView::Crashes, "Crash log"),
                ] {
                    let kind = if s.log_view == Some(view) {
                        Kind::Primary
                    } else {
                        Kind::Secondary
                    };
                    // The app's own crashes are readable without a bridge.
                    let enabled = view == LogView::Crashes || (connected && !busy);
                    if btn(ui, pal, kind, Size::Sm, None, label, enabled).clicked() {
                        toggle = Some(view);
                    }
                }
                if s.log_view.is_some()
                    && btn(ui, pal, Kind::Ghost, Size::Sm, None, "Copy", true).clicked()
                {
                    copy = true;
                }
            });
            if let Some(view) = toggle {
                if s.log_view == Some(view) {
                    s.log_view = None;
                } else {
                    s.log_view = Some(view);
                    if view == LogView::Crashes {
                        s.app_crashes = self
                            .store
                            .as_deref()
                            .map(crate::crash::read)
                            .unwrap_or_default();
                    }
                    if connected {
                        self.settings_live.logs_loading = true;
                        self.conn.send(request::logs_read());
                    }
                }
            }
            if let Some(view) = s.log_view {
                let l = &self.settings_live;
                let text = match view {
                    LogView::Events if l.logs_events.is_empty() => "(empty)".to_owned(),
                    LogView::Events => l.logs_events.clone(),
                    LogView::Terminal if !l.logs_terminal.is_empty() => l.logs_terminal.clone(),
                    LogView::Terminal if !l.terminal_log_enabled => {
                        "Terminal logging is off. Turn it on above, then use a terminal tab.".into()
                    }
                    LogView::Terminal => "(empty)".into(),
                    LogView::Crashes => {
                        let part = |t: &str| match t.trim_end() {
                            "" => "(none)".to_owned(),
                            t => t.to_owned(),
                        };
                        let bridge = if connected {
                            part(&l.logs_crashes)
                        } else {
                            "(not connected)".into()
                        };
                        format!("--- app ---\n{}\n\n--- bridge ---\n{bridge}", part(&s.app_crashes))
                    }
                };
                if copy {
                    let label = match view {
                        LogView::Events => "event log",
                        LogView::Terminal => "terminal log",
                        LogView::Crashes => "crash log",
                    };
                    self.copy(&ctx, &text, label);
                }
                pre(ui, pal, "diag-log", &text, 280.0, 11.0);
            }
        });

        let Some(v) = self.settings_live.version_info.clone() else {
            return;
        };
        let (fps, worst) = self.frame_stats();
        let mut refresh = false;
        // .version-footer
        section(ui, pal, |ui| {
            let (head, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
            let g = TextStyle::new(Family::Display, Weight::W700, 12.0)
                .tracking(0.06)
                .galley(ui, "SYSTEM & VERSIONS", pal.text_muted);
            ui.painter().galley(
                pos2(head.left(), head.center().y - g.size().y / 2.0),
                g,
                pal.text_muted,
            );
            ui.scope_builder(
                UiBuilder::new()
                    .max_rect(head)
                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                |ui| {
                    refresh = btn(
                        ui,
                        pal,
                        Kind::Ghost,
                        Size::Refresh,
                        Some(Icon::Refresh),
                        "Refresh",
                        connected,
                    )
                    .on_hover_text("Refresh detected CLI and setup versions")
                    .clicked();
                },
            );

            let st = |k: &str| {
                v.get(k)
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned)
            };
            let termux_host =
                st("termuxVersion").is_some() || st("hostKind").as_deref() == Some("termux");
            let mut rows: Vec<(String, String, Option<String>)> = Vec::new();
            let app_v = crate::version::display(env!("CARGO_PKG_VERSION"));
            let app_tag = crate::platform::app_build_tag()
                .map(|t| match t.split_once('-') {
                    Some((_, suffix)) => format!("{app_v}-{suffix}"),
                    None => format!("{app_v}-native"),
                })
                .or_else(|| Some(format!("{app_v}-native")));
            let app_compat = format!("B{} P{}", crate::version::BRIDGE_COMPAT, crate::version::PEER_COMPAT);
            rows.push(("Naron app".into(), format!("v{app_v} · {app_compat}"), app_tag));
            let bridge_v = st("bridgeVersion").or_else(|| {
                self.conn
                    .hello
                    .as_ref()
                    .map(|h| h.version.clone())
                    .filter(|s| !s.is_empty())
            });
            let bridge_tag = st("bridgeBuildTag").filter(|t| Some(t) != bridge_v.as_ref());
            // Older bridges don't report a compatibility number.
            let bridge_compat = v
                .get("bridgeCompat")
                .and_then(Value::as_u64)
                .map_or(String::new(), |c| format!(" · B{c}"));
            rows.push((
                "Bridge".into(),
                bridge_v.map_or("Offline".into(), |b| format!("v{}{bridge_compat}", crate::version::display(&b))),
                bridge_tag,
            ));
            let host = if termux_host {
                [
                    st("termuxVersion").map_or("Termux".into(), |t| format!("Termux {t}")),
                    st("termuxSetupVersion")
                        .map(|s| format!("setup {s}"))
                        .unwrap_or_default(),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
            } else {
                [
                    st("termuxSetupVersion")
                        .or(st("hostKind"))
                        .unwrap_or_else(|| "PC".into()),
                    st("nodeVersion")
                        .map(|n| format!("Node {}", n.trim_start_matches('v')))
                        .unwrap_or_default(),
                ]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(" · ")
            };
            rows.push((
                if termux_host {
                    "Termux setup"
                } else {
                    "Host runtime"
                }
                .into(),
                host,
                None,
            ));
            if let Some(m) = v
                .get("editors")
                .and_then(|e| e.get("micro"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                rows.push(("Micro editor".into(), m.to_owned(), None));
            }
            if fps > 0.0 {
                rows.push((
                    "Renderer".into(),
                    format!("{fps:.0} fps · worst {worst:.0} ms"),
                    None,
                ));
            }
            version_grid(ui, pal, &rows);

            let g = TextStyle::new(Family::Sans, Weight::W700, 11.0)
                .tracking(0.05)
                .galley(ui, "AGENTS", pal.text_muted);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 16.5), Sense::hover());
            ui.painter().galley(
                pos2(r.left(), r.center().y - g.size().y / 2.0),
                g,
                pal.text_muted,
            );
            let agents = [
                (Backend::Agy, "Antigravity (agy)"),
                (Backend::Claude, "Claude Code"),
                (Backend::Codex, "Codex"),
                (Backend::Kimi, "Kimi Code CLI"),
                (Backend::Local, "Local LLM"),
            ];
            let cw = (ui.available_width() - 8.0) / 2.0;
            for pair in agents.chunks(2) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                    for (b, name) in pair {
                        let info = v.get("agents").and_then(|a| a.get(b.as_str()));
                        let installed = info
                            .and_then(|i| i.get("installed"))
                            .and_then(Value::as_bool)
                            .unwrap_or(false);
                        let ver = info
                            .and_then(|i| i.get("version"))
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                            .unwrap_or("Installed");
                        version_agent_pill(ui, pal, cw, name, installed, ver);
                    }
                });
                ui.add_space(0.0);
            }
        });
        if refresh {
            if self.conn.is_demo() {
                self.toast("Versions up to date (demo)");
            } else {
                self.conn.send(request::versions_refresh());
            }
        }
    }
}

/// Copies the valid hex colours of `draft` into `out`; returns whether anything changed.
fn apply_palette(out: &mut CustomPalette, draft: &CustomPalette) -> bool {
    let mut changed = false;
    for (o, d) in [
        (&mut out.bg, &draft.bg),
        (&mut out.surface, &draft.surface),
        (&mut out.accent, &draft.accent),
        (&mut out.text, &draft.text),
    ] {
        if valid_hex(d).is_some() && o != d {
            *o = d.trim().to_owned();
            changed = true;
        }
    }
    // scheme colours can also be cleared
    for agent in SCHEME_AGENTS.map(crate::agent_of) {
        for (o, d) in out.scheme_mut(agent).iter_mut().zip(draft.scheme(agent)) {
            let d = d.trim();
            if (d.is_empty() || valid_hex(d).is_some()) && o != d {
                *o = d.to_owned();
                changed = true;
            }
        }
    }
    changed
}

/// web `addPeer` on the draft list.
fn add_draft_peer(s: &mut SettingsSheet, kind: TargetKind, init: Option<settings::Pairing>) {
    let k = if kind == TargetKind::Phone {
        "phone"
    } else {
        "pc"
    };
    let id = format!("peer-{k}-{}", time36());
    let n = s.targets.iter().filter(|t| t.kind == kind).count() + 1;
    let init = init.unwrap_or_default();
    s.targets.push(BridgeTarget {
        id: id.clone(),
        kind,
        label: init.label.unwrap_or_else(|| {
            if kind == TargetKind::Phone {
                format!("Phone {n}")
            } else {
                format!("PC {n}")
            }
        }),
        url: init
            .url
            .unwrap_or_else(|| "https://192.168.1.100:8787".into()),
        hide_url: false,
        deck_paired: false,
        fingerprint: init.fingerprint,
        token: init.token.unwrap_or_default(),
        default_workspace: if kind == TargetKind::Phone {
            "/data/data/com.termux/files/home".into()
        } else {
            String::new()
        },
    });
    s.editing = id;
    s.url_error.clear();
}

// =============================================================================================
// Widgets (styles.css values; 1 CSS px = 1 pt)
// =============================================================================================

/// A text style with the body's `line-height: 1.5`, scaled for Android text size.
fn ts(f: Family, w: Weight, size: f32) -> TextStyle {
    TextStyle::web(f, w, size).line_height(1.5)
}

/// A flex column with `gap`.
fn col<R>(ui: &mut Ui, gap: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = gap;
        add(ui)
    })
    .inner
}

/// One line of text (no wrap) in a box `line-height` tall.
fn line(ui: &mut Ui, st: TextStyle, text: &str, colour: Color32) -> Response {
    let g = st.galley(ui, text, colour);
    let h = st.size * st.line_height.unwrap_or(1.5);
    let (r, resp) = ui.allocate_exact_size(
        vec2(g.size().x.min(ui.available_width()), h),
        Sense::hover(),
    );
    ui.painter().with_clip_rect(r.expand(2.0)).galley(
        pos2(r.left(), r.center().y - g.size().y / 2.0),
        g,
        colour,
    );
    resp
}

/// Wrapped text at the available width.
fn para(ui: &mut Ui, st: TextStyle, text: &str, colour: Color32) {
    let g = st.galley_wrapped(ui, text, colour, ui.available_width());
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, colour);
}

/// `.field-hint`: consistent 12 px muted body text across all settings tabs.
fn hint(ui: &mut Ui, pal: &Palette, text: &str) {
    para(
        ui,
        TextStyle::web(Family::Sans, Weight::W400, 12.0).line_height(1.45),
        text,
        pal.text_muted,
    );
}

/// `.field-label`: 12 px 600 `--text-secondary`.
fn field_label(ui: &mut Ui, pal: &Palette, text: &str) {
    para(
        ui,
        ts(Family::Sans, Weight::W600, 12.0),
        text,
        pal.text_secondary,
    );
}

/// A `.field-label` with `<code>` parts (mono).
fn label_parts(ui: &mut Ui, pal: &Palette, parts: &[(&str, bool)]) {
    let mut job = egui::text::LayoutJob::default();
    for (text, code) in parts {
        let st = if *code {
            ts(Family::Mono, Weight::W600, 12.0)
        } else {
            ts(Family::Sans, Weight::W600, 12.0)
        };
        job.append(text, 0.0, st.format(pal.text_secondary));
    }
    job.wrap.max_width = ui.available_width();
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, pal.text_secondary);
}

/// `.field`: label + control, gap 4.
fn field<R>(
    ui: &mut Ui,
    pal: &Palette,
    label: &[(&str, bool)],
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    col(ui, 4.0, |ui| {
        label_parts(ui, pal, label);
        add(ui)
    })
}

/// `.sync-section`: 1 px top border, padding-top 16, gap 12.
fn section<R>(ui: &mut Ui, pal: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    let top = ui.cursor().top();
    let r = Rect::from_min_size(
        pos2(ui.max_rect().left(), top),
        vec2(ui.available_width(), 1.0),
    );
    ui.painter().rect_filled(r, 0.0, pal.border);
    ui.add_space(17.0);
    col(ui, 12.0, add)
}

/// `.settings-section-head`: 36 px tone icon tile + title (+ sub).
fn section_head(
    ui: &mut Ui,
    pal: &Palette,
    tone: Tone,
    icon: Icon,
    title: &str,
    sub: Option<&str>,
) {
    let w = ui.available_width();
    let text_w = w - 36.0 - 12.0;
    let tg = TextStyle::web(Family::Display, Weight::W700, 14.0)
        .line_height(1.3)
        .galley_wrapped(ui, title, pal.text, text_w);
    let sg = sub.map(|s| {
        TextStyle::web(Family::Sans, Weight::W400, 12.0)
            .line_height(1.45)
            .galley_wrapped(ui, s, pal.text_muted, text_w)
    });
    let text_h = tg.size().y + sg.as_ref().map_or(0.0, |g| g.size().y);
    let h = text_h.max(36.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let tile = Rect::from_min_size(pos2(r.left(), r.center().y - 18.0), vec2(36.0, 36.0));
    let c = pal.tone(tone);
    theme::gradient_rect(
        ui.painter(),
        tile,
        10.0,
        &Gradient::new(
            135.0,
            &[(0.0, fade(c, 0.24)), (1.0, fade(pal.tone_2(tone), 0.24))],
        ),
    );
    paint_icon(ui.painter(), icon, tile.center(), 16.0, c);
    let mut y = r.center().y - text_h / 2.0;
    let x = tile.right() + 12.0;
    let th = tg.size().y;
    ui.painter().galley(pos2(x, y), tg, pal.text);
    y += th;
    if let Some(g) = sg {
        ui.painter().galley(pos2(x, y), g, pal.text_muted);
    }
}

/// What whoever holds a pairing link can do; Acrux shows the same words.
const PAIRING_WARNING: &str = "A paired device gets full control of the host: it can run commands, read and change files and use your signed-in agents. Pair only your own devices and keep the link private.";

/// A bordered surface box (`.pairing-box` etc.): `pad` (x, y), gap 8.
fn boxed<R>(
    ui: &mut Ui,
    pal: &Palette,
    pad: (i8, i8),
    gap: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(pad.0, pad.1))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            col(ui, gap, add)
        });
    let r = inner.response.rect;
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(r, 8.0, pal.surface),
            Shape::rect_stroke(
                r,
                8.0,
                Stroke::new(1.0, pal.border),
                egui::StrokeKind::Inside,
            ),
        ]),
    );
    inner.inner
}

/// `.pairing-box`: padding 12, gap 8, `--surface`, 1 px `--border`, radius 8.
fn pbox<R>(ui: &mut Ui, pal: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    boxed(ui, pal, (12, 12), 8.0, add)
}

/// `.sync-actions` / `.peer-pills` (wrapping rows).
fn actions<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    wrap_row(ui, 8.0, add)
}
fn pills_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    wrap_row(ui, 4.0, add)
}
fn wrap_row<R>(ui: &mut Ui, gap: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        add(ui)
    })
    .inner
}

/// `.auth-inline-form`: a centred row, gap 8; `add` gets the row width.
fn inline_form<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui, f32) -> R) -> R {
    let w = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        add(ui, w)
    })
    .inner
}

/// `.tool-pre` (+ `.sync-log` / `.diag-log` max height): code-bg box, mono text, scrolls.
fn pre(ui: &mut Ui, pal: &Palette, id: &str, text: &str, max_h: f32, size: f32) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical()
                .id_salt(id)
                .max_height(max_h - 18.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    para(
                        ui,
                        ts(Family::Mono, Weight::W400, size),
                        text,
                        pal.text_secondary,
                    );
                });
        });
    let r = inner.response.rect;
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(r, 8.0, pal.code_bg),
            Shape::rect_stroke(
                r,
                8.0,
                Stroke::new(1.0, pal.border),
                egui::StrokeKind::Inside,
            ),
        ]),
    );
}

/// `.termux-req-box`.
fn termux_req_box(ui: &mut Ui, pal: &Palette) {
    tinted_box(ui, pal, Tone::Edit, |ui| {
        let st = TextStyle::new(Family::Sans, Weight::W400, 12.0).line_height(1.5);
        let strong = TextStyle::new(Family::Sans, Weight::W600, 12.0).line_height(1.5);
        let code = TextStyle::new(Family::Mono, Weight::W400, 11.0).line_height(1.5);
        let mut job = egui::text::LayoutJob::default();
        for (t, s, c) in [
            ("Termux prerequisites:", strong, pal.text),
            (" Install ", st, pal.text_secondary),
            ("Termux from F-Droid", strong, pal.text),
            (" (not Play Store) and run ", st, pal.text_secondary),
            ("termux-setup-storage", code, pal.text),
            (" for storage access. After initial setup, Naron automatically updates & restarts Termux setup on every app update.", st, pal.text_secondary),
        ] {
            job.append(t, 0.0, s.format(c));
        }
        job.wrap.max_width = ui.available_width();
        let g = ui.fonts_mut(|f| f.layout_job(job));
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
        ui.painter().galley(r.min, g, pal.text_secondary);
    });
}

/// A box tinted with `tone` (`.termux-req-box`): 8 corners, tone wash and border.
fn tinted_box<R>(ui: &mut Ui, pal: &Palette, tone: Tone, add: impl FnOnce(&mut Ui) -> R) -> R {
    let tone = pal.tone(tone);
    let slot = ui.painter().add(Shape::Noop);
    ui.add_space(8.0 - ui.spacing().item_spacing.y.min(8.0)); // margin-top 8 (inside a 12 gap: collapses into it)
    let inner = egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    let r = inner.response.rect;
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(r, 8.0, mix(tone, 0.08, pal.surface)),
            Shape::rect_stroke(r, 8.0, Stroke::new(1.0, mix(tone, 0.35, pal.border)), egui::StrokeKind::Inside),
        ]),
    );
    inner.inner
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Size {
    /// base `.btn-*`: 44 tall, padding 16, 14 px.
    Md,
    /// `.btn-sm`: 36, padding 12, 12 px.
    Sm,
    /// `.btn-xs`: 28, padding 12, 12 px, pill, gap 4.
    Xs,
    /// `.version-refresh-btn` (`.btn-xs` 26 tall, padding 8).
    Refresh,
}

/// (height, padding, font size, radius, gap, icon size)
fn size_spec(size: Size) -> (f32, f32, f32, f32, f32, f32) {
    match size {
        Size::Md => (44.0, 16.0, 14.0, 8.0, 8.0, 16.0),
        Size::Sm => (36.0, 12.0, 12.0, 8.0, 8.0, 14.0),
        Size::Xs => (28.0, 12.0, 12.0, 8.0, 4.0, 12.0),
        Size::Refresh => (26.0, 8.0, 12.0, 16.0, 4.0, 12.0),
    }
}

fn btn_width(ui: &Ui, size: Size, icon: Option<Icon>, text: &str) -> f32 {
    let (_, pad, fs, _, gap, isz) = size_spec(size);
    let g = TextStyle::new(Family::Sans, Weight::W600, fs).galley(ui, text, Color32::WHITE);
    pad * 2.0 + g.size().x + icon.map_or(0.0, |_| isz + gap)
}

/// `brightness(k)`.
fn bright(c: Color32, k: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let f = |v: u8| ((v as f32 * k).round()).min(255.0) as u8;
    Color32::from_rgba_unmultiplied(f(r), f(g), f(b), a)
}

/// `.btn-primary|secondary|ghost|danger` in a size.
fn btn(
    ui: &mut Ui,
    pal: &Palette,
    kind: Kind,
    size: Size,
    icon: Option<Icon>,
    text: &str,
    enabled: bool,
) -> Response {
    let (h, _pad, fs, radius, gap, isz) = size_spec(size);
    let weight = if kind == Kind::Ghost {
        Weight::W500
    } else {
        Weight::W600
    };
    let st = TextStyle::new(Family::Sans, weight, fs);
    // Never wider than its row: a long label (a model name) is elided instead.
    let w = btn_width(ui, size, icon, text).min(ui.max_rect().width());
    let (rect, resp) = ui.allocate_exact_size(
        vec2(w, h),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    let hover = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let r = if pressed && kind != Kind::Ghost {
        Rect::from_center_size(rect.center(), rect.size() * 0.96)
    } else {
        rect
    };
    let mut p = ui.painter().clone();
    if !enabled {
        p.multiply_opacity(0.42);
    }
    let fg = match kind {
        Kind::Primary => pal.on_fill,
        Kind::Secondary => pal.text,
        Kind::Ghost if hover => pal.text,
        Kind::Ghost => pal.text_secondary,
        Kind::Danger => pal.danger,
    };
    match kind {
        Kind::Primary => {
            if enabled {
                fx::box_shadows(
                    &p,
                    r,
                    radius,
                    &[fx::BoxShadow::new(
                        0.0,
                        4.0,
                        16.0,
                        0.0,
                        fade(pal.agent[1], 0.35),
                    )],
                );
            }
            let g = if hover {
                Gradient::new(
                    pal.fill_grad.angle,
                    &pal.fill_grad
                        .stops()
                        .iter()
                        .map(|s| (s.pos, bright(s.color, 1.12)))
                        .collect::<Vec<_>>(),
                )
            } else {
                pal.fill_grad
            };
            theme::gradient_rect(&p, r, radius, &g);
            if enabled {
                fx::inset_highlight(&p, r, radius, 1.0, Color32::from_white_alpha(51));
            }
        }
        Kind::Secondary => {
            let g = if hover {
                Gradient::new(
                    120.0,
                    &[
                        (0.0, pal.surface_hover),
                        (1.0, mix(pal.agent[1], 0.16, pal.surface_raised)),
                    ],
                )
            } else {
                Gradient::new(
                    120.0,
                    &[
                        (0.0, pal.surface_raised),
                        (1.0, mix(pal.agent[1], 0.10, pal.surface)),
                    ],
                )
            };
            theme::gradient_rect(&p, r, radius, &g);
            p.rect_stroke(
                r,
                radius,
                Stroke::new(1.0, if hover { pal.border_strong } else { pal.border }),
                egui::StrokeKind::Inside,
            );
        }
        Kind::Ghost => {
            if hover || pressed {
                p.rect_filled(r, radius, pal.surface_raised);
            }
        }
        Kind::Danger => {
            let (a, b) = if hover { (0.26, 0.20) } else { (0.16, 0.12) };
            theme::gradient_rect(
                &p,
                r,
                radius,
                &Gradient::new(
                    120.0,
                    &[
                        (0.0, fade(pal.danger, a)),
                        (1.0, fade(pal.tone_2(Tone::Edit), b)),
                    ],
                ),
            );
            p.rect_stroke(
                r,
                radius,
                Stroke::new(1.0, fade(pal.danger, 0.4)),
                egui::StrokeKind::Inside,
            );
        }
    }
    let lead = icon.map_or(0.0, |_| isz + gap);
    let g = st.galley_ellipsized(ui, text, fg, w - lead - 2.0);
    let content_w = g.size().x + lead;
    let mut x = r.center().x - content_w / 2.0;
    if let Some(icon) = icon {
        paint_icon(&p, icon, pos2(x + isz / 2.0, r.center().y), isz, fg);
        x += isz + gap;
    }
    p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, fg);
    resp
}

/// `.peer-pill-btn` (`.seg-active` when selected): 34 tall, pill, 12 px 600.
fn peer_pill(
    ui: &mut Ui,
    pal: &Palette,
    text: &str,
    icon: Option<Icon>,
    selected: bool,
) -> Response {
    let fg = if selected {
        pal.on_fill
    } else {
        pal.text_secondary
    };
    let g = TextStyle::new(Family::Sans, Weight::W600, 12.0).galley(ui, text, fg);
    let lead = if icon.is_some() { 12.0 + 6.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0 + lead + g.size().x, 34.0), Sense::click());
    let label = if icon == Some(Icon::Plus) {
        format!("+ {text}")
    } else {
        text.to_owned()
    };
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, &label)
    });
    pill_bg(ui, pal, rect, selected, resp.hovered());
    let mut x = rect.left() + 12.0;
    if let Some(icon) = icon {
        paint_icon(ui.painter(), icon, pos2(x + 6.0, rect.center().y), 12.0, fg);
        x += lead;
    }
    ui.painter()
        .galley(pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
    resp
}

fn pill_bg(ui: &Ui, pal: &Palette, rect: Rect, selected: bool, hover: bool) {
    let p = ui.painter();
    let radius = pal.corners.pill(rect.height());
    if selected {
        fx::box_shadows(
            p,
            rect,
            radius,
            &[fx::BoxShadow::new(
                0.0,
                2.0,
                10.0,
                0.0,
                fade(pal.agent[1], 0.35),
            )],
        );
        theme::gradient_rect(p, rect, radius, &pal.fill_grad);
    } else {
        p.rect(
            rect,
            radius,
            pal.surface,
            Stroke::new(1.0, if hover { pal.border_strong } else { pal.border }),
            egui::StrokeKind::Inside,
        );
    }
}

/// `.settings-tab`: 32 tall pill, 12 px 600.
fn settings_tab(ui: &mut Ui, pal: &Palette, text: &str, selected: bool) -> Response {
    let hover_id = ui.next_auto_id();
    let hovered = ui
        .ctx()
        .read_response(hover_id)
        .is_some_and(|r| r.hovered());
    let fg = if selected {
        pal.on_fill
    } else if hovered {
        pal.text
    } else {
        pal.text_secondary
    };
    let g = TextStyle::new(Family::Sans, Weight::W600, 12.0).galley(ui, text, fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0 + g.size().x, 32.0), Sense::click());
    let rect = rect.translate(vec2(0.0, 0.0));
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, text));
    pill_bg(ui, pal, rect, selected, resp.hovered());
    ui.painter().galley(
        pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0),
        g,
        fg,
    );
    resp
}

/// `.segmented.font-switch`: full width, padding 3, gap 2, `flex: 1` buttons 36 tall.
fn segmented(
    ui: &mut Ui,
    pal: &Palette,
    id: &str,
    options: &[&str],
    selected: usize,
) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    let p = ui.painter();
    theme::gradient_rect(
        p,
        rect,
        16.0,
        &Gradient::new(
            120.0,
            &[
                (0.0, pal.surface_raised),
                (1.0, mix(pal.agent[1], 0.10, pal.surface)),
            ],
        ),
    );
    p.rect_stroke(
        rect,
        16.0,
        Stroke::new(1.0, pal.border),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(4.0);
    let n = options.len() as f32;
    let bw = (inner.width() - 2.0 * (n - 1.0)) / n;
    let mut out = None;
    for (i, label) in options.iter().enumerate() {
        let r = Rect::from_min_size(
            pos2(inner.left() + i as f32 * (bw + 2.0), inner.top()),
            vec2(bw, 36.0),
        );
        let resp = ui.interact(r, Id::unique(("seg", id, i)), Sense::click());
        let sel = i == selected;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, sel, *label));
        let fg = if sel {
            pal.on_fill
        } else if resp.hovered() {
            pal.text
        } else {
            pal.text_secondary
        };
        if sel {
            fx::box_shadows(
                ui.painter(),
                r,
                16.0,
                &[fx::BoxShadow::new(
                    0.0,
                    2.0,
                    10.0,
                    0.0,
                    fade(pal.agent[1], 0.35),
                )],
            );
            theme::gradient_rect(ui.painter(), r, 16.0, &pal.fill_grad);
        }
        let g = TextStyle::web(Family::Sans, Weight::W600, 12.0).galley(ui, label, fg);
        ui.painter().galley(r.center() - g.size() / 2.0, g, fg);
        if resp.clicked() && !sel {
            out = Some(i);
        }
    }
    out
}

/// `.checkbox-row` (`.checkbox-sub` = 12 px 400 secondary): Chromium's checkbox, 18 px,
/// `accent-color: var(--agent-2)`. Returns whether it changed.
fn checkbox_row(
    ui: &mut Ui,
    pal: &Palette,
    checked: &mut bool,
    label: &str,
    sub: bool,
    enabled: bool,
) -> bool {
    let st = if sub {
        ts(Family::Sans, Weight::W400, 12.0)
    } else {
        ts(Family::Sans, Weight::W500, 14.0)
    };
    let colour = if sub { pal.text_secondary } else { pal.text };
    let w = ui.available_width();
    let g = st.galley_wrapped(ui, label, colour, w - 26.0);
    let h = g.size().y.max(36.0);
    let (rect, resp) = ui.allocate_exact_size(
        vec2(w, h),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *checked, label));
    let mut p = ui.painter().clone();
    if !enabled {
        p.multiply_opacity(0.5);
    }
    let bx = Rect::from_min_size(pos2(rect.left(), rect.center().y - 9.0), vec2(18.0, 18.0));
    if *checked {
        p.rect_filled(bx, 4.0, pal.agent[1]);
        let pts = [
            pos2(bx.left() + 4.0, bx.center().y + 0.5),
            pos2(bx.left() + 7.5, bx.bottom() - 4.5),
            pos2(bx.right() - 3.5, bx.top() + 4.5),
        ];
        p.add(Shape::line(pts.to_vec(), Stroke::new(2.2, pal.on_fill)));
    } else {
        p.rect(
            bx,
            4.0,
            pal.surface,
            Stroke::new(1.5, pal.border_strong),
            egui::StrokeKind::Inside,
        );
    }
    p.galley(
        pos2(bx.right() + 8.0, rect.center().y - g.size().y / 2.0),
        g,
        colour,
    );
    if enabled && resp.clicked() {
        *checked = !*checked;
        return true;
    }
    false
}

struct InputOut {
    changed: bool,
    submitted: bool,
}

/// `.text-input` (`.mono-input`): 44 tall box around a native field (or, while the sheet moves,
/// the text painted in its place).
#[allow(clippy::too_many_arguments)]
fn input(
    ui: &mut Ui,
    pal: &Palette,
    live: bool,
    id: impl Into<String>,
    value: &mut String,
    hint_text: &str,
    kind: FieldKind,
    mono: bool,
) -> InputOut {
    input_h(ui, pal, live, id.into(), value, hint_text, kind, mono, 44.0)
}

#[allow(clippy::too_many_arguments)]
fn input_h(
    ui: &mut Ui,
    pal: &Palette,
    live: bool,
    id: String,
    value: &mut String,
    hint_text: &str,
    kind: FieldKind,
    mono: bool,
    h: f32,
) -> InputOut {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let slot = ui.painter().add(Shape::Noop);
    let fs: f32 = if mono { 12.0 } else { 14.0 };
    let field_kind = if mono && kind != FieldKind::Secret {
        FieldKind::Code
    } else {
        kind
    };
    let fh = (fs * 1.35).round();
    let inner = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.center().y - fh / 2.0),
        vec2(rect.width() - 24.0, fh),
    );
    let mut out = InputOut {
        changed: false,
        submitted: false,
    };
    let mut focused = false;
    let opts = TextFieldOptions {
        hint: hint_text,
        kind: field_kind,
        font_size: fs,
        text_colour: pal.text,
        hint_colour: pal.text_muted,
        accent: pal.agent[1],
        ..Default::default()
    };
    if live {
        // A detached child: `scope_builder` would move the cursor back up to the text's bottom,
        // so whatever follows would overlap the box.
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let o = text_field(&mut child, id, value, &opts);
        out = InputOut {
            changed: o.changed,
            submitted: o.submitted,
        };
        focused = o.focused;
    } else {
        crate::text_field::paint_hidden_field(ui, inner, value, &opts, true);
    }
    let mut shapes = Vec::new();
    if focused {
        let ring = egui::Shadow {
            offset: [0, 0],
            blur: 0,
            spread: 3,
            color: pal.agent_soft,
        };
        shapes.push(ring.as_shape(rect, egui::CornerRadius::same(8)).into());
    }
    shapes.push(Shape::rect_filled(rect, 8.0, pal.surface));
    shapes.push(Shape::rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, if focused { pal.agent[1] } else { pal.border }),
        egui::StrokeKind::Inside,
    ));
    ui.painter().set(slot, Shape::Vec(shapes));
    out
}

/// A multiline text input using the same field surface as [`input`], wrapping across `rows` lines.
#[allow(clippy::too_many_arguments)]
fn input_multiline(
    ui: &mut Ui,
    pal: &Palette,
    live: bool,
    id: impl Into<String>,
    value: &mut String,
    hint_text: &str,
    rows: usize,
) -> InputOut {
    let fs: f32 = 13.5;
    let line_h = (fs * 1.4).round();
    let pad_y = 10.0;
    let h = line_h * rows.max(2) as f32 + pad_y * 2.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let slot = ui.painter().add(Shape::Noop);
    let inner = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.top() + pad_y),
        vec2(rect.width() - 24.0, (rect.height() - pad_y * 2.0).max(line_h)),
    );
    let mut out = InputOut {
        changed: false,
        submitted: false,
    };
    let mut focused = false;
    let opts = TextFieldOptions {
        hint: hint_text,
        kind: FieldKind::Text,
        multiline: true,
        max_rows: rows.max(2),
        font_size: fs,
        text_colour: pal.text,
        hint_colour: pal.text_muted,
        accent: pal.agent[1],
        ..Default::default()
    };
    if live {
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let o = text_field(&mut child, id.into(), value, &opts);
        out = InputOut {
            changed: o.changed,
            submitted: o.submitted,
        };
        focused = o.focused;
    } else {
        crate::text_field::paint_hidden_field(ui, inner, value, &opts, true);
    }
    let mut shapes = Vec::new();
    if focused {
        let ring = egui::Shadow {
            offset: [0, 0],
            blur: 0,
            spread: 3,
            color: pal.agent_soft,
        };
        shapes.push(ring.as_shape(rect, egui::CornerRadius::same(8)).into());
    }
    shapes.push(Shape::rect_filled(rect, 8.0, pal.surface));
    shapes.push(Shape::rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, if focused { pal.agent[1] } else { pal.border }),
        egui::StrokeKind::Inside,
    ));
    ui.painter().set(slot, Shape::Vec(shapes));
    out
}

/// A `<select class="text-input">`: the closed box with its chevron; the options open inline
/// below it (an overlay would cover the native fields underneath).
fn select<T: Copy + PartialEq>(
    ui: &mut Ui,
    pal: &Palette,
    id: &str,
    options: &[(T, &str)],
    value: T,
    open: &mut bool,
) -> Option<T> {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let cur = options.iter().find(|o| o.0 == value).map_or("", |o| o.1);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, cur));
    let p = ui.painter();
    p.rect(
        rect,
        8.0,
        pal.surface,
        Stroke::new(1.0, if *open { pal.agent[1] } else { pal.border }),
        egui::StrokeKind::Inside,
    );
    let g = TextStyle::new(Family::Sans, Weight::W400, 14.0).galley(ui, cur, pal.text);
    p.galley(
        pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0),
        g,
        pal.text,
    );
    paint_icon(
        p,
        Icon::ChevronDown,
        pos2(rect.right() - 16.0, rect.center().y),
        14.0,
        pal.text,
    );
    if resp.clicked() {
        *open = !*open;
    }
    let mut out = None;
    if *open {
        boxed(ui, pal, (4, 4), 2.0, |ui| {
            for (v, label) in options {
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, *v == value, *label)
                });
                if *v == value {
                    ui.painter().rect_filled(r, 6.0, pal.agent_soft);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 6.0, pal.surface_raised);
                }
                let g =
                    TextStyle::new(Family::Sans, Weight::W400, 14.0).galley(ui, label, pal.text);
                ui.painter().galley(
                    pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0),
                    g,
                    pal.text,
                );
                if resp.clicked() {
                    out = Some(*v);
                    *open = false;
                }
            }
        });
        let _ = id;
    }
    out
}

/// `.custom-color-grid`: [`color_field`]s (label, value, default) two to a row; `group` keeps
/// equal labels of different grids apart. Returns whether any changed.
fn color_grid(ui: &mut Ui, pal: &Palette, live: bool, group: &str, cells: &mut [(&str, &mut String, String)]) -> bool {
    let cw = (ui.available_width() - 8.0) / 2.0;
    let mut any = false;
    for pair in cells.chunks_mut(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            for (label, value, default) in pair {
                ui.allocate_ui_with_layout(
                    vec2(cw, 42.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        any |= color_field(ui, pal, live, (group, label), value, default);
                    },
                );
            }
        });
    }
    any
}

/// `.color-field`: label, hex field, swatch (the web's `<input type=color>` is 28x24). While the
/// field is empty, `default` is its hint and swatch.
fn color_field(ui: &mut Ui, pal: &Palette, live: bool, (group, label): (&str, &str), value: &mut String, default: &str) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
    let p = ui.painter();
    p.rect(
        rect,
        8.0,
        pal.surface,
        Stroke::new(1.0, pal.border),
        egui::StrokeKind::Inside,
    );
    let g = TextStyle::new(Family::Sans, Weight::W400, 12.0).galley(ui, label, pal.text_secondary);
    let lw = g.size().x;
    p.galley(
        pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0),
        g,
        pal.text_secondary,
    );
    let sw = Rect::from_min_size(
        pos2(rect.right() - 12.0 - 28.0, rect.center().y - 12.0),
        vec2(28.0, 24.0),
    );
    let shown = if value.trim().is_empty() { default } else { value.as_str() };
    let swatch = valid_hex(shown).unwrap_or(Color32::TRANSPARENT);
    p.rect(
        sw.shrink(2.0),
        3.0,
        swatch,
        Stroke::new(1.0, pal.border_strong),
        egui::StrokeKind::Outside,
    );
    let fr = Rect::from_min_max(
        pos2(rect.left() + 12.0 + lw + 8.0, rect.top() + 1.0),
        pos2(sw.left() - 8.0, rect.bottom() - 1.0),
    );
    let mut changed = false;
    if fr.width() > 30.0 {
        {
            let mut field_ui = ui.new_child(UiBuilder::new().max_rect(fr));
            let ui = &mut field_ui;
            let fh = 17.0;
            let inner = Rect::from_min_size(
                pos2(fr.left(), fr.center().y - fh / 2.0),
                vec2(fr.width(), fh),
            );
            if live {
                ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                    let opts = TextFieldOptions {
                        hint: default,
                        kind: FieldKind::Code,
                        font_size: 12.0,
                        text_colour: pal.text,
                        hint_colour: pal.text_muted,
                        accent: pal.agent[1],
                        ..Default::default()
                    };
                    changed = text_field(ui, ("custom-colour", group, label), value, &opts).changed;
                });
            } else {
                let (text, colour) = if value.is_empty() {
                    (default, pal.text_muted)
                } else {
                    (value.as_str(), pal.text)
                };
                let g = TextStyle::new(Family::Mono, Weight::W400, 12.0).galley(ui, text, colour);
                ui.painter().galley(
                    pos2(inner.left(), inner.center().y - g.size().y / 2.0),
                    g,
                    colour,
                );
            }
        }
    }
    changed
}

/// Rounded rect with a dashed 1 px border (`border-style: dashed`).
fn dashed_rrect(p: &egui::Painter, r: Rect, radius: f32, colour: Color32) {
    let stroke = Stroke::new(1.0, colour);
    let r = r.shrink(0.5);
    let (dash, gap) = (3.0, 3.0);
    for (a, b) in [
        (
            pos2(r.left() + radius, r.top()),
            pos2(r.right() - radius, r.top()),
        ),
        (
            pos2(r.right(), r.top() + radius),
            pos2(r.right(), r.bottom() - radius),
        ),
        (
            pos2(r.right() - radius, r.bottom()),
            pos2(r.left() + radius, r.bottom()),
        ),
        (
            pos2(r.left(), r.bottom() - radius),
            pos2(r.left(), r.top() + radius),
        ),
    ] {
        p.extend(Shape::dashed_line(&[a, b], stroke, dash, gap));
    }
    for (c, start) in [
        (pos2(r.left() + radius, r.top() + radius), 180.0f32),
        (pos2(r.right() - radius, r.top() + radius), 270.0),
        (pos2(r.right() - radius, r.bottom() - radius), 0.0),
        (pos2(r.left() + radius, r.bottom() - radius), 90.0),
    ] {
        let pts: Vec<_> = (0..=6)
            .map(|i| {
                let a = (start + 90.0 * i as f32 / 6.0).to_radians();
                c + vec2(a.cos(), a.sin()) * radius
            })
            .collect();
        p.add(Shape::line(pts, stroke));
    }
}

struct AuthRow {
    b: Backend,
    name: &'static str,
    signed_in: bool,
    running: bool,
    installed: bool,
    ver: Option<String>,
    model: String,
}

enum AuthAction {
    Setup,
    SignIn,
}

/// `.auth-row`: name / status · model / install line, and the Update|Install, Sign in|Re-auth,
/// buttons (wrap below the text when needed).
fn auth_row(
    ui: &mut Ui,
    pal: &Palette,
    a: &AuthRow,
    setup_ok: bool,
    auth_ok: bool,
) -> Option<AuthAction> {
    let w = ui.available_width();
    let inner_w = w - 24.0 - 2.0;
    let name = ts(Family::Sans, Weight::W600, 14.0).galley(ui, a.name, pal.text);
    let status_txt = if a.running {
        "Signing in…"
    } else if a.signed_in {
        "Signed in"
    } else {
        "Not signed in"
    };
    let mut job = egui::text::LayoutJob::default();
    job.append(
        &format!("{status_txt} · "),
        0.0,
        ts(Family::Sans, Weight::W400, 12.0).format(if a.signed_in {
            pal.success
        } else {
            pal.text_muted
        }),
    );
    job.append(
        &a.model,
        0.0,
        ts(Family::Mono, Weight::W400, 11.0).format(pal.text_secondary),
    );
    let status = ui.fonts_mut(|f| f.layout_job(job));
    let inst_txt = if a.installed {
        a.ver
            .as_ref()
            .map_or("Installed".into(), |v| format!("Installed · v{v}"))
    } else {
        "Not installed".into()
    };
    let inst = ts(Family::Sans, Weight::W400, 12.0).galley(ui, &inst_txt, pal.text_muted);
    let meta_w = name.size().x.max(status.size().x).max(inst.size().x);
    let meta_h = 21.0 + 2.0 + 18.0 + 2.0 + 18.0;
    let setup_label = if a.installed { "Update" } else { "Install" };
    let auth_label = if a.signed_in { "Re-auth" } else { "Sign in" };
    let labels = [setup_label, auth_label];
    let bws: Vec<f32> = labels
        .iter()
        .map(|l| btn_width(ui, Size::Xs, None, l))
        .collect();
    let btns_w = bws.iter().sum::<f32>() + 4.0;
    let inline = meta_w + 8.0 + btns_w <= inner_w;
    let content_h = if inline { meta_h } else { meta_h + 8.0 + 28.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(w, content_h + 16.0 + 2.0), Sense::hover());
    ui.painter().rect(
        rect,
        8.0,
        pal.surface,
        Stroke::new(1.0, pal.border),
        egui::StrokeKind::Inside,
    );
    let c = rect.shrink2(vec2(13.0, 9.0));
    let p = ui.painter();
    let mut y = c.top();
    p.galley(
        pos2(c.left(), y + (21.0 - name.size().y) / 2.0),
        name,
        pal.text,
    );
    y += 23.0;
    p.galley(
        pos2(c.left(), y + (18.0 - status.size().y) / 2.0),
        status,
        pal.text_muted,
    );
    y += 20.0;
    p.galley(
        pos2(c.left(), y + (18.0 - inst.size().y) / 2.0),
        inst,
        pal.text_muted,
    );
    let row_y = if inline {
        c.top() + (meta_h - 28.0) / 2.0
    } else {
        c.top() + meta_h + 8.0
    };
    let row = Rect::from_min_max(
        pos2(c.right() - btns_w, row_y),
        pos2(c.right(), row_y + 28.0),
    );
    let mut act = None;
    let mut actions = ui.new_child(
        UiBuilder::new()
            .max_rect(row)
            .layout(egui::Layout::left_to_right(egui::Align::Center))
            .id_salt(("auth-row", a.b.as_str())),
    );
    {
        let ui = &mut actions;
        ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
        let k = if a.installed {
            Kind::Secondary
        } else {
            Kind::Primary
        };
        if btn(ui, pal, k, Size::Xs, None, setup_label, setup_ok)
            .on_hover_text(format!(
                "{} {} on this bridge",
                if a.installed { "Update" } else { "Install" },
                a.name
            ))
            .clicked()
        {
            act = Some(AuthAction::Setup);
        }
        if btn(ui, pal, Kind::Primary, Size::Xs, None, auth_label, auth_ok).clicked() {
            act = Some(AuthAction::SignIn);
        }
    }
    act
}

/// `.sync-target-row`: checkbox + label + dir, role chip, branch input. Returns "changed".
#[allow(clippy::too_many_arguments)]
fn sync_target_row(
    ui: &mut Ui,
    pal: &Palette,
    live: bool,
    key: &str,
    label: &str,
    dir: &str,
    default_branch: &str,
    is_base: bool,
    t: &mut naron_proto::sync::SetupSyncTarget,
) -> bool {
    let enabled = t.enabled;
    let slot = ui.painter().add(Shape::Noop);
    let mut changed = false;
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if !enabled {
                ui.multiply_opacity(0.72);
            }
            col(ui, 8.0, |ui| {
                // .sync-target-head
                let (head, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                let chip_txt = if is_base {
                    "Base"
                } else if enabled {
                    "Fork"
                } else {
                    "Skipped"
                };
                let cg = TextStyle::new(Family::Sans, Weight::W600, 11.0).galley(
                    ui,
                    chip_txt,
                    if is_base { pal.ink } else { pal.text_muted },
                );
                let chip = Rect::from_min_size(
                    pos2(head.right() - cg.size().x - 18.0, head.center().y - 10.0),
                    vec2(cg.size().x + 18.0, 20.0),
                );
                let (cbg, cbd, cfg) = if is_base {
                    (pal.agent_soft, pal.agent_line, pal.ink)
                } else {
                    (pal.surface_raised, pal.border, pal.text_muted)
                };
                ui.painter().rect(
                    chip,
                    10.0,
                    cbg,
                    Stroke::new(1.0, cbd),
                    egui::StrokeKind::Inside,
                );
                ui.painter()
                    .galley(chip.center() - cg.size() / 2.0, cg, cfg);
                let check = Rect::from_min_max(head.min, pos2(chip.left() - 8.0, head.max.y));
                let resp = ui.interact(check, Id::unique(("sync-target", key)), Sense::click());
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::CheckBox, true, t.enabled, label)
                });
                let bx = Rect::from_min_size(
                    pos2(check.left(), check.center().y - 9.0),
                    vec2(18.0, 18.0),
                );
                let p = ui.painter();
                if t.enabled {
                    p.rect_filled(bx, 3.0, pal.agent[1]);
                    let pts = vec![
                        pos2(bx.left() + 4.0, bx.center().y + 0.5),
                        pos2(bx.left() + 7.5, bx.bottom() - 4.5),
                        pos2(bx.right() - 3.5, bx.top() + 4.5),
                    ];
                    p.add(Shape::line(pts, Stroke::new(2.2, Color32::WHITE)));
                } else {
                    p.rect(
                        bx,
                        3.0,
                        Color32::WHITE,
                        Stroke::new(1.0, Color32::from_rgb(0x76, 0x76, 0x76)),
                        egui::StrokeKind::Inside,
                    );
                }
                let mut job = egui::text::LayoutJob::default();
                job.append(
                    label,
                    0.0,
                    ts(Family::Sans, Weight::W600, 14.0).format(pal.text),
                );
                job.append(
                    " ",
                    0.0,
                    ts(Family::Sans, Weight::W500, 14.0).format(pal.text),
                );
                job.append(
                    dir,
                    0.0,
                    ts(Family::Mono, Weight::W400, 11.0).format(pal.text_muted),
                );
                let g = ui.fonts_mut(|f| f.layout_job(job));
                ui.painter().galley(
                    pos2(bx.right() + 8.0, check.center().y - g.size().y / 2.0),
                    g,
                    pal.text,
                );
                if resp.clicked() {
                    t.enabled = !t.enabled;
                    changed = true;
                }
                if t.enabled {
                    // .sync-branch-input (34 tall, 14 px)
                    changed |= input_h(
                        ui,
                        pal,
                        live,
                        format!("sync-branch-{key}"),
                        &mut t.branch,
                        default_branch,
                        FieldKind::Url,
                        false,
                        34.0,
                    )
                    .changed;
                }
            });
        });
    let r = inner.response.rect;
    let mut shapes = vec![Shape::rect_filled(
        r,
        8.0,
        if enabled {
            pal.surface
        } else {
            pal.surface.gamma_multiply(0.72)
        },
    )];
    if enabled {
        shapes.push(Shape::rect_stroke(
            r,
            8.0,
            Stroke::new(1.0, pal.border),
            egui::StrokeKind::Inside,
        ));
    }
    ui.painter().set(slot, Shape::Vec(shapes));
    if !enabled {
        dashed_rrect(ui.painter(), r, 8.0, pal.border.gamma_multiply(0.72));
    }
    changed
}

/// `.version-core-grid` of `.version-kv` rows (value mono 600 + optional `.version-tag`).
fn version_grid(ui: &mut Ui, pal: &Palette, rows: &[(String, String, Option<String>)]) {
    boxed(ui, pal, (12, 12), 6.0, |ui| {
        for (k, v, tag) in rows {
            let kg =
                TextStyle::new(Family::Sans, Weight::W500, 12.0).galley(ui, k, pal.text_secondary);
            let tg = tag.as_ref().map(|tag| {
                TextStyle::new(Family::Sans, Weight::W600, 10.0).galley(ui, tag, pal.ink)
            });
            let tag_width = tg.as_ref().map_or(0.0, |g| g.size().x + 20.0);
            let width = ui.available_width();
            let value_width = (width - kg.size().x - tag_width - 8.0).max(1.0);
            let vg = TextStyle::new(Family::Mono, Weight::W600, 12.0)
                .galley_wrapped(ui, v, pal.text, value_width);
            let (r, _) = ui.allocate_exact_size(vec2(width, vg.size().y.max(18.0)), Sense::hover());
            ui.painter().galley(
                pos2(r.left(), r.center().y - kg.size().y / 2.0),
                kg,
                pal.text_secondary,
            );
            let mut x = r.right();
            if let Some(tg) = tg {
                let tr = Rect::from_min_size(
                    pos2(x - tg.size().x - 14.0, r.center().y - 8.5),
                    vec2(tg.size().x + 14.0, 17.0),
                );
                ui.painter().rect(
                    tr,
                    8.5,
                    pal.agent_soft,
                    Stroke::new(1.0, pal.agent_line),
                    egui::StrokeKind::Inside,
                );
                ui.painter()
                    .galley(tr.center() - tg.size() / 2.0, tg, pal.ink);
                x = tr.left() - 6.0;
            }
            ui.painter().galley(
                pos2(x - vg.size().x, r.center().y - vg.size().y / 2.0),
                vg,
                pal.text,
            );
        }
    });
}

/// `.version-agent-pill` (`.is-missing`: dashed, 0.78 opacity, warning).
fn version_agent_pill(ui: &mut Ui, pal: &Palette, w: f32, name: &str, installed: bool, ver: &str) {
    let (rect, _) =
        ui.allocate_exact_size(vec2(w, 8.0 + 18.0 + 3.0 + 16.5 + 8.0 + 2.0), Sense::hover());
    let mut p = ui.painter().clone();
    if !installed {
        p.multiply_opacity(0.78);
    }
    if installed {
        p.rect(
            rect,
            8.0,
            pal.surface,
            Stroke::new(1.0, pal.border),
            egui::StrokeKind::Inside,
        );
    } else {
        p.rect_filled(rect, 8.0, pal.surface);
        dashed_rrect(&p, rect, 8.0, pal.border);
    }
    let c = rect.shrink2(vec2(13.0, 9.0));
    let clip = p.with_clip_rect(c.expand(2.0));
    let ng = TextStyle::new(Family::Sans, Weight::W600, 12.0).galley(ui, name, pal.text);
    clip.galley(
        pos2(c.left(), c.top() + (18.0 - ng.size().y) / 2.0),
        ng,
        pal.text,
    );
    let (icon, colour, text) = if installed {
        (Icon::Check, pal.success, ver)
    } else {
        (Icon::Alert, pal.warning, "Not installed")
    };
    let y = c.top() + 21.0 + 8.25;
    paint_icon(&clip, icon, pos2(c.left() + 5.5, y), 11.0, colour);
    let vg = TextStyle::new(Family::Mono, Weight::W400, 11.0).galley(ui, text, colour);
    clip.galley(pos2(c.left() + 15.0, y - vg.size().y / 2.0), vg, colour);
}

/// Draws a crisp, scanner-friendly QR code (dark modules on a white quiet zone) for `data`.
fn paint_qr_code(ui: &mut Ui, data: &str) {
    let Ok(code) = qrcode::QrCode::new(data.as_bytes()) else {
        line(
            ui,
            ts(Family::Sans, Weight::W400, 12.0),
            "Could not encode QR code",
            style_danger(ui),
        );
        return;
    };
    let n = code.width();
    let quiet = 4usize;
    let total = n + quiet * 2;
    let side = ui.available_width().clamp(140.0, 210.0);
    let cell = (side / total as f32).floor().max(2.0);
    let exact = cell * total as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(exact, exact), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, Color32::WHITE);
    for y in 0..n {
        for x in 0..n {
            if code[(x, y)] == qrcode::Color::Dark {
                let min = pos2(
                    rect.left() + (x + quiet) as f32 * cell,
                    rect.top() + (y + quiet) as f32 * cell,
                );
                painter.rect_filled(
                    Rect::from_min_size(min, vec2(cell, cell)),
                    0.0,
                    Color32::BLACK,
                );
            }
        }
    }
}

fn style_danger(ui: &Ui) -> Color32 {
    crate::style::current(ui.ctx()).map_or(crate::style::DANGER, |p| p.danger)
}

#[allow(dead_code)]
fn _unused(_: Arc<egui::Galley>) {}
