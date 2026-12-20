//! Naron's left navigation, ported 1:1 from `web/src/components/Drawer.tsx` and the `.drawer*`
//! rules of `web/src/styles.css` (head, target switch / peer pills, agent grid, address row,
//! sessions with rename + armed delete, Cloud conversations, footer with the theme cycle).
//!
//! Every size is the CSS one (1 px = 1 pt) and laid out with explicit rects. The surface is
//! `fx::drawer` (glass, decor blobs, ribbons, sheen + corner glow, right edge); the drawer slides
//! in with `transition: transform var(--ease)` ([`fx::tween`]) over the `.drawer-backdrop` scrim
//! (`scrim-in` / fade out, [`fx::presence`]). Nothing animates in the closed drawer.
//!
//! Cloud conversations (`drawer-cloud`) follow the web `App.tsx` handlers: `cloud:list` on every
//! `bridge:hello`, Save (`cloud:save` with the active session's history), Sync (`cloud:sync`),
//! location pills (`sync:configure` + `cloud:list`) and opening a saved conversation
//! (`cloud:load`, shown as a detached chat like the web's `setMessages`).

use crate::connection::{AgentAvailability, SessionChange, Status};
use crate::fonts::{Family, TextStyle, Weight};
use crate::fx::{self, BoxShadow, Ease, Fx, Motion, Tokens};
use crate::settings::{BridgeTarget, CustomPalette, TargetKind, ThemeMode};
use crate::style::{Icon, Palette, paint_icon, paint_naron_mark};
use crate::text_field::{TextFieldOptions, text_field};
use crate::theme::{Gradient, fade, mix};
use crate::{NaronApp, ViewTab, agent_of, agent_short, platform};
use egui::epaint::{Mesh, Tessellator, TextShape};
use egui::{
    Color32, Galley, Id, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, pos2,
    vec2,
};
use naron_proto::sync::{CloudConversation, CloudConversationMeta, CloudMessage, CloudToolCall};
use naron_proto::{
    AcpUpdate, Backend, ChatModel, ClientEvent, ConnState, Role, ServerEvent, SessionMeta, request,
};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// `.drawer { width: 304px; max-width: 86vw }`.
pub(crate) const DRAWER_W: f32 = 304.0;
/// `.drawer-section` / `.drawer-head` side padding (`--space-4`).
const PAD: f32 = 16.0;
/// Delete needs a second tap on the same row within 3.5 s (Drawer.tsx).
const DELETE_WINDOW: Duration = Duration::from_millis(3500);
/// `.session-item-wrap` (1 px border + `.session-row` 8 px padding + 21 + 2 + 16.5 text).
const ROW_H: f32 = 54.0;
const SESSION_LIST_OUTSET: f32 = 2.0;
/// `.session-rename-form` (border + 8 + 32 + 8 + border).
const RENAME_H: f32 = 50.0;
/// Less height than this for the sessions (heading, both lists and their divider) and the whole
/// sidebar scrolls instead.
const MIN_SESSIONS_H: f32 = 240.0;
/// A cloud request that never got its reply stops counting as busy after this.
const CLOUD_TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Default)]
pub(crate) struct DrawerState {
    rename: Option<Rename>,
    armed_delete: Option<(String, Instant)>,
    /// Cloud conversations (web `cloudConversations`, `cloudBusy`, `cloudLog`).
    pub(crate) cloud: CloudState,
    /// Height of everything above the sessions, measured last frame.
    controls_h: f32,
    /// The whole sidebar scrolls above its footer, because the sessions' own lists wouldn't fit.
    scrolls: bool,
    /// Visible height of the scrolling sidebar last frame.
    view_h: f32,
}

impl DrawerState {
    /// Which of the two layouts fits depends on it, so a change needs another frame.
    fn set_controls_h(&mut self, ctx: &egui::Context, height: f32) {
        if (height - self.controls_h).abs() > 0.5 {
            self.controls_h = height;
            ctx.request_repaint();
        }
    }

    pub(crate) fn cancel_rename(&mut self) -> bool {
        self.rename.take().is_some()
    }

    pub(crate) fn renaming(&self) -> bool {
        self.rename.is_some()
    }

    /// What closing the drawer forgets (Drawer.tsx: `!open` clears rename + armed delete).
    fn reset_rows(&mut self) {
        self.rename = None;
        self.armed_delete = None;
    }
}

struct Rename {
    id: String,
    title: String,
    focus: bool,
    focused: bool,
}

/// The Cloud conversations of the active bridge (web `App.tsx` cloud state).
#[derive(Default)]
pub(crate) struct CloudState {
    pub(crate) conversations: Vec<CloudConversationMeta>,
    /// `cloudBusy`: a save / sync / init is running.
    pub(crate) busy: bool,
    /// `cloudLog`: the last cloud command's output.
    pub(crate) log: String,
    pending: Option<(u64, CloudOp, Instant)>,
    load: Option<u64>,
}

enum CloudOp {
    /// Waiting for the active session's history, then `cloud:save`.
    History {
        title: String,
        backend: Backend,
        cwd: String,
        queued: Vec<String>,
    },
    Save {
        location: String,
    },
    Action {
        action: String,
        location: String,
    },
}

impl CloudState {
    fn finish(&mut self) {
        self.pending = None;
        self.busy = false;
    }
}

/// What a session row asks for.
enum RowAction {
    None,
    Select,
    Rename,
    Cancel,
    Save(String),
    Delete,
}

/// What the drawer content asks the app to do (applied after drawing).
#[derive(Default)]
struct DrawerActions {
    close: bool,
    /// Show files (true) or agents and sessions.
    files: Option<bool>,
    target: Option<BridgeTarget>,
    link: bool,
    agent: Option<Backend>,
    toggle_url: Option<String>,
    new_session: bool,
    cycle_theme: bool,
    bridge: bool,
    termux_setup: bool,
    settings: bool,
    apps: bool,
    cloud_save: bool,
    cloud_sync: bool,
    cloud_setup: bool,
    cloud_location: Option<String>,
    cloud_open: Option<(String, String)>,
}

impl NaronApp {
    pub(crate) fn dismiss_drawer(&mut self) {
        self.drawer_open = false;
        self.drawer.reset_rows();
        self.editor.cancel_trash_confirmation();
    }

    /// Turns the sidebar to files or to agents and sessions, and remembers it.
    pub(crate) fn set_drawer_files(&mut self, files: bool) {
        if self.settings.drawer_files != files {
            self.settings.drawer_files = files;
            self.drawer.reset_rows();
            self.editor.cancel_trash_confirmation();
            self.mark_dirty();
        }
    }

    /// Whether the drawer or its scrim is still on screen (so native fields behind it stay unmounted).
    pub(crate) fn drawer_mounted(&self, ctx: &egui::Context) -> bool {
        let (slide, scrim) = self.drawer_motion(ctx);
        self.drawer_open || slide > 0.0 || scrim.mounted
    }

    fn drawer_motion(&self, ctx: &egui::Context) -> (f32, fx::Presence) {
        let id = Id::unique("naron-drawer");
        let target = if self.drawer_open { 1.0 } else { 0.0 };
        let slide = fx::tween(ctx, id.with("slide"), target, 0.18, Ease::STANDARD);
        let scrim = fx::presence(ctx, id.with("scrim"), self.drawer_open, Motion::Scrim);
        (slide, scrim)
    }

    pub(crate) fn handle_session_result(&mut self) {
        match self.conn.session_result.take() {
            Some(Ok(SessionChange::Created(id))) => {
                self.select_session(&id);
                self.dismiss_drawer();
                if let Some((backend, text)) = self.pending_prompt.take() {
                    self.chat.attach_new_session(self.conn.origin, &id, backend);
                    self.send_prompt_to_session(&id, backend, &text);
                } else {
                    self.chat
                        .attach_new_session(self.conn.origin, &id, self.settings.agent);
                }
            }
            Some(Ok(SessionChange::Renamed)) => {
                self.drawer.rename = None;
                self.toast("Session renamed");
            }
            Some(Ok(SessionChange::Deleted)) => self.toast("Session deleted"),
            Some(Err(error)) => {
                if self.pending_prompt.take().is_some() {
                    self.chat.fail_prompt(&error);
                }
                self.toast(error);
            }
            None => {}
        }
    }

    pub(crate) fn new_session(&mut self) {
        self.new_session_for(self.settings.agent);
    }

    pub(crate) fn new_session_for(&mut self, backend: Backend) {
        if self.settings.direct_api.is_ready(backend) {
            let provider = naron_proto::direct_api::ApiProvider::from_backend(backend);
            let model = self.settings.direct_api.entry(provider).effective_model(provider);
            let id = self.direct_chat.create_session(backend, &model);
            self.active_session = Some(id.clone());
            self.settings.agent = backend;
            self.chat.attach_new_session(self.conn.origin, &id, backend);
            self.mark_dirty();
            return;
        }
        let cwd = self.settings.active().default_workspace.trim();
        let effective_mode = self
            .settings
            .agents
            .effective_mode(backend, &self.composer.mode_pref);
        let mode = crate::composer::agent_mode(backend, effective_mode)
            .id
            .to_owned();
        let model = self
            .settings
            .agents
            .default_model(backend)
            .map(str::to_owned)
            .unwrap_or_else(|| self.composer.selected_model(backend, None).to_owned());
        let effort = crate::composer::default_efforts_for(backend)
            .map(|_| self.settings.agents.effective_effort(&model).to_owned());
        self.conn
            .change_session(request::new_session(&request::NewSession {
                backend,
                cwd: (!cwd.is_empty()).then(|| cwd.to_owned()),
                mode: Some(mode),
                model: Some(model),
                effort,
                ..Default::default()
            }));
    }

    pub(crate) fn select_session(&mut self, id: &str) {
        if let Some(session) = self.find_session(id) {
            self.active_session = Some(id.to_owned());
            self.settings.agent = session.backend();
            self.mark_dirty();
        }
    }

    pub(crate) fn agent_unavailable(&self, agent: Backend) -> bool {
        if self.settings.direct_api.is_ready(agent) {
            return false;
        }
        self.conn.agent_availability(self.settings.active(), agent).is_unavailable()
    }

    pub(crate) fn model_caption(&self, agent: Backend, chosen: Option<&str>) -> String {
        let models = self.conn.hello.as_ref().and_then(|h| h.models.get(&agent));
        if let Some(id) = chosen {
            return models
                .and_then(|m| m.iter().find(|entry| entry.id == id))
                .map(|entry| entry.name.as_str())
                .filter(|name| !name.is_empty())
                .unwrap_or(id)
                .to_owned();
        }
        let default = match agent {
            Backend::Agy => "Gemini 4 Neon",
            Backend::Claude => "Sonnet",
            Backend::Codex => "GPT-6.2 Sol",
            Backend::Kimi => "Kimi K2.5",
            Backend::Local => "Local model",
        };
        if agent == Backend::Local
            && let Some(first) = models.and_then(|m| m.first())
        {
            return if first.name.is_empty() {
                first.id.clone()
            } else {
                first.name.clone()
            };
        }
        default.into()
    }

    /// `describeSelectedModel(..).shortModel` (agents.tsx): the agent tile's caption.
    fn short_model(&self, agent: Backend) -> String {
        let id = self.composer.selected_model(agent, None);
        let live = self
            .conn
            .hello
            .as_ref()
            .and_then(|h| h.models.get(&agent))
            .and_then(|m| m.iter().find(|e| e.id.eq_ignore_ascii_case(id)));
        let fixed = crate::composer::fallback_models_for(agent)
            .iter()
            .find(|m| m.id.eq_ignore_ascii_case(id));
        let label = live
            .map(|m| m.name.as_str())
            .filter(|n| !n.is_empty())
            .or(fixed.map(|m| m.label))
            .or(live.map(|m| m.id.as_str()))
            .unwrap_or(id);
        shorten_model_label(label, id)
    }

    // ------------------------------------------------------------------------------------
    // Cloud conversations (web App.tsx handlers)
    // ------------------------------------------------------------------------------------

    /// Folds bridge events into the Cloud section (call once per frame with every event).
    pub(crate) fn drawer_ingest(&mut self, events: &[ClientEvent]) {
        for ev in events {
            match ev {
                ClientEvent::State(ConnState::Disconnected { .. }) => {
                    self.drawer.cloud.finish();
                    self.drawer.cloud.load = None;
                }
                ClientEvent::SendFailed { req_id } => {
                    if self
                        .drawer
                        .cloud
                        .pending
                        .as_ref()
                        .is_some_and(|p| p.0 == *req_id)
                    {
                        self.drawer.cloud.finish();
                        self.toast("Cloud request failed: not connected");
                    }
                    if self.drawer.cloud.load == Some(*req_id) {
                        self.drawer.cloud.load = None;
                        self.toast("Failed to load cloud conversation");
                    }
                }
                ClientEvent::Event { event, req_id } => self.cloud_event(event, *req_id),
                _ => {}
            }
        }
        if self
            .drawer
            .cloud
            .pending
            .as_ref()
            .is_some_and(|p| p.2.elapsed() > CLOUD_TIMEOUT)
        {
            self.drawer.cloud.finish();
        }
    }

    fn cloud_event(&mut self, event: &ServerEvent, req_id: Option<u64>) {
        if matches!(event, ServerEvent::Hello(_)) {
            // refreshCloudList on every hello (all locations)
            self.conn.send(request::cloud_list(None));
            return;
        }
        let mine = req_id.is_some() && self.drawer.cloud.pending.as_ref().map(|p| p.0) == req_id;
        let cloud = &mut self.drawer.cloud;
        match event {
            ServerEvent::CloudList(list) => cloud.conversations = list.clone(),
            ServerEvent::SyncAutoReport(report) => {
                if !report.conversations.is_empty() {
                    cloud.conversations = report.conversations.clone();
                }
                if !report.summary.is_empty() {
                    let summary = report.summary.clone();
                    self.toast(summary);
                }
            }
            ServerEvent::CloudResult(r) => {
                if !r.conversations.is_empty() || r.ok {
                    cloud.conversations = r.conversations.clone();
                }
                if mine
                    && let Some((_, CloudOp::Action { action, location }, _)) = cloud.pending.take()
                {
                    cloud.finish();
                    cloud.log = if r.log.is_empty() {
                        if r.ok {
                            "Synced.".into()
                        } else {
                            format!("Cloud {action} failed.")
                        }
                    } else {
                        r.log.clone()
                    };
                    let text = if r.ok {
                        format!("Cloud {action} complete ({location})")
                    } else {
                        format!("Cloud {action} failed ({location})")
                    };
                    self.toast(text);
                }
            }
            ServerEvent::CloudInited(r) => {
                cloud.conversations = r.conversations.clone();
                if mine && let Some((_, CloudOp::Action { location, .. }, _)) = cloud.pending.take()
                {
                    cloud.finish();
                    cloud.log = if r.log.is_empty() {
                        if r.ok {
                            "Repository initialized.".into()
                        } else {
                            "Cloud init failed.".into()
                        }
                    } else {
                        r.log.clone()
                    };
                    let text = if r.ok {
                        format!("Initialized cloud repo ({location})")
                    } else {
                        format!("Cloud init failed ({location})")
                    };
                    self.toast(text);
                }
            }
            ServerEvent::CloudSaved(saved) => {
                cloud.conversations = saved.conversations.clone();
                if mine && let Some((_, CloudOp::Save { location }, _)) = cloud.pending.take() {
                    cloud.finish();
                    let text = if saved.ok {
                        format!("Saved conversation to cloud ({location})")
                    } else {
                        "Saved locally (push failed)".into()
                    };
                    self.toast(text);
                }
            }
            ServerEvent::CloudLoaded(conv) if req_id.is_some() && cloud.load == req_id => {
                cloud.load = None;
                self.open_cloud_conversation(conv);
            }
            ServerEvent::History {
                session_id,
                updates,
                ..
            } if mine => {
                let Some((
                    _,
                    CloudOp::History {
                        title,
                        backend,
                        cwd,
                        queued,
                    },
                    _,
                )) = cloud.pending.take()
                else {
                    return;
                };
                let mut model = ChatModel::new(session_id);
                model.load_history(updates);
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis() as u64;
                let messages: Vec<CloudMessage> = model
                    .messages
                    .iter()
                    .filter(|m| {
                        !m.text.is_empty() || !m.thinking.is_empty() || !m.tool_calls.is_empty()
                    })
                    .map(|m| CloudMessage {
                        role: match m.role {
                            Role::User => "user",
                            Role::Assistant => "assistant",
                            Role::System => "system",
                        }
                        .into(),
                        backend: (m.role != Role::User).then_some(backend),
                        text: m.text.clone(),
                        thinking: (!m.thinking.is_empty()).then(|| m.thinking.clone()),
                        tool_calls: m
                            .tool_calls
                            .iter()
                            .map(|t| CloudToolCall {
                                id: t.id.clone(),
                                title: t.title.clone(),
                                kind: t.kind.clone(),
                                status: t.status.as_str().into(),
                                input: t.input.clone().filter(|s| !s.is_empty()),
                                output: t.output.clone().filter(|s| !s.is_empty()),
                                parent_id: t.parent_id.clone(),
                                agent_text: t.agent_text.clone().filter(|s| !s.is_empty()),
                            })
                            .collect(),
                        timestamp: now,
                    })
                    .collect();
                if messages.is_empty() {
                    cloud.finish();
                    self.toast("Nothing to save yet");
                    return;
                }
                let loc = self.settings.cloud.active_location(None);
                let push = self.settings.cloud.enabled && loc.enabled && !loc.repo_url.is_empty();
                let msg =
                    request::cloud_save(session_id, &title, backend, &cwd, &messages, &queued, &loc, push);
                match self.conn.send(msg) {
                    Some(id) => {
                        cloud.pending = Some((
                            id,
                            CloudOp::Save {
                                location: loc.name.clone(),
                            },
                            Instant::now(),
                        ))
                    }
                    None => cloud.finish(),
                }
            }
            ServerEvent::Error { message }
                if mine || (req_id.is_some() && cloud.load == req_id) =>
            {
                if mine {
                    cloud.finish();
                    cloud.log = message.clone();
                } else {
                    cloud.load = None;
                }
                let text = if message.is_empty() {
                    "Cloud request failed".to_owned()
                } else {
                    message.clone()
                };
                self.toast(text);
            }
            _ => {}
        }
    }

    /// `handleSaveCloudConversation`: the active session's history (asked from the bridge, the
    /// native chat keeps no copy) saved to the active cloud location.
    fn cloud_save(&mut self) {
        if self.drawer.cloud.busy {
            return;
        }
        let session = self
            .active_session
            .as_ref()
            .and_then(|id| self.conn.sessions.iter().find(|s| &s.id == id))
            .cloned();
        let Some(session) = session.filter(|_| self.chat.has_messages()) else {
            self.toast("Nothing to save yet");
            return;
        };
        let title = session_title(&session).chars().take(64).collect::<String>();
        let cwd = if session.cwd.is_empty() {
            self.settings.active().default_workspace.clone()
        } else {
            session.cwd.clone()
        };
        if let Some(id) = self.conn.send(request::history(&session.id)) {
            self.drawer.cloud.busy = true;
            self.drawer.cloud.pending = Some((
                id,
                CloudOp::History {
                    title,
                    backend: session.backend(),
                    cwd,
                    queued: self.chat.queued_texts(),
                },
                Instant::now(),
            ));
        }
    }

    /// `handleRunCloudSync(action)` for the active location.
    pub(crate) fn cloud_run(&mut self, action: &str) {
        if self.drawer.cloud.busy {
            return;
        }
        let loc = self.settings.cloud.active_location(None);
        self.drawer.cloud.log = format!(
            "Running cloud {action} ({} · {})…",
            loc.name,
            if loc.branch.is_empty() {
                "main"
            } else {
                &loc.branch
            }
        );
        let msg = if action == "init" {
            request::cloud_init(&loc)
        } else {
            request::cloud_action(action, &loc)
        };
        if let Some(id) = self.conn.send(msg) {
            self.drawer.cloud.busy = true;
            self.drawer.cloud.pending = Some((
                id,
                CloudOp::Action {
                    action: action.into(),
                    location: loc.name.clone(),
                },
                Instant::now(),
            ));
        }
    }

    /// `/cloud [save|list|init|status|sync]` (`App.tsx:2201-2219`).
    pub(crate) fn cloud_slash(&mut self, sub: Option<&str>) {
        match sub.unwrap_or("sync").to_ascii_lowercase().as_str() {
            "save" => self.cloud_save(),
            "list" => {
                self.conn.send(request::cloud_list(None));
                self.drawer_open = true;
            }
            "init" => self.cloud_run("init"),
            other => {
                if !self.settings.cloud.enabled {
                    self.toast("Enable Cloud Conversations in Settings first");
                    self.open_settings(crate::settings_ui::SettingsTab::Sync);
                } else {
                    self.cloud_run(if other == "status" { "status" } else { "sync" });
                }
            }
        }
    }

    /// `/cloud` with its arguments: `next`, `repo [url [branch]]` and `open <id|title>` as on the
    /// PC, else [`Self::cloud_slash`].
    pub(crate) fn cloud_command(&mut self, args: &[String]) {
        let sub = args.first().map(|a| a.to_ascii_lowercase());
        match sub.as_deref() {
            Some("next") => {
                let locations = &self.settings.cloud.locations;
                let at = locations.iter().position(|l| l.id == self.settings.cloud.active_location_id).unwrap_or(0);
                let Some(next) = locations.get((at + 1) % locations.len().max(1)).cloned() else { return };
                self.cloud_select_location(next.id);
                self.toast(format!("Cloud location: {}", next.name));
            }
            Some("repo") => match args.get(1) {
                None => {
                    let active = self.settings.cloud.active_location(None);
                    let repo = if active.repo_url.is_empty() { "(not set)" } else { active.repo_url.as_str() };
                    self.toast(format!("Cloud repo: {repo} (branch: {})", active.branch));
                }
                Some(url) => {
                    let cloud = &mut self.settings.cloud;
                    let active = cloud.active_location_id.clone();
                    if let Some(l) = cloud.locations.iter_mut().find(|l| l.id == active) {
                        l.repo_url = url.clone();
                        if let Some(branch) = args.get(2) {
                            l.branch = branch.clone();
                        }
                    }
                    crate::settings::mirror_active_location(cloud);
                    self.mark_dirty();
                    self.conn.send(self.settings.cloud.configure_request());
                    self.toast(format!("Cloud repo set to {url}"));
                }
            },
            Some("open" | "load") => {
                let query = args[1..].join(" ").to_ascii_lowercase();
                let found = self.drawer.cloud.conversations.iter().find(|c| {
                    !query.is_empty()
                        && (c.id.to_ascii_lowercase().starts_with(&query) || c.title.to_ascii_lowercase().contains(&query))
                });
                match found.map(|c| (c.id.clone(), c.location_id.clone())) {
                    Some((id, location)) => self.cloud_open(&id, &location),
                    None => {
                        self.conn.send(request::cloud_list(None));
                        self.toast("No matching cloud conversation found");
                    }
                }
            }
            _ => self.cloud_slash(sub.as_deref()),
        }
    }

    /// `handleSelectCloudLocation`: saves the config (`sync:configure`) and refreshes the list.
    fn cloud_select_location(&mut self, id: String) {
        self.settings.cloud.active_location_id = id;
        crate::settings::mirror_active_location(&mut self.settings.cloud);
        self.mark_dirty();
        self.conn.send(self.settings.cloud.configure_request());
        self.conn.send(request::cloud_list(None));
    }

    fn cloud_open(&mut self, id: &str, location_id: &str) {
        let loc = self
            .settings
            .cloud
            .locations
            .iter()
            .find(|l| l.id == location_id);
        let path = loc.and_then(|l| l.local_path.clone());
        let lid = loc.map_or(location_id, |l| l.id.as_str()).to_owned();
        if let Some(req) = self
            .conn
            .send(request::cloud_load(id, Some(&lid), path.as_deref()))
        {
            self.drawer.cloud.load = Some(req);
        }
    }

    /// `handleOpenCloudConversation`: the saved messages replace the chat (no live session).
    fn open_cloud_conversation(&mut self, conv: &CloudConversation) {
        let mut updates = Vec::new();
        for m in &conv.messages {
            if m.role == "user" {
                updates.push(AcpUpdate::UserMessage {
                    text: m.text.clone(),
                });
            } else {
                if let Some(t) = m.thinking.as_ref().filter(|t| !t.is_empty()) {
                    updates.push(AcpUpdate::ThoughtChunk { text: t.clone() });
                }
                for tc in &m.tool_calls {
                    updates.push(AcpUpdate::ToolCall {
                        id: tc.id.clone(),
                        create: true,
                        title: (!tc.title.is_empty()).then(|| tc.title.clone()),
                        kind: tc.kind.clone(),
                        status: Some(tc.status.clone()),
                        raw_input: tc.input.as_ref().map(|s| serde_json::Value::String(s.clone())),
                        raw_output: tc.output.as_ref().map(|s| serde_json::Value::String(s.clone())),
                        parent_id: tc.parent_id.clone(),
                    });
                    if let Some(agent_text) = tc.agent_text.as_ref().filter(|s| !s.is_empty()) {
                        updates.push(AcpUpdate::SubagentMessage {
                            parent_id: tc.id.clone(),
                            text: agent_text.clone(),
                        });
                    }
                }
                if !m.text.is_empty() || (m.thinking.is_none() && m.tool_calls.is_empty()) {
                    updates.push(AcpUpdate::AgentChunk {
                        text: m.text.clone(),
                    });
                }
            }
        }
        self.active_session = None;
        self.active_tab = ViewTab::Chat;
        let history = ServerEvent::History {
            session_id: String::new(),
            updates,
            streaming: Some(false),
        };
        self.chat
            .demo_load(self.conn.origin, "", conv.backend, None, &[history]);
        // Waiting messages come back to the composer rather than being sent by themselves.
        if !conv.queued.is_empty() && self.composer.draft.trim().is_empty() {
            self.composer.set_draft(&conv.queued.join("\n"));
        }
        self.toast(format!("Opened cloud conversation: {}", conv.title));
    }

    // ------------------------------------------------------------------------------------
    // Drawing
    // ------------------------------------------------------------------------------------

    /// Static side-by-side drawer for wide/landscape viewports (`@media (min-width: 900px)`).
    pub(crate) fn docked_drawer(
        &mut self,
        ui: &mut Ui,
        panel: Rect,
        safe: Rect,
        screen: Rect,
        pal: &Palette,
    ) {
        let ctx = ui.ctx().clone();
        let tokens = Tokens::resolve(
            self.settings.theme,
            pal,
            custom_surface(&self.settings.custom_palette),
        );
        let frame_fx = Fx::of(&ctx);
        let env = fx::Env {
            t: &tokens,
            frost: self.backdrop.frost(),
            busy: self.chat.is_streaming(),
            launching: false,
            fx: frame_fx,
        };
        let actions = ui
            .scope_builder(egui::UiBuilder::new().max_rect(panel), |ui| {
                ui.set_clip_rect(panel);
                self.drawer_contents(ui, panel, safe, screen, pal, &env, true)
            })
            .inner;
        self.apply_drawer_actions(actions, &ctx);
    }

    /// The drawer, its scrim and their open/close motion. Call every frame (it draws nothing
    /// while closed and settled).
    pub(crate) fn sessions_drawer(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        safe: Rect,
        pal: &Palette,
    ) {
        let open = self.drawer_open;
        let id = Id::unique("naron-drawer");
        let (slide, scrim) = self.drawer_motion(ctx);
        if !open && slide <= 0.0 && !scrim.mounted {
            return;
        }
        let width = (screen.width() * 0.86).min(DRAWER_W);
        let panel = Rect::from_min_size(
            pos2(screen.left() - width * (1.0 - slide), screen.top()),
            vec2(width, screen.height()),
        );
        let visible_panel = panel.intersect(screen);
        let tokens = Tokens::resolve(
            self.settings.theme,
            pal,
            custom_surface(&self.settings.custom_palette),
        );
        let frame_fx = Fx::of(ctx);
        let env = fx::Env {
            t: &tokens,
            frost: self.backdrop.frost(),
            busy: self.chat.is_streaming(),
            launching: false,
            fx: frame_fx,
        };
        let scrim_colour = tokens.scrim.gamma_multiply(scrim.opacity.clamp(0.0, 1.0));

        let area = egui::Area::new(id.with("area"))
            .kind(egui::UiKind::Modal)
            .order(egui::Order::Foreground)
            .fade_in(false)
            .sense(Sense::hover())
            .fixed_pos(panel.min)
            .constrain(false)
            .default_size(panel.size());
        let actions = if open {
            let modal = egui::Modal::new(id.with("area"))
                .area(area)
                .backdrop_color(scrim_colour)
                .frame(egui::Frame::NONE)
                .show(ctx, |ui| {
                    ui.set_min_size(panel.size());
                    if !visible_panel.is_positive() {
                        return DrawerActions::default();
                    }
                    paint_drawer_shadow(ui.painter(), panel, screen, pal, slide);
                    ui.set_clip_rect(visible_panel);
                    self.drawer_contents(ui, panel, safe, screen, pal, &env, false)
                });
            let mut actions = modal.inner;
            actions.close |= modal.backdrop_response.clicked();
            actions
        } else {
            area.interactable(false).show(ctx, |ui| {
                ui.set_clip_rect(screen);
                ui.painter().rect_filled(screen, 0.0, scrim_colour);
                if visible_panel.is_positive() {
                    paint_drawer_shadow(ui.painter(), panel, screen, pal, slide);
                    ui.set_clip_rect(visible_panel);
                    ui.set_min_size(panel.size());
                    let _ = self.drawer_contents(ui, panel, safe, screen, pal, &env, false);
                }
            });
            DrawerActions::default()
        };
        self.apply_drawer_actions(actions, ctx);
    }

    /// Makes `target` the active bridge and connects to it.
    pub(crate) fn switch_target(&mut self, target: BridgeTarget, ctx: &egui::Context) {
        self.apply_drawer_actions(DrawerActions { target: Some(target), ..Default::default() }, ctx);
    }

    fn apply_drawer_actions(&mut self, a: DrawerActions, ctx: &egui::Context) {
        if let Some(files) = a.files {
            self.set_drawer_files(files);
        }
        if let Some(target) = a.target {
            self.settings.active_target = target.id.clone();
            self.active_session = None;
            self.drawer.reset_rows();
            self.drawer.cloud = CloudState::default();
            if target.kind == TargetKind::Phone && self.settings.agent == Backend::Local {
                self.settings.agent = Backend::Agy;
            }
            self.conn.connect(&target, ctx);
            self.mark_dirty();
        }
        if let Some(agent) = a.agent {
            self.settings.agent = agent;
            self.active_session = None;
            self.mark_dirty();
        }
        if let Some(id) = a.toggle_url
            && let Some(target) = self.settings.target_mut(&id)
        {
            target.hide_url = !target.hide_url;
            self.mark_dirty();
        }
        if a.cycle_theme {
            self.settings.theme = self.settings.theme.next();
            self.mark_dirty();
        }
        if let Some(id) = a.cloud_location {
            self.cloud_select_location(id);
        }
        if a.cloud_save {
            self.cloud_save();
        }
        if a.cloud_sync {
            self.cloud_run("sync");
        }
        if let Some((id, location)) = a.cloud_open {
            self.cloud_open(&id, &location);
            self.dismiss_drawer();
        }
        if a.new_session {
            self.new_session();
            self.dismiss_drawer();
        }
        if a.bridge {
            let target = self.settings.active().clone();
            let connected = self.conn.status() == Status::Connected;
            if target.is_this_phone() && platform::can_start_termux() {
                let ok = self.conn.start_termux(&target, ctx, connected);
                self.toast(if ok {
                    "Sent command to Termux"
                } else {
                    "Could not reach Termux"
                });
            } else if connected {
                self.conn
                    .send(serde_json::json!({"type": "bridge:restart"}));
                self.toast("Restarting bridge…");
            } else {
                self.toast("Could not reach Termux");
            }
            self.dismiss_drawer();
        }
        if a.termux_setup {
            if platform::can_start_termux() {
                let ok = platform::bootstrap_termux();
                self.toast(if ok {
                    "Setting up the bridge in Termux"
                } else {
                    "Could not start Termux setup"
                });
            } else {
                self.conn
                    .send(serde_json::json!({"type": "bridge:run_setup"}));
                self.toast("Running termux-setup.sh & restarting bridge…");
            }
            self.dismiss_drawer();
        }
        if a.link || a.cloud_setup {
            let tab = if a.cloud_setup {
                crate::settings_ui::SettingsTab::Sync
            } else {
                crate::settings_ui::SettingsTab::Bridges
            };
            self.open_settings(tab);
        } else if a.apps {
            self.open_apps(ctx, "");
        } else if a.settings {
            self.open_settings(crate::settings_ui::SettingsTab::Accounts);
        } else if a.close {
            self.dismiss_drawer();
        }
    }

    /// Everything inside `.drawer`, at the panel's current (sliding or docked) position.
    #[allow(clippy::too_many_arguments)]
    fn drawer_contents(
        &mut self,
        ui: &mut Ui,
        panel: Rect,
        safe: Rect,
        screen: Rect,
        pal: &Palette,
        env: &fx::Env<'_>,
        docked: bool,
    ) -> DrawerActions {
        let mut act = DrawerActions::default();
        let painter = ui.painter().clone();
        fx::drawer(&painter, panel, env, false);

        // inner box (inside border-right), horizontal insets
        let inset_l = (safe.left() - screen.left()).max(0.0);
        let left = panel.left() + inset_l;
        let right = panel.right() - 1.0;
        let connected = self.conn.status() == Status::Connected;

        // ---- .drawer-foot: padding 8 12, padding-bottom max(8, safe bottom), border-top ----
        let pad_b = (screen.bottom() - safe.bottom()).max(8.0);
        let foot_top = panel.bottom() - pad_b - 44.0 - 8.0 - 1.0;
        painter.hline(left..=right, foot_top + 0.5, Stroke::new(1.0, pal.border));
        self.drawer_footer(
            ui,
            Rect::from_min_max(
                pos2(left + 12.0, foot_top + 9.0),
                pos2(right - 12.0, foot_top + 53.0),
            ),
            connected,
            pal,
            &mut act,
        );

        // .drawer-head: padding 12 16 8, padding-top max(12, safe top)
        let inset_t = (safe.top() - screen.top()).max(0.0);
        let head_pad = (12.0 - inset_t).max(0.0);
        let view = Rect::from_min_max(pos2(panel.left(), panel.top() + inset_t), pos2(right, foot_top));
        // ---- .drawer-section.drawer-sessions: border-top, padding 10 16 0, gap 8 ----
        let section_at = |y: f32| Rect::from_min_max(pos2(left + PAD, y + 1.0 + 10.0), pos2(right - PAD, foot_top));
        if self.settings.drawer_files {
            let y = self.drawer_head(ui, left, right, view.top() + head_pad, docked, pal, &mut act);
            // A short window keeps its height for the files; the bridge is picked on the AI side.
            let y = if crate::layout::is_short(ui.ctx()) {
                y
            } else {
                self.target_switch(ui, left + PAD, right - PAD, y, pal, &mut act) + 10.0
            };
            painter.hline(left..=right, y + 0.5, Stroke::new(1.0, pal.border));
            act.close |= self.file_sidebar(ui, section_at(y), docked, pal);
            return act;
        }
        // A rename keeps its place when the keyboard takes the height
        if self.drawer.rename.is_none() {
            self.drawer.scrolls = view.height() - self.drawer.controls_h < MIN_SESSIONS_H;
        }
        if self.drawer.scrolls {
            let resized = (view.height() - self.drawer.view_h).abs() > 0.5;
            self.drawer.view_h = view.height();
            ui.scope_builder(egui::UiBuilder::new().max_rect(view), |ui| {
                ui.shrink_clip_rect(view);
                egui::ScrollArea::vertical().id_salt("drawer-scroll").auto_shrink([false, false]).show(ui, |ui| {
                    let origin = ui.cursor().min;
                    let y = self.drawer_controls(ui, left, right, origin.y + head_pad, docked, pal, &mut act);
                    self.drawer.set_controls_h(ui.ctx(), y - origin.y);
                    ui.painter().hline(left..=right, y + 0.5, Stroke::new(1.0, pal.border));
                    let bottom = self.drawer_sessions(ui, section_at(y), connected, true, resized, pal, &mut act);
                    ui.advance_cursor_after_rect(Rect::from_min_max(origin, pos2(origin.x + view.width(), bottom)));
                });
            });
        } else {
            let y = self.drawer_controls(ui, left, right, view.top() + head_pad, docked, pal, &mut act);
            self.drawer.set_controls_h(ui.ctx(), y - view.top());
            painter.hline(left..=right, y + 0.5, Stroke::new(1.0, pal.border));
            let section = section_at(y);
            ui.scope_builder(egui::UiBuilder::new().max_rect(section), |ui| {
                let clip = section.expand2(vec2(SESSION_LIST_OUTSET, 0.0));
                ui.set_clip_rect(clip.intersect(ui.clip_rect()));
                self.drawer_sessions(ui, section, connected, false, false, pal, &mut act);
            });
        }
        act
    }

    /// The brand row with the AI / Files switch, from `head_top` down. Returns where the
    /// controls below it start.
    #[allow(clippy::too_many_arguments)]
    fn drawer_head(
        &mut self,
        ui: &mut Ui,
        left: f32,
        right: f32,
        head_top: f32,
        docked: bool,
        pal: &Palette,
        act: &mut DrawerActions,
    ) -> f32 {
        let painter = ui.painter().clone();
        let short = crate::layout::is_short(ui.ctx());
        let head = Rect::from_min_max(
            pos2(left + PAD, head_top),
            pos2(right - PAD, head_top + if short { 36.0 } else { 44.0 }),
        );
        paint_naron_mark(
            &painter,
            pos2(head.left() + 16.0, head.center().y),
            32.0,
            pal,
        );
        let brand = TextStyle::web(Family::Display, Weight::W700, 20.0).tracking(-0.02);
        let g = brand.galley(ui, "Naron", Color32::WHITE);
        let pos = pos2(
            head.left() + 32.0 + 12.0,
            head.center().y - g.size().y / 2.0,
        );
        let brand_right = pos.x + g.size().x;
        // light themes: `background: var(--fill-grad)` text, else `--agent-grad`
        let grad = if pal.light {
            &pal.fill_grad
        } else {
            &pal.agent_grad
        };
        gradient_text(&painter, pos, g, grad);
        let switch_right = if docked { head.right() } else { head.right() - 48.0 };
        act.files = side_switch(ui, brand_right + 8.0, switch_right, head.y_range(), self.settings.drawer_files, pal);
        if !docked {
            let close = Rect::from_min_max(pos2(head.right() - 44.0, head.top()), head.max);
            if icon_button(ui, close, "Close navigation", Icon::Close, 18.0, true, pal).clicked() {
                act.close = true;
            }
        }

        // Leave less space between the fixed-size header buttons and the first controls.
        head.bottom() + if short { 8.0 } else { 12.0 }
    }

    /// The brand row, target switch, agent tiles and bridge address, from `head_top` down.
    /// Returns the bottom.
    #[allow(clippy::too_many_arguments)]
    fn drawer_controls(
        &mut self,
        ui: &mut Ui,
        left: f32,
        right: f32,
        head_top: f32,
        docked: bool,
        pal: &Palette,
        act: &mut DrawerActions,
    ) -> f32 {
        let painter = ui.painter().clone();
        // Tighter in a short window, so the sessions start higher up
        let short = crate::layout::is_short(ui.ctx());
        let tile_h = if short { 40.0 } else { 48.0 };
        let mut y = self.drawer_head(ui, left, right, head_top, docked, pal, act);
        let (sl, sr) = (left + PAD, right - PAD);
        y = self.target_switch(ui, sl, sr, y, pal, act) + 6.0;
        let agents: &[Backend] = if self.settings.active().kind == TargetKind::Pc {
            &Backend::ALL
        } else {
            &Backend::ALL[..4]
        };
        let tile_w = (sr - sl - 6.0) / 2.0;
        for (i, &agent) in agents.iter().enumerate() {
            let col = (i % 2) as f32;
            let row = (i / 2) as f32;
            let tile = Rect::from_min_size(
                pos2(sl + col * (tile_w + 6.0), y + row * (tile_h + 6.0)),
                vec2(tile_w, tile_h),
            );
            let selected = self.settings.agent == agent;
            if self.agent_tile(ui, tile, agent, selected, pal).clicked() && !selected {
                act.agent = Some(agent);
            }
        }
        let rows = agents.len().div_ceil(2) as f32;
        y += rows * tile_h + (rows - 1.0) * 6.0 + 6.0;
        // .target-url-row
        let target = self.settings.active().clone();
        let url_row = Rect::from_min_max(pos2(sl, y), pos2(sr, y + 28.0));
        let toggle = Rect::from_min_max(pos2(sr - 28.0, y), url_row.max);
        let addr = if target.hide_url {
            mask_url(&target.url)
        } else {
            target.url.clone()
        };
        let style = TextStyle::web(Family::Mono, Weight::W400, crate::theme::TEXT_XS);
        let g = one_line(ui, style, &addr, pal.text_muted, toggle.left() - 4.0 - sl);
        text_left(&painter, g, sl, url_row.center().y, pal.text_muted);
        let (label, icon) = if target.hide_url {
            (format!("Show {} address", target.label), Icon::Eye)
        } else {
            (format!("Hide {} address", target.label), Icon::EyeOff)
        };
        if icon_button(ui, toggle, &label, icon, 14.0, true, pal).clicked() {
            act.toggle_url = Some(target.id.clone());
        }
        url_row.bottom() + if short { 4.0 } else { 14.0 }
    }

    /// `.segmented.target-switch` (two targets + Link) or `.peer-pills`. Returns the bottom.
    fn target_switch(
        &self,
        ui: &mut Ui,
        left: f32,
        right: f32,
        top: f32,
        pal: &Palette,
        act: &mut DrawerActions,
    ) -> f32 {
        let targets = &self.settings.targets;
        let label_style = TextStyle::web(Family::Sans, Weight::W600, 12.0);
        if targets.len() <= 2 {
            // .segmented: padding 3, gap 2, border, radius pill, agent-tinted sweep
            let bar = Rect::from_min_max(pos2(left, top), pos2(right, top + 44.0));
            let p = ui.painter();
            theme_gradient(
                p,
                bar,
                16.0,
                &Gradient::even(
                    120.0,
                    &[pal.surface_raised, mix(pal.agent[1], 0.10, pal.surface)],
                ),
            );
            p.rect_stroke(bar, 16.0, Stroke::new(1.0, pal.border), StrokeKind::Inside);
            let inner = bar.shrink(4.0);
            let n = targets.len() + 1;
            let w = (inner.width() - 2.0 * (n - 1) as f32) / n as f32;
            for (i, t) in targets
                .iter()
                .chain(std::iter::once(&BridgeTarget::phone()))
                .enumerate()
            {
                let rect = Rect::from_min_size(
                    pos2(inner.left() + i as f32 * (w + 2.0), inner.top()),
                    vec2(w, 36.0),
                );
                let link = i == targets.len();
                let selected = !link && t.id == self.settings.active_target;
                let label = if link { "Link" } else { t.label.as_str() };
                let r = interact(
                    ui,
                    rect,
                    ("drawer-target", i),
                    if link { "Link Phone ↔ Phone" } else { label },
                    true,
                    Some(selected),
                );
                let p = ui.painter();
                let fg = if selected {
                    fx::box_shadows(
                        p,
                        rect,
                        16.0,
                        &[BoxShadow::new(
                            0.0,
                            2.0,
                            10.0,
                            0.0,
                            fade(pal.agent[1], 0.35),
                        )],
                    );
                    theme_gradient(p, rect, 16.0, &pal.fill_grad);
                    pal.on_fill
                } else if r.hovered() {
                    pal.text
                } else {
                    pal.text_muted
                };
                let icon = if link || t.kind == TargetKind::Phone {
                    Icon::Phone
                } else {
                    Icon::Laptop
                };
                icon_label(
                    ui,
                    rect,
                    Some((icon, if link { 13.0 } else { 14.0 })),
                    label,
                    label_style,
                    4.0,
                    fg,
                );
                if r.clicked() {
                    if link {
                        act.link = true;
                    } else if !selected {
                        act.target = Some(t.clone());
                    }
                }
            }
            bar.bottom()
        } else {
            // .peer-pills: wrap, gap 4; .peer-pill-btn: 34 high, padding 0 12, gap 6, icon 13
            let (mut x, mut y) = (left, top);
            for (i, t) in targets.iter().enumerate() {
                let g = label_style.galley(ui, &t.label, pal.text);
                let w = 12.0 + 13.0 + 6.0 + g.size().x + 12.0 + 2.0;
                if x > left && x + w > right {
                    x = left;
                    y += 34.0 + 4.0;
                }
                let rect = Rect::from_min_size(pos2(x, y), vec2(w.min(right - left), 34.0));
                let selected = t.id == self.settings.active_target;
                let r = interact(ui, rect, ("drawer-peer", i), &t.label, true, Some(selected));
                let p = ui.painter();
                let fg = if selected {
                    theme_gradient(p, rect, 16.0, &pal.fill_grad);
                    pal.on_fill
                } else {
                    p.rect(
                        rect,
                        16.0,
                        pal.surface,
                        Stroke::new(1.0, pal.border),
                        StrokeKind::Inside,
                    );
                    pal.text_secondary
                };
                let icon = if t.kind == TargetKind::Phone {
                    Icon::Phone
                } else {
                    Icon::Laptop
                };
                icon_label(ui, rect, Some((icon, 13.0)), &t.label, label_style, 6.0, fg);
                if r.clicked() && !selected {
                    act.target = Some(t.clone());
                }
                x += w + 4.0;
            }
            y + 34.0
        }
    }

    /// `.agent-grid .agent-pick.tile-<agent>`: the agent's own ramp and setup state.
    fn agent_tile(
        &self,
        ui: &mut Ui,
        rect: Rect,
        agent: Backend,
        selected: bool,
        pal: &Palette,
    ) -> Response {
        let fixed;
        let tp = if selected && self.settings.follow_agent {
            pal
        } else {
            fixed = pal.with_agent(agent_of(agent), &self.settings.custom_palette);
            &fixed
        };
        let availability = self.conn.agent_availability(self.settings.active(), agent);
        let unlinked = availability == AgentAvailability::NotLinked;
        let needs_setup = availability == AgentAvailability::NeedsSetup;
        let caption = match availability {
            AgentAvailability::NotLinked => "Not linked".to_owned(),
            AgentAvailability::NeedsSetup => "Needs setup".to_owned(),
            _ => self.short_model(agent),
        };
        let r = interact(
            ui,
            rect,
            ("drawer-agent", agent.as_str()),
            agent_short(agent),
            !unlinked,
            Some(selected),
        );
        let p = ui.painter();
        let o = if unlinked { 0.68 } else if needs_setup && !selected { 0.78 } else { 1.0 };
        if selected {
            fx::box_shadows(
                p,
                rect,
                8.0,
                    &[BoxShadow::new(0.0, 2.0, 10.0, 0.0, fade(tp.agent[1], 0.35 * o))],
            );
            theme_gradient(p, rect, 8.0, &tp.fill_grad.gamma_multiply(o));
        } else {
            theme_gradient(
                p,
                rect,
                8.0,
                &Gradient::even(120.0, &[fade(tp.agent[0], 0.10), fade(tp.agent[1], 0.06)]).gamma_multiply(o),
            );
            p.rect_stroke(rect, 8.0, Stroke::new(1.0, pal.border.gamma_multiply(o)), StrokeKind::Inside);
        }
        // Use the same two line boxes across tile states. Scale the text metrics independently of the tile.
        let inner = rect.shrink2(vec2(10.0, 7.0));
        let name_style = TextStyle::web(Family::Sans, Weight::W600, crate::theme::TEXT_XS).line_height(1.5);
        let caption_style = TextStyle::web(Family::Sans, Weight::W500, 10.5).line_height(1.25);
        let top_h = (1.5 * name_style.size).max(14.0);
        let caption_h = 1.25 * caption_style.size;
        let top_c = rect.center().y - (2.0 + caption_h) / 2.0;
        let fg = (if selected { pal.on_fill } else { tp.ink }).gamma_multiply(o);
        let mut name_right = inner.right();
        if needs_setup {
            let st = TextStyle::web(Family::Sans, Weight::W600, 9.5).line_height(1.4);
            let (bg, ink, border) = if selected {
                (Color32::from_black_alpha(66), pal.on_fill, Color32::from_white_alpha(71))
            } else {
                (pal.warning_tint, pal.warning, fade(pal.warning, 0.32))
            };
            let g = st.galley(ui, "Setup", ink.gamma_multiply(o));
            let name_width = name_style.galley(ui, agent_short(agent), fg).size().x;
            let minimum_width = 18.0 + name_width + 4.0 + 12.0 + g.size().x;
            let icon = (minimum_width + 12.0 <= inner.width()).then_some(Icon::Alert);
            let icon_width = icon.map_or(0.0, |_| 12.0);
            let width = 12.0 + icon_width + g.size().x;
            let height = g.size().y.max(10.0) + 4.0;
            let badge = Rect::from_center_size(pos2(inner.right() - width / 2.0, top_c), vec2(width, height));
            p.rect(badge, height / 2.0, bg.gamma_multiply(o), Stroke::new(1.0, border.gamma_multiply(o)), StrokeKind::Inside);
            if let Some(icon) = icon {
                paint_icon(p, icon, pos2(badge.left() + 11.0, top_c), 10.0, ink.gamma_multiply(o));
            }
            text_left(p, g, badge.left() + 6.0 + icon_width, top_c, ink.gamma_multiply(o));
            name_right = badge.left() - 4.0;
        }
        paint_icon(
            p,
            Icon::agent(agent),
            pos2(inner.left() + 6.5, top_c),
            13.0,
            fg,
        );
        let name = one_line(
            ui,
            name_style,
            agent_short(agent),
            fg,
            name_right - inner.left() - 18.0,
        );
        text_left(p, name, inner.left() + 18.0, top_c, fg);
        let cap_c = top_c + top_h / 2.0 + 2.0 + caption_h / 2.0;
        let cap_fg = if selected {
            pal.on_fill.gamma_multiply(0.86 * o)
        } else {
            pal.text_muted.gamma_multiply(o)
        };
        let cap = one_line(
            ui,
            caption_style,
            &caption,
            cap_fg,
            inner.width(),
        );
        text_left(p, cap, inner.left(), cap_c, cap_fg);
        r.on_hover_text(match availability {
            AgentAvailability::NotLinked => "Connect to this bridge to check availability".to_owned(),
            AgentAvailability::NeedsSetup => format!("{} needs setup on this bridge", crate::composer::agent_full_name(agent)),
            _ => caption,
        })
    }

    /// `.drawer-sessions` content: heading + New, the session list, the Cloud section. The lists
    /// scroll on their own with a divider between them, or with `inline` follow each other at full
    /// height inside the scrolling sidebar. `resized`: that sidebar's height just changed.
    /// Returns the bottom.
    #[allow(clippy::too_many_arguments)]
    fn drawer_sessions(
        &mut self,
        ui: &mut Ui,
        section: Rect,
        connected: bool,
        inline: bool,
        resized: bool,
        pal: &Palette,
        act: &mut DrawerActions,
    ) -> f32 {
        let can_change = self.conn.can_change_session();
        let direct_ready = self.settings.direct_api.is_ready(self.settings.agent);
        let can_new = direct_ready || (can_change && connected);
        let mut sessions: Vec<SessionMeta> = self.conn.sessions.clone();
        sessions.extend(self.direct_chat.session_metas());
        sessions.sort_by(|a, b| b.updated_at.total_cmp(&a.updated_at));
        let painter = ui.painter().clone();
        // .section-row: label + New (btn-secondary btn-xs)
        let head = Rect::from_min_size(section.min, vec2(section.width(), 28.0));
        let label = format!("SESSIONS ({})", sessions.len());
        section_label(ui, head.left(), head.center().y + 2.0, None, &label, pal);
        let new_w = xs_width(ui, Some(13.0), "New", Weight::W600);
        let new = Rect::from_min_max(pos2(head.right() - new_w, head.top()), head.max);
        let hint = if can_new {
            format!(
                "Create a new {} session",
                crate::composer::agent_full_name(self.settings.agent)
            )
        } else {
            "Connect to a bridge or enable a Direct API key".into()
        };
        if xs_button(
            ui,
            new,
            Btn::Secondary,
            Some((Icon::Plus, 13.0)),
            "New",
            can_new,
            pal,
        )
        .on_hover_text(hint)
        .clicked()
        {
            act.new_session = true;
        }
        if let Some((_, armed)) = self.drawer.armed_delete.as_ref() {
            let left = DELETE_WINDOW.saturating_sub(armed.elapsed());
            if left.is_zero() {
                self.drawer.armed_delete = None;
            } else {
                ui.ctx().request_repaint_after(left);
            }
        }
        if self
            .drawer
            .rename
            .as_ref()
            .is_some_and(|rename| !sessions.iter().any(|s| s.id == rename.id))
        {
            self.drawer.rename = None;
        }

        const HANDLE_H: f32 = 24.0;
        let list_top = head.bottom() + 8.0;
        if inline {
            let below = |top: f32| egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(section.left(), top), pos2(section.right(), f32::INFINITY)));
            let list = ui
                .scope_builder(below(list_top), |ui| self.session_list(ui, &sessions, can_change, resized, pal))
                .response
                .rect;
            painter.hline(section.x_range(), list.bottom() + 4.0, Stroke::new(1.0, pal.border));
            let area = Rect::from_min_max(pos2(section.left(), list.bottom() + 12.0), pos2(section.right(), f32::INFINITY));
            return area.top() + self.drawer_cloud(ui, area, connected, pal, act);
        }
        let room = section.bottom() - list_top - HANDLE_H;
        if room <= 0.0 {
            return section.bottom();
        }
        let min_local = ROW_H.min(room * 0.4);
        let min_cloud = (ROW_H + 36.0).min(room * 0.5);
        let max_local = room - min_cloud;
        let mut height = (room * self.settings.session_split).clamp(min_local, max_local);
        let handle_rect = |height| Rect::from_min_size(
            pos2(section.left(), list_top + height),
            vec2(section.width(), HANDLE_H),
        );
        let handle = ui
            .interact(handle_rect(height), ui.scope_id().with("session-split"), Sense::click_and_drag())
            .on_hover_and_drag_cursor(egui::CursorIcon::ResizeVertical)
            .on_hover_text("Resize local and cloud sessions");
        handle.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Slider, true, "Resize local and cloud sessions")
        });
        let delta = if handle.dragged() {
            handle.drag_delta().y
        } else if handle.has_focus() {
            ui.input_mut(|input| {
                let down = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown);
                let up = input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp);
                (i32::from(down) - i32::from(up)) as f32 * 12.0
            })
        } else {
            0.0
        };
        if delta != 0.0 {
            height = (height + delta).clamp(min_local, max_local);
            self.settings.session_split = height / room;
            self.mark_dirty();
        }
        let handle_y = handle_rect(height).center().y;
        painter.hline(section.x_range(), handle_y, Stroke::new(1.0, pal.border));
        let grip = if handle.hovered() || handle.dragged() || handle.has_focus() {
            pal.agent[0]
        } else {
            pal.text_muted
        };
        painter.rect_filled(Rect::from_center_size(pos2(section.center().x, handle_y), vec2(32.0, 4.0)), 2.0, grip);

        let local = Rect::from_min_size(pos2(section.left(), list_top), vec2(section.width(), height))
            .expand2(vec2(SESSION_LIST_OUTSET, 0.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(local), |ui| {
            ui.shrink_clip_rect(local);
            egui::ScrollArea::vertical()
                .id_salt("drawer-sessions")
                .max_height(local.height())
                .auto_shrink([false, false])
                .show(ui, |ui| self.session_list(ui, &sessions, can_change, false, pal));
        });

        let cloud = Rect::from_min_max(pos2(section.left(), handle_rect(height).bottom()), section.max);
        ui.scope_builder(egui::UiBuilder::new().max_rect(cloud), |ui| {
            ui.shrink_clip_rect(cloud);
            egui::ScrollArea::vertical()
                .id_salt("drawer-cloud")
                .max_height(cloud.height())
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let area = ui.available_rect_before_wrap();
                    let used = self.drawer_cloud(ui, area, connected, pal, act);
                    ui.advance_cursor_after_rect(Rect::from_min_size(area.min, vec2(area.width(), used)));
                });
        });
        section.bottom()
    }

    /// The local sessions, or a line saying there are none.
    fn session_list(&mut self, ui: &mut Ui, sessions: &[SessionMeta], can_change: bool, resized: bool, pal: &Palette) {
        ui.spacing_mut().item_spacing = vec2(0.0, 4.0);
        if sessions.is_empty() {
            let g = TextStyle::web(Family::Sans, Weight::W400, 12.0).galley_wrapped(ui, "No sessions yet.", pal.text_muted, ui.available_width());
            ui.add_space(8.0);
            let (rect, _) = ui.allocate_exact_size(g.size(), Sense::hover());
            ui.painter().galley(rect.min + vec2(SESSION_LIST_OUTSET, 0.0), g, pal.text_muted);
        } else {
            self.session_rows(ui, sessions, can_change, resized, pal);
        }
        ui.add_space(8.0);
    }

    fn session_rows(
        &mut self,
        ui: &mut Ui,
        sessions: &[SessionMeta],
        can_change: bool,
        resized: bool,
        pal: &Palette,
    ) {
        let custom = self.settings.custom_palette.clone();
        // The list the keyboard moves through.
        self.keys.side_rows = sessions.iter().map(|s| s.id.clone()).collect();
        for (index, session) in sessions.iter().enumerate() {
            let on = self.keys.side == Some(index);
            let reveal = on && std::mem::take(&mut self.keys.reveal);
            let selected = self.active_session.as_deref() == Some(session.id.as_str());
            let armed = self
                .drawer
                .armed_delete
                .as_ref()
                .is_some_and(|(id, _)| id == &session.id);
            let action = crate::keyboard::cursor_row(ui, pal, "session", on, reveal, |ui| ui
                .push_id(&session.id, |ui| {
                    if let Some(rename) = self
                        .drawer
                        .rename
                        .as_mut()
                        .filter(|rename| rename.id == session.id)
                    {
                        if resized {
                            // The keyboard took part of the sidebar: keep the field in view
                            let row = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), RENAME_H));
                            ui.scroll_to_rect(row, None);
                        }
                        rename_row(ui, rename, can_change, selected, pal)
                    } else {
                        session_row(ui, session, selected, armed, can_change, pal, &custom)
                    }
                })
                .inner);
            match action {
                RowAction::None => {}
                RowAction::Select => {
                    let id = session.id.clone();
                    self.select_session(&id);
                    self.dismiss_drawer();
                    ui.ctx().request_repaint();
                    return;
                }
                RowAction::Rename => self.rename_session_row(&session.id),
                RowAction::Cancel => self.drawer.rename = None,
                RowAction::Save(title) => {
                    if crate::direct_chat::is_direct_session(&session.id) {
                        self.direct_chat.rename(&session.id, &title);
                        self.drawer.rename = None;
                        self.toast("Session renamed");
                    } else {
                        self.conn
                            .change_session(request::rename(&session.id, &title));
                    }
                    return;
                }
                RowAction::Delete => {
                    self.delete_session_row(&session.id);
                    if armed {
                        return;
                    }
                }
            }
        }
    }

    pub(crate) fn rename_session_row(&mut self, id: &str) {
        let Some(session) = self.find_session(id) else { return };
        self.drawer.armed_delete = None;
        self.drawer.rename = Some(Rename { id: session.id, title: session.title, focus: true, focused: false });
    }

    /// The first call arms the delete, a second one within the window does it.
    pub(crate) fn delete_session_row(&mut self, id: &str) {
        let armed = self.drawer.armed_delete.as_ref().is_some_and(|(armed, at)| armed == id && at.elapsed() < DELETE_WINDOW);
        if !armed {
            self.drawer.armed_delete = Some((id.to_owned(), Instant::now()));
            return;
        }
        if crate::direct_chat::is_direct_session(id) {
            self.direct_chat.delete(id);
            if self.active_session.as_deref() == Some(id) {
                self.active_session = None;
            }
            self.toast("Session deleted");
        } else {
            self.conn.change_session(request::delete(std::slice::from_ref(&id.to_owned())));
        }
        self.drawer.armed_delete = None;
    }

    /// `.drawer-cloud`. Returns the height it used.
    fn drawer_cloud(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        connected: bool,
        pal: &Palette,
        act: &mut DrawerActions,
    ) -> f32 {
        let painter = ui.painter().clone();
        let cloud = &self.drawer.cloud;
        let cfg = &self.settings.cloud;
        let visible: Vec<&CloudConversationMeta> =
            if !cfg.active_location_id.is_empty() && cfg.locations.len() > 1 {
                cloud
                    .conversations
                    .iter()
                    .filter(|c| c.location_id.is_empty() || c.location_id == cfg.active_location_id)
                    .collect()
            } else {
                cloud.conversations.iter().collect()
            };
        let mut y = area.top();
        // .section-row: GlobeIcon 12 + " Cloud (n)", actions (gap 4)
        let head = Rect::from_min_max(pos2(area.left(), y), pos2(area.right(), y + 28.0));
        section_label(
            ui,
            head.left(),
            head.center().y + 2.0,
            Some(Icon::Globe),
            &format!("CLOUD ({})", visible.len()),
            pal,
        );
        let busy = cloud.busy;
        let enabled = cfg.enabled;
        let (second, second_icon) = if enabled {
            (if busy { "…" } else { "Sync" }, Some((Icon::Refresh, 11.0)))
        } else {
            ("Set up", None)
        };
        let w2 = xs_width(ui, second_icon.map(|i| i.1), second, Weight::W600);
        let b2 = Rect::from_min_max(pos2(head.right() - w2, head.top()), head.max);
        let w1 = xs_width(ui, None, "Save", Weight::W500);
        let b1 = Rect::from_min_max(
            pos2(b2.left() - 4.0 - w1, head.top()),
            pos2(b2.left() - 4.0, head.bottom()),
        );
        if xs_button(ui, b1, Btn::Ghost, None, "Save", connected && !busy, pal)
            .on_hover_text("Save current conversation to global cloud")
            .clicked()
        {
            act.cloud_save = true;
        }
        if enabled {
            if xs_button(
                ui,
                b2,
                Btn::Secondary,
                second_icon,
                second,
                connected && !busy,
                pal,
            )
            .on_hover_text("Sync cloud conversations")
            .clicked()
            {
                act.cloud_sync = true;
            }
        } else if xs_button(ui, b2, Btn::Secondary, None, "Set up", true, pal)
            .on_hover_text("Configure private Git repo for global cloud sync")
            .clicked()
        {
            act.cloud_setup = true;
        }
        y = head.bottom();

        // .cloud-loc-pills: wrap, gap 4, margin 4 0; .cloud-loc-pill: 24 high, 11px 600
        if cfg.locations.len() > 1 {
            y += 4.0;
            let st = TextStyle::web(Family::Sans, Weight::W600, 11.0);
            let mut x = area.left();
            for (i, loc) in cfg.locations.iter().enumerate() {
                let active = loc.id == cfg.active_location_id;
                let fg = if active {
                    pal.on_fill
                } else {
                    pal.text_secondary
                };
                let g = st.galley(ui, &loc.name, fg);
                let w = (g.size().x + 16.0 + 2.0).min(area.width());
                if x > area.left() && x + w > area.right() {
                    x = area.left();
                    y += 24.0 + 4.0;
                }
                let rect = Rect::from_min_size(pos2(x, y), vec2(w, 24.0));
                let r = interact(ui, rect, ("cloud-loc", i), &loc.name, true, Some(active));
                if active {
                    theme_gradient(&painter, rect, 12.0, &pal.fill_grad);
                } else {
                    painter.rect(
                        rect,
                        12.0,
                        pal.surface,
                        Stroke::new(1.0, pal.border),
                        StrokeKind::Inside,
                    );
                }
                text_left(&painter, g, rect.left() + 9.0, rect.center().y, fg);
                if r.clicked() && !active {
                    act.cloud_location = Some(loc.id.clone());
                }
                x += w + 4.0;
            }
            y += 24.0 + 4.0;
        }

        if visible.is_empty() {
            let text = if enabled {
                "Tap Save to upload this chat, or Sync to pull."
            } else {
                "Tap Set up to link a private Git repo, or Save locally."
            };
            let g = TextStyle::web(Family::Sans, Weight::W400, 11.0)
                .line_height(1.4)
                .galley_wrapped(ui, text, pal.text_muted, area.width());
            let h = g.size().y;
            painter.galley(pos2(area.left(), y + 8.0), g, pal.text_muted);
            y += 8.0 + h + 8.0;
        } else {
            let custom = self.settings.custom_palette.clone();
            for (i, c) in visible.iter().take(15).enumerate() {
                let rect = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), ROW_H));
                y += ROW_H + 4.0;
                let r = interact(
                    ui,
                    rect,
                    ("cloud-row", i),
                    &format!("Open cloud conversation {}", c.title),
                    true,
                    None,
                );
                if r.hovered() {
                    painter.rect_filled(rect, 14.0, pal.surface_raised);
                }
                let sub = format!(
                    "{}{} · {} msgs",
                    if c.location_name.is_empty() {
                        String::new()
                    } else {
                        format!("{} · ", c.location_name)
                    },
                    if c.source_host.is_empty() {
                        "cloud"
                    } else {
                        &c.source_host
                    },
                    c.message_count
                );
                let tag = pal.with_agent(agent_of(c.backend), &custom);
                row_content(
                    ui,
                    rect.shrink(1.0),
                    8.0,
                    &c.id,
                    &c.title,
                    &sub,
                    false,
                    (agent_short(c.backend), &tag),
                    &relative_time(c.updated_at as f64),
                    false,
                    pal,
                );
                if r.clicked() {
                    act.cloud_open = Some((c.id.clone(), c.location_id.clone()));
                }
            }
            y += 8.0;
        }
        y - area.top()
    }

    /// `.drawer-foot`: theme cycle, Start/Restart bridge (grows), Run Termux setup, Settings.
    fn drawer_footer(
        &self,
        ui: &mut Ui,
        row: Rect,
        connected: bool,
        pal: &Palette,
        act: &mut DrawerActions,
    ) {
        let theme = self.settings.theme;
        let icon = match theme {
            ThemeMode::Dark | ThemeMode::Slate | ThemeMode::BlackHole => Icon::Moon,
            ThemeMode::Light | ThemeMode::LightColor => Icon::Sun,
            ThemeMode::Laptop | ThemeMode::Custom => Icon::Palette,
        };
        let theme_btn = Rect::from_min_size(row.min, vec2(40.0, 44.0));
        let label = format!("Theme: {}", theme_name(theme));
        if icon_button(ui, theme_btn, &label, icon, 17.0, true, pal)
            .on_hover_text(format!("{label} (tap to cycle)"))
            .clicked()
        {
            act.cycle_theme = true;
        }
        let settings = Rect::from_min_max(pos2(row.right() - 40.0, row.top()), row.max);
        if icon_button(ui, settings, "Settings", Icon::Settings, 17.0, true, pal).clicked() {
            act.settings = true;
        }
        let target = self.settings.active();
        let phone = target.is_this_phone();
        let mut right = settings.left() - 4.0;
        if phone && connected {
            let setup =
                Rect::from_min_max(pos2(right - 40.0, row.top()), pos2(right, row.bottom()));
            right = setup.left() - 4.0;
            if icon_button(
                ui,
                setup,
                "Run Termux setup",
                Icon::Refresh,
                17.0,
                true,
                pal,
            )
            .clicked()
            {
                act.termux_setup = true;
            }
        }
        if platform::can_launch_apps() {
            let apps = Rect::from_min_max(pos2(right - 40.0, row.top()), pos2(right, row.bottom()));
            right = apps.left() - 4.0;
            if icon_button(ui, apps, "Apps", Icon::Phone, 17.0, true, pal).clicked() {
                act.apps = true;
            }
        }
        if phone || connected {
            // .btn-secondary.btn-sm.foot-grow: 36 high, radius 8, gap 8, 12px 600
            let bridge = Rect::from_min_max(
                pos2(theme_btn.right() + 4.0, row.center().y - 18.0),
                pos2(right, row.center().y + 18.0),
            );
            let label = if connected {
                "Restart bridge"
            } else {
                "Start bridge"
            };
            if button(
                ui,
                bridge,
                Btn::Secondary,
                8.0,
                Some((Icon::Terminal, 14.0)),
                label,
                8.0,
                Weight::W600,
                true,
                pal,
            )
            .clicked()
            {
                act.bridge = true;
            }
        }
    }
}

// ------------------------------------------------------------------------------------------
// Rows
// ------------------------------------------------------------------------------------------

pub(crate) fn session_title(session: &SessionMeta) -> &str {
    let title = session.title.trim();
    if title.is_empty() {
        "Untitled session"
    } else {
        title
    }
}

/// `.session-item-wrap`: the row button + rename + delete (armed: "Delete" in danger).
fn session_row(
    ui: &mut Ui,
    session: &SessionMeta,
    selected: bool,
    armed: bool,
    can_change: bool,
    pal: &Palette,
    custom: &CustomPalette,
) -> RowAction {
    let (wrap, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H), Sense::hover());
    if !ui.is_rect_visible(wrap) {
        return RowAction::None;
    }
    let title = session_title(session);
    let hovered = ui.rect_contains_pointer(wrap);
    let p = ui.painter().clone();
    if selected {
        theme_gradient(&p, wrap, 14.0, &pal.agent_soft_grad);
        p.rect_stroke(
            wrap,
            14.0,
            Stroke::new(1.0, pal.agent_line),
            StrokeKind::Inside,
        );
    } else if hovered {
        p.rect_filled(wrap, 14.0, pal.surface_raised);
    }
    let inner = wrap.shrink(1.0);
    let cy = inner.center().y;
    let btn_o = if hovered || selected { 1.0 } else { 0.72 };
    // .session-delete-btn (margin-right 4); armed: width auto, padding 0 8, 11px 700
    let del_style = TextStyle::web(Family::Sans, Weight::W700, 11.0);
    let del_w = if armed {
        del_style.galley(ui, "Delete", pal.danger).size().x + 16.0 + 2.0
    } else {
        28.0
    };
    let delete = Rect::from_min_max(
        pos2(inner.right() - 4.0 - del_w, cy - 14.0),
        pos2(inner.right() - 4.0, cy + 14.0),
    );
    let mut right = delete.left();
    let mut action = RowAction::None;
    if !armed {
        let rename = Rect::from_min_max(
            pos2(right - 4.0 - 28.0, cy - 14.0),
            pos2(right - 4.0, cy + 14.0),
        );
        right = rename.left();
        if row_icon_button(
            ui,
            rename,
            &format!("Rename {title}"),
            Icon::Pencil,
            can_change,
            btn_o,
            false,
            pal,
        )
        .clicked()
        {
            action = RowAction::Rename;
        }
    }
    let row = Rect::from_min_max(inner.min, pos2(right, inner.max.y));
    let select = interact(
        ui,
        row,
        "row",
        &format!("Open session {title}"),
        true,
        Some(selected),
    );
    if armed {
        let r = interact(
            ui,
            delete,
            "delete",
            &format!("Confirm deleting {title}"),
            can_change,
            None,
        );
        let o = if can_change { 1.0 } else { 0.42 };
        p.rect(
            delete,
            8.0,
            pal.danger_tint.gamma_multiply(o),
            Stroke::new(
                1.0,
                if r.hovered() {
                    pal.border
                } else {
                    Color32::TRANSPARENT
                },
            ),
            StrokeKind::Inside,
        );
        let g = del_style.galley(ui, "Delete", pal.danger.gamma_multiply(o));
        text_left(&p, g, delete.left() + 9.0, cy, pal.danger.gamma_multiply(o));
        if r.on_hover_text("Tap again to delete").clicked() {
            action = RowAction::Delete;
        }
    } else if row_icon_button(
        ui,
        delete,
        &format!("Delete {title}"),
        Icon::Trash,
        can_change,
        btn_o,
        true,
        pal,
    )
    .on_hover_text("Delete session")
    .clicked()
    {
        action = RowAction::Delete;
    }
    let unread = !selected && crate::notify::is_unread(&session.id);
    let tag = pal.with_agent(agent_of(session.backend()), custom);
    // .session-row: padding 8, padding-right 4
    row_content(
        ui,
        row,
        4.0,
        &session.id,
        title,
        &session.cwd,
        true,
        (agent_short(session.backend()), &tag),
        &relative_time(session.updated_at),
        unread,
        pal,
    );
    if select.clicked() {
        return RowAction::Select;
    }
    action
}

/// The inside of a `.session-row` (inside its 1 px border): avatar, title + path, tag + time.
#[allow(clippy::too_many_arguments)]
fn row_content(
    ui: &Ui,
    row: Rect,
    pad_r: f32,
    id: &str,
    title: &str,
    sub: &str,
    folder: bool,
    tag: (&str, &Palette),
    time: &str,
    unread: bool,
    pal: &Palette,
) {
    let p = ui.painter();
    let cy = row.center().y;
    // .session-avatar: 36, radius 11, 135deg hsl(h 70% 48%) -> hsl(h+40 65% 38%), inset top highlight
    let avatar = Rect::from_min_size(pos2(row.left() + 8.0, cy - 18.0), Vec2::splat(36.0));
    let hue = session_hue(id);
    theme_gradient(
        p,
        avatar,
        11.0,
        &Gradient::even(135.0, &[hsl(hue, 0.70, 0.48), hsl(hue + 40.0, 0.65, 0.38)]),
    );
    fx::inset_highlight(p, avatar, 11.0, 1.0, Color32::from_white_alpha(64));
    if unread {
        // Acrux's unread mark (tab strip): the agent's dot with a ring in the info colour.
        let dot = avatar.right_top() + vec2(-2.0, 2.0);
        p.circle_filled(dot, 4.0, tag.1.agent[0]);
        p.circle_stroke(dot, 6.0, Stroke::new(1.5, pal.info));
    }
    let g = TextStyle::web(Family::Display, Weight::W700, 12.0).galley(
        ui,
        &session_initials(title),
        Color32::WHITE,
    );
    p.galley(avatar.center() - g.size() / 2.0, g, Color32::WHITE);
    // Both metadata labels use the same font size and share the title and path line positions.
    let (name, tp) = tag;
    let meta_style = TextStyle::web(Family::Sans, Weight::W400, 11.0).line_height(1.5);
    let tag_g = TextStyle { weight: Weight::W600, ..meta_style }.galley(ui, name, tp.ink);
    let time_g = meta_style.galley(ui, time, pal.text_muted);
    let side_right = row.right() - pad_r;
    let tag_w = tag_g.size().x + 16.0;
    let tw = time_g.size().x;
    let time_left = side_right - tw;
    let text_l = avatar.right() + 12.0;
    let title_width = side_right - tag_w.max(tw) - 8.0 - text_l;
    let title_style = TextStyle::web(Family::Sans, Weight::W500, 13.0);
    let title = (title_width > 0.0).then(|| one_line(ui, title_style, title, pal.text, title_width));
    let path_right = time_left - 8.0;
    let icon_size = if folder && !sub.is_empty() && path_right - text_l >= 10.5 { 10.5 } else { 0.0 };
    let path_x = text_l + if icon_size > 0.0 { icon_size + 3.0 } else { 0.0 };
    let path_width = path_right - path_x;
    let path = (!sub.is_empty() && path_width > 0.0).then(|| {
        let style = TextStyle::web(Family::Mono, Weight::W400, 10.0);
        if folder {
            fit_session_path(ui, style, sub, pal.text_muted, path_width)
        } else {
            one_line(ui, style, sub, pal.text_muted, path_width)
        }
    });
    let tag_h = tag_g.size().y;
    let upper_h = title.as_ref().map_or(0.0, |g| g.size().y).max(tag_h);
    let lower_h = path.as_ref().map_or(0.0, |g| g.size().y).max(icon_size).max(time_g.size().y);
    let gap = 2.0;
    let top = cy - (upper_h + gap + lower_h) / 2.0;
    let title_c = top + upper_h / 2.0;
    let path_c = top + upper_h + gap + lower_h / 2.0;
    let tag_rect = Rect::from_center_size(pos2(side_right - tag_w / 2.0, title_c), vec2(tag_w, tag_h));
    theme_gradient(p, tag_rect, tag_h / 2.0, &tp.agent_soft_grad);
    text_left(p, tag_g, tag_rect.left() + 8.0, title_c, tp.ink);
    text_left(p, time_g, time_left, path_c, pal.text_muted);
    if let Some(g) = title {
        text_left(p, g, text_l, title_c, pal.text);
    }
    if icon_size > 0.0 {
        let folder_colour = mix(pal.text_muted, 0.6, pal.text_secondary);
        paint_icon(p, Icon::Folder, pos2(text_l + icon_size / 2.0, path_c), icon_size, folder_colour);
    }
    if let Some(g) = path {
        text_left(p, g, path_x, path_c, pal.text_muted);
    }
}

/// `.session-rename-form`: input (32 high, agent-line border, code-bg) + Save + Cancel.
fn rename_row(
    ui: &mut Ui,
    rename: &mut Rename,
    can_change: bool,
    selected: bool,
    pal: &Palette,
) -> RowAction {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), RENAME_H), Sense::hover());
    let p = ui.painter().clone();
    if selected {
        theme_gradient(&p, rect, 14.0, &pal.agent_soft_grad);
        p.rect_stroke(
            rect,
            14.0,
            Stroke::new(1.0, pal.agent_line),
            StrokeKind::Inside,
        );
    }
    let inner = rect.shrink(9.0);
    let cy = inner.center().y;
    let cancel = Rect::from_min_max(
        pos2(inner.right() - 28.0, cy - 14.0),
        pos2(inner.right(), cy + 14.0),
    );
    let save = cancel.translate(vec2(-32.0, 0.0));
    let input = Rect::from_min_max(
        pos2(inner.left(), cy - 16.0),
        pos2(save.left() - 4.0, cy + 16.0),
    );
    if rename.focused {
        p.rect_stroke(
            input.expand(2.0),
            10.0,
            Stroke::new(2.0, pal.agent_soft),
            StrokeKind::Inside,
        );
    }
    p.rect(
        input,
        8.0,
        pal.code_bg,
        Stroke::new(
            1.0,
            if rename.focused {
                pal.agent[0]
            } else {
                pal.agent_line
            },
        ),
        StrokeKind::Inside,
    );
    let focus = std::mem::take(&mut rename.focus);
    if focus {
        response.scroll_to_me(None);
    }
    let opts = TextFieldOptions {
        hint: "New session title",
        font_size: crate::fonts::web_size(crate::theme::TEXT_XS),
        text_colour: pal.text,
        hint_colour: pal.text_muted,
        accent: pal.agent[1],
        request_focus: focus,
        ..Default::default()
    };
    let field_h = opts.font_size * 1.35;
    let text_rect = Rect::from_min_max(
        pos2(input.left() + 8.0, cy - field_h / 2.0),
        pos2(input.right() - 8.0, cy + field_h / 2.0),
    );
    let edited = ui
        .scope_builder(egui::UiBuilder::new().max_rect(text_rect), |ui| {
            text_field(ui, "rename-field", &mut rename.title, &opts)
        })
        .inner;
    rename.focused = edited.focused;
    let title = rename.title.replace(char::is_whitespace, " ");
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    let can_save = can_change && !title.is_empty();
    // .session-rename-action.is-save: fill-grad, on-fill
    let r = interact(ui, save, "rename-save", "Save session name", can_save, None);
    let o = if can_save { 1.0 } else { 0.42 };
    theme_gradient(&p, save, 8.0, &pal.fill_grad.gamma_multiply(o));
    paint_icon(
        &p,
        Icon::Check,
        save.center(),
        13.0,
        pal.on_fill.gamma_multiply(o),
    );
    let save_clicked = r.on_hover_text("Save").clicked();
    let r = interact(ui, cancel, "rename-cancel", "Cancel rename", true, None);
    let (bg, fg) = if r.hovered() {
        (pal.surface_hover, pal.text)
    } else {
        (pal.surface_raised, pal.text_secondary)
    };
    p.rect(
        cancel,
        8.0,
        bg,
        Stroke::new(1.0, pal.border),
        StrokeKind::Inside,
    );
    paint_icon(&p, Icon::Close, cancel.center(), 13.0, fg);
    if r.on_hover_text("Cancel").clicked() {
        RowAction::Cancel
    } else if can_save && (save_clicked || edited.submitted) {
        RowAction::Save(title)
    } else {
        RowAction::None
    }
}

// ------------------------------------------------------------------------------------------
// Controls (local versions of the web's button classes)
// ------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Btn {
    /// `.btn-secondary`: agent-tinted sweep, border, `--text`; hover brighter + border-strong;
    /// active `scale(.96)`.
    Secondary,
    /// `.btn-ghost`: transparent, `--text-secondary`, 500; hover surface-raised + `--text`.
    Ghost,
}

/// AI | Files: which side the sidebar shows, like the top bar's view switch, between `left` and
/// `right` (icons only when the labels don't fit). Returns the side tapped.
fn side_switch(ui: &Ui, left: f32, right: f32, row: egui::Rangef, files: bool, pal: &Palette) -> Option<bool> {
    let labelled = right - left >= 112.0;
    let widths = if labelled { [45.0, 62.0] } else { [34.0, 34.0] };
    let track = Rect::from_min_max(
        pos2(right - widths[0] - widths[1] - 5.0, row.center() - 17.0),
        pos2(right, row.center() + 17.0),
    );
    let p = ui.painter();
    p.rect(track, 12.0, pal.surface, Stroke::new(1.0, pal.border), StrokeKind::Inside);
    let mut x = track.left() + 2.0;
    let mut picked = None;
    let sides = [(false, Icon::Spark, "AI", "Agents and sessions"), (true, Icon::Folder, "Files", "Files sidebar")];
    for ((side, icon, label, tip), width) in sides.into_iter().zip(widths) {
        let button = Rect::from_min_max(pos2(x, track.top() + 2.0), pos2(x + width, track.bottom() - 2.0));
        x += width + 1.0;
        // The full row height takes the touch.
        let hit = Rect::from_x_y_ranges(button.x_range(), row);
        let on = side == files;
        let r = interact(ui, hit, ("drawer-side", side), tip, true, Some(on));
        let fg = if on {
            theme_gradient(p, button, 10.0, &pal.fill_grad);
            pal.on_fill
        } else if r.hovered() {
            p.rect_filled(button, 10.0, pal.surface_hover);
            pal.text
        } else {
            pal.text_muted
        };
        let style = TextStyle::web(Family::Sans, Weight::W600, 12.0);
        icon_label(ui, button, Some((icon, 13.0)), if labelled { label } else { "" }, style, if labelled { 4.0 } else { 0.0 }, fg);
        if r.clicked() && !on {
            picked = Some(side);
        }
    }
    picked
}

/// A click target with its accessibility label (`selected` for radio-like buttons).
fn interact(
    ui: &Ui,
    rect: Rect,
    salt: impl egui::AsIdSalt,
    label: &str,
    enabled: bool,
    selected: Option<bool>,
) -> Response {
    let id = ui.scope_id().with(("drawer", salt));
    let r = ui.interact(
        rect,
        id,
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    let label = label.to_owned();
    r.widget_info(move || match selected {
        Some(s) => egui::WidgetInfo::selected(egui::Role::Button, enabled, s, &label),
        None => egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label),
    });
    r
}

/// `.btn-ghost.btn-icon` (and the 28 px `.target-url-toggle`): radius 8, hover surface-raised.
fn icon_button(
    ui: &Ui,
    rect: Rect,
    label: &str,
    icon: Icon,
    size: f32,
    enabled: bool,
    pal: &Palette,
) -> Response {
    let r = interact(ui, rect, label, label, enabled, None);
    let o = if enabled { 1.0 } else { 0.42 };
    let fg = if r.hovered() && enabled {
        ui.painter().rect_filled(rect, 8.0, pal.surface_raised);
        pal.text
    } else {
        pal.text_secondary
    };
    paint_icon(
        ui.painter(),
        icon,
        rect.center(),
        size,
        fg.gamma_multiply(o),
    );
    r.on_hover_text(label)
}

/// Session action button (28 px, radius 8, muted, opacity .72 until the row is hovered or
/// selected); hover: surface-hover + border + `--text` (`--danger` for delete).
#[allow(clippy::too_many_arguments)]
fn row_icon_button(
    ui: &Ui,
    rect: Rect,
    label: &str,
    icon: Icon,
    enabled: bool,
    o: f32,
    danger: bool,
    pal: &Palette,
) -> Response {
    let r = interact(ui, rect, label, label, enabled, None);
    let o = if enabled { o } else { o * 0.42 };
    let fg = if r.hovered() && enabled {
        ui.painter().rect(
            rect,
            8.0,
            pal.surface_hover,
            Stroke::new(1.0, pal.border),
            StrokeKind::Inside,
        );
        if danger { pal.danger } else { pal.text }
    } else {
        pal.text_muted
    };
    paint_icon(
        ui.painter(),
        icon,
        rect.center(),
        14.0,
        fg.gamma_multiply(o),
    );
    r
}

/// Width of a `.btn-xs` (padding 0 12, gap 4, 12px).
fn xs_width(ui: &Ui, icon: Option<f32>, label: &str, weight: Weight) -> f32 {
    let g = TextStyle::web(Family::Sans, weight, 12.0).galley(ui, label, Color32::WHITE);
    12.0 + icon.map_or(0.0, |s| s + 4.0) + g.size().x + 12.0 + 2.0
}

/// `.btn-xs` (28 high, radius pill, 12px, gap 4).
fn xs_button(
    ui: &Ui,
    rect: Rect,
    kind: Btn,
    icon: Option<(Icon, f32)>,
    label: &str,
    enabled: bool,
    pal: &Palette,
) -> Response {
    let weight = if kind == Btn::Ghost {
        Weight::W500
    } else {
        Weight::W600
    };
    button(ui, rect, kind, 14.0, icon, label, 4.0, weight, enabled, pal)
}

/// A labelled button of `kind`, content centred (disabled: opacity .42).
#[allow(clippy::too_many_arguments)]
fn button(
    ui: &Ui,
    rect: Rect,
    kind: Btn,
    radius: f32,
    icon: Option<(Icon, f32)>,
    label: &str,
    gap: f32,
    weight: Weight,
    enabled: bool,
    pal: &Palette,
) -> Response {
    let r = interact(ui, rect, label, label, enabled, None);
    let o = if enabled { 1.0 } else { 0.42 };
    let hovered = r.hovered() && enabled;
    let pressed = r.is_pointer_button_down_on() && enabled && kind == Btn::Secondary;
    let s = fx::tween(
        ui.ctx(),
        r.id.with("press"),
        if pressed { 0.96 } else { 1.0 },
        0.18,
        Ease::STANDARD,
    );
    let rect = Rect::from_center_size(rect.center(), rect.size() * s);
    let p = ui.painter();
    let fg = match kind {
        Btn::Secondary => {
            let (a, b, border) = if hovered {
                (
                    pal.surface_hover,
                    mix(pal.agent[1], 0.16, pal.surface_raised),
                    pal.border_strong,
                )
            } else {
                (
                    pal.surface_raised,
                    mix(pal.agent[1], 0.10, pal.surface),
                    pal.border,
                )
            };
            theme_gradient(
                p,
                rect,
                radius,
                &Gradient::even(120.0, &[a, b]).gamma_multiply(o),
            );
            p.rect_stroke(
                rect,
                radius,
                Stroke::new(1.0, border.gamma_multiply(o)),
                StrokeKind::Inside,
            );
            pal.text
        }
        Btn::Ghost => {
            if hovered {
                p.rect_filled(rect, radius, pal.surface_raised);
                pal.text
            } else {
                pal.text_secondary
            }
        }
    };
    icon_label(
        ui,
        rect,
        icon,
        label,
        TextStyle::web(Family::Sans, weight, 12.0),
        gap,
        fg.gamma_multiply(o),
    );
    r
}

/// Icon + label centred in `rect` (clipped to it).
fn icon_label(
    ui: &Ui,
    rect: Rect,
    icon: Option<(Icon, f32)>,
    label: &str,
    style: TextStyle,
    gap: f32,
    fg: Color32,
) {
    let icon_w = icon.map_or(0.0, |(_, s)| s + gap);
    let g = one_line(ui, style, label, fg, (rect.width() - 8.0 - icon_w).max(1.0));
    let total = icon_w + g.size().x;
    let x = rect.center().x - total / 2.0;
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if let Some((icon, size)) = icon {
        paint_icon(&p, icon, pos2(x + size / 2.0, rect.center().y), size, fg);
    }
    text_left(&p, g, x + icon_w, rect.center().y, fg);
}

/// `.section-label`: Space Grotesk 700 12px, tracking .06em, uppercase, muted (+ an inline icon).
fn section_label(ui: &Ui, left: f32, cy: f32, icon: Option<Icon>, text: &str, pal: &Palette) {
    let mut x = left;
    if let Some(icon) = icon {
        paint_icon(ui.painter(), icon, pos2(x + 6.0, cy), 12.0, pal.text_muted);
        x += 12.0 + 4.0;
    }
    let g = TextStyle::web(Family::Display, Weight::W700, 12.0)
        .tracking(0.06)
        .galley(ui, text, pal.text_muted);
    text_left(ui.painter(), g, x, cy, pal.text_muted);
}

// ------------------------------------------------------------------------------------------
// Painting helpers
// ------------------------------------------------------------------------------------------

fn theme_gradient(painter: &egui::Painter, rect: Rect, radius: f32, g: &Gradient) {
    crate::theme::gradient_rect(painter, rect, radius, g);
}

fn paint_drawer_shadow(painter: &egui::Painter, panel: Rect, screen: Rect, pal: &Palette, slide: f32) {
    let colour = match pal.mode {
        ThemeMode::Light => Color32::from_rgba_unmultiplied(40, 50, 110, 46),
        ThemeMode::LightColor => Color32::from_rgba_unmultiplied(34, 48, 120, 51),
        _ => Color32::from_black_alpha(102),
    };
    let mut painter = painter.clone();
    painter.set_clip_rect(screen);
    fx::box_shadows(&painter, panel, 0.0, &[BoxShadow::new(12.0, 0.0, 40.0, 0.0, colour.gamma_multiply(slide.clamp(0.0, 1.0)))]);
}

/// One line of text, cut with an ellipsis at `max_w` (`text-overflow: ellipsis`).
fn one_line(ui: &Ui, style: TextStyle, text: &str, colour: Color32, max_w: f32) -> Arc<Galley> {
    let mut job = style.job(text, colour, max_w.max(1.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('…');
    ui.fonts_mut(|f| f.layout_job(job))
}

/// A galley with its left edge at `x`, centred on `cy`.
fn text_left(painter: &egui::Painter, g: Arc<Galley>, x: f32, cy: f32, colour: Color32) {
    let y = cy - g.size().y / 2.0;
    painter.galley(pos2(x, y), g, colour);
}

/// `background: <gradient>; background-clip: text` (`.brand-title`): the galley's glyph mesh
/// recoloured by `g` over the text box. Lay the galley out in white.
fn gradient_text(painter: &egui::Painter, pos: Pos2, galley: Arc<Galley>, g: &Gradient) {
    let size = galley.size();
    let font_tex = painter.fonts(|f| f.font_image_size());
    let opts = painter.ctx().tessellation_options(|o| *o);
    let mut tess = Tessellator::new(painter.pixels_per_point(), opts, font_tex, Vec::new());
    let mut mesh = Mesh::default();
    let pos = pos.round();
    tess.tessellate_text(&TextShape::new(pos, galley, Color32::WHITE), &mut mesh);
    let area = Rect::from_min_size(pos, size);
    for v in &mut mesh.vertices {
        let coverage = v.color.a() as f32 / 255.0;
        v.color = g.color_at(area, v.pos).gamma_multiply(coverage);
    }
    painter.add(Shape::mesh(mesh));
}

/// CSS `hsl(h s% l%)` (hue in degrees, wraps).
fn hsl(h: f32, s: f32, l: f32) -> Color32 {
    let h = h.rem_euclid(360.0) / 360.0;
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let ch = |mut t: f32| {
        t = t.rem_euclid(1.0);
        let v = if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        };
        (v.clamp(0.0, 1.0) * 255.0).round() as u8
    };
    Color32::from_rgb(ch(h + 1.0 / 3.0), ch(h), ch(h - 1.0 / 3.0))
}

// ------------------------------------------------------------------------------------------
// Pure helpers (ported from Drawer.tsx / agents.tsx)
// ------------------------------------------------------------------------------------------

/// The custom theme's surface + bg colours for [`Tokens::resolve`].
fn custom_surface(c: &CustomPalette) -> Option<(Color32, Color32)> {
    Some((
        Color32::from_hex(&c.surface).ok()?,
        Color32::from_hex(&c.bg).ok()?,
    ))
}

/// `THEME_NAME` (Drawer.tsx).
fn theme_name(t: ThemeMode) -> &'static str {
    match t {
        ThemeMode::Dark => "Naron",
        ThemeMode::BlackHole => "Black Hole",
        ThemeMode::Light => "Starlight",
        ThemeMode::LightColor => "Aurora Light",
        ThemeMode::Slate => "Slate",
        ThemeMode::Laptop => "Laptop",
        ThemeMode::Custom => "Custom",
    }
}

/// `sessionHue`: a stable hue per id (UTF-16 code units, like `charCodeAt`).
fn session_hue(id: &str) -> f32 {
    id.encode_utf16()
        .fold(0u32, |h, c| (h * 31 + u32::from(c)) % 360) as f32
}

/// `sessionInitials`: first letters of the first two words of the alphanumeric title.
fn session_initials(title: &str) -> String {
    let mut words = title
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty());
    let a = words.next().and_then(|w| w.chars().next()).unwrap_or('?');
    let b = words.next().and_then(|w| w.chars().next());
    let mut s = String::new();
    s.push(a.to_ascii_uppercase());
    if let Some(b) = b {
        s.push(b.to_ascii_uppercase());
    }
    s
}

/// Preserve the end of the workspace path when the row runs out of space.
pub(crate) fn fit_session_path(ui: &Ui, style: TextStyle, path: &str, colour: Color32, width: f32) -> Arc<Galley> {
    let full = style.galley(ui, path, colour);
    if full.size().x <= width {
        return full;
    }
    let starts: Vec<_> = path.char_indices().map(|(index, _)| index).collect();
    let suffix = |start| format!("…{}", &path[start..]);
    let first = starts.partition_point(|&start| style.galley(ui, &suffix(start), colour).size().x > width);
    one_line(ui, style, &suffix(starts.get(first).copied().unwrap_or(path.len())), colour, width)
}

/// `maskUrl`: keeps the scheme and port, hides the host ("http://•••••:8787").
fn mask_url(url: &str) -> String {
    let (scheme, rest) = match url.find("://") {
        Some(i)
            if url[..i]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_') =>
        {
            (&url[..i + 3], &url[i + 3..])
        }
        _ => ("", url),
    };
    let host_end = rest.find(['/', ':']).unwrap_or(rest.len());
    if host_end == 0 {
        return "•••••".into();
    }
    let after = &rest[host_end..];
    let port = after
        .strip_prefix(':')
        .map(|p| {
            p.chars()
                .take_while(char::is_ascii_digit)
                .collect::<String>()
        })
        .filter(|p| !p.is_empty());
    format!(
        "{scheme}•••••{}",
        port.map(|p| format!(":{p}")).unwrap_or_default()
    )
}

/// `relativeTime(ts)` (ms since the epoch).
fn relative_time(ts: f64) -> String {
    if ts <= 0.0 {
        return String::new();
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
        * 1000.0;
    let m = ((now - ts).max(0.0) / 60000.0).round();
    if m < 1.0 {
        return "now".into();
    }
    if m < 60.0 {
        return format!("{m} min");
    }
    let h = (m / 60.0).round();
    if h < 24.0 {
        format!("{h} h")
    } else {
        format!("{} d", (h / 24.0).round())
    }
}

/// `shortenModelLabel` (agents.tsx).
fn shorten_model_label(label: &str, id: &str) -> String {
    let lower = label.to_ascii_lowercase();
    let clean = match lower.find("(latest)") {
        Some(i) => format!("{}{}", label[..i].trim_end(), label[i + 8..].trim_start()),
        None => label.to_owned(),
    };
    let clean = clean.trim();
    if clean.chars().count() <= 20 {
        clean.to_owned()
    } else if id.chars().count() <= 20 {
        id.to_owned()
    } else {
        clean.chars().take(19).chain(std::iter::once('…')).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_os = "android"))]
    #[test]
    fn dragging_session_split_moves_cloud_pane_at_phone_width() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut harness = Harness::builder()
            .with_size(vec2(320.0, 640.0))
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_eframe(|cc| {
                let demo = crate::DemoOptions::from_hash("state=populated&open=drawer&effects=fast").unwrap();
                NaronApp::with_demo(cc, demo)
            });
        harness.run_steps(20);
        let grip = harness.get_by_label("Resize local and cloud sessions").rect().center();
        let save = harness.get_by_label("Save").rect().top();
        let end = grip - vec2(0.0, 32.0);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        harness.event(egui::Event::PointerMoved(grip));
        harness.event(button(grip, true));
        harness.step();
        harness.event(egui::Event::PointerMoved(end));
        harness.step();
        harness.event(button(end, false));
        harness.run_steps(2);

        assert!(harness.state().settings.session_split < 0.5);
        assert!(harness.get_by_label("Save").rect().top() < save);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn the_sidebar_turns_to_files_and_a_tap_links_one() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut harness = Harness::builder()
            .with_size(vec2(360.0, 640.0))
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_eframe(|cc| NaronApp::with_demo(cc, crate::DemoOptions::from_hash("state=populated&open=drawer&effects=fast").unwrap()));
        harness.state_mut().editor.initialized_browser_demo();
        harness.run_steps(20);
        assert!(harness.query_by_label("Cargo.toml").is_none());
        harness.get_by_label("Files sidebar").click();
        harness.run_steps(5);
        assert!(harness.state().settings.drawer_files);
        assert!(harness.state().drawer_open, "switching sides keeps it open");
        assert!(harness.query_by_label("Resize local and cloud sessions").is_none());
        harness.get_by_label("Link Cargo.toml to chat").click();
        harness.run_steps(5);
        assert!(harness.state().composer.draft.contains("Cargo.toml"));
        assert!(!harness.state().drawer_open);
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn short_sidebar_scrolls_as_one_list() {
        use egui_kittest::{Harness, kittest::Queryable};

        let harness = |height| {
            let mut harness = Harness::builder()
                .with_size(vec2(412.0, height))
                .with_accessibility_check(false)
                .allow_missing_glyphs()
                .build_eframe(|cc| NaronApp::with_demo(cc, crate::DemoOptions::from_hash("state=populated&open=drawer&effects=fast").unwrap()));
            harness.run_steps(20);
            harness
        };
        let tall = harness(915.0);
        assert!(!tall.state().drawer.scrolls);
        tall.get_by_label("Resize local and cloud sessions");

        let mut short = harness(360.0);
        assert!(short.state().drawer.scrolls);
        assert!(short.query_by_label("Resize local and cloud sessions").is_none(), "one scroll area has no panes to resize");
        let footer = short.get_by_label("Restart bridge").rect();
        assert!(footer.bottom() <= 360.0);
        assert!(short.get_by_label("Save").rect().top() > footer.top(), "the Cloud section starts below the fold");
        short.event(egui::Event::PointerMoved(pos2(150.0, 150.0)));
        short.event(egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -2000.0), phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown, modifiers: egui::Modifiers::NONE });
        short.run_steps(30);
        assert!(short.get_by_label("Save").rect().bottom() <= footer.top(), "scrolling reaches the Cloud section");
        assert_eq!(short.get_by_label("Restart bridge").rect(), footer, "the footer stays put");
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn rename_stays_in_view_when_the_keyboard_shortens_the_sidebar() {
        use egui_kittest::{Harness, kittest::Queryable};

        let mut harness = Harness::builder()
            .with_size(vec2(412.0, 500.0))
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_eframe(|cc| NaronApp::with_demo(cc, crate::DemoOptions::from_hash("state=populated&open=drawer&effects=fast").unwrap()));
        harness.run_steps(20);
        let last = harness.state().conn.sessions.iter().min_by(|a, b| a.updated_at.total_cmp(&b.updated_at)).unwrap().id.clone();
        harness.state_mut().rename_session_row(&last);
        harness.run_steps(5);
        harness.set_size(vec2(412.0, 300.0));
        harness.run_steps(30);
        assert!(harness.state().drawer.renaming());
        let field = harness.get_by_label("Cancel rename").rect();
        assert!(field.top() >= 0.0 && field.bottom() <= harness.get_by_label("Restart bridge").rect().top(), "{field:?}");
    }

    #[test]
    fn session_path_keeps_the_workspace_name() {
        let ctx = egui::Context::default();
        crate::fonts::install(&ctx, crate::settings::FontMode::Default);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let style = TextStyle::new(Family::Mono, Weight::W400, 11.0);
            let text = "/data/data/com.termux/files/home/projects/workspace";
            let width = style.galley(ui, "…/workspace", Color32::WHITE).size().x + 0.5;
            let path = fit_session_path(ui, style, text, Color32::WHITE, width);
            assert!(path.text().starts_with('…'));
            assert!(path.text().ends_with("workspace"));
            assert!(path.size().x <= width);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn helpers_match_the_web() {
        assert_eq!(mask_url("http://127.0.0.1:8787"), "http://•••••:8787");
        assert_eq!(mask_url("https://example.com/x"), "https://•••••");
        assert_eq!(session_initials("Fix SQLite lock"), "FS");
        assert_eq!(session_initials("  "), "?");
        assert_eq!(
            shorten_model_label("Sonnet (latest)", "claude-sonnet-5-5"),
            "Sonnet"
        );
        assert_eq!(
            shorten_model_label(
                "Mythos (latest, verified organizations only)",
                "claude-mythos-5-2"
            ),
            "claude-mythos-5-2"
        );
        assert_eq!(hsl(0.0, 1.0, 0.5), Color32::from_rgb(255, 0, 0));
        assert_eq!(hsl(400.0, 0.65, 0.38), hsl(40.0, 0.65, 0.38));
        assert_eq!(theme_name(ThemeMode::Dark.next()), "Black Hole");
    }
}
