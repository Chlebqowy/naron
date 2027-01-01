//! Naron: Naron's Rust-drawn Android UI (egui), replacing the WebView app screen by
//! screen (`PLAN-egui-android.md`). So far (A1): the backdrop, the top bar with the bridge
//! status chip and agent chip, the connection to the active bridge (Termux auto-start on this
//! phone), the sessions drawer, and the Bridges sheet (targets, tokens, pairing, Termux).
//!
//! Android: `EguiActivity` (GameActivity) loads `libnaron_egui.so` and calls [`android_main`].
//! Desktop: `cargo run` opens the same UI in a window (quick checks without a phone).

mod analytics;
mod analytics_ui;
mod attachments;
pub mod backdrop;
mod chat;
mod changes;
mod changes_ui;
pub mod chat_fold;
pub mod chat_select;
pub mod chat_subagents;
mod composer;
pub mod config_host;
pub mod connection;
mod consent;
mod crash;
mod demo;
mod diff_text;
mod direct_chat;
mod drawer;
mod filename_colors;
mod editor;
mod external_open;
mod forge;
mod git_chart;
pub mod fonts;
pub mod fx;
mod guide;
mod onboarding;
mod pairing;
pub mod icons;
mod images;
mod keep_running;
mod letter;
mod layout;
pub mod keyboard;
pub mod look;
mod markdown;
pub mod native_text_overlay;
mod news;
mod recap;
mod notify;
pub mod permissions;
pub mod planet;
pub mod platform;
mod programs;
mod popover;
mod revive;
pub mod settings;
mod session_flow;
mod continuation;
mod settings_ui;
mod skills;
mod snow;
mod snow_ui;
pub mod style;
#[cfg(feature = "premium-preview")]
mod premium;
mod tasks;
mod terminal;
pub mod text_field;
pub mod theme;
pub mod tos;
pub mod usage;
mod version;
mod car_profile;
pub mod voice;
mod widgets;
mod workspace;

use backdrop::{Agent, Backdrop};
use composer::{ComposerAction, ComposerProps, ComposerState};
use voice::panel::PanelAction;
use connection::{AgentAvailability, Connection, Status};
pub use demo::DemoOptions;
use egui::{Color32, CornerRadius, Rect, RichText, Stroke, pos2, vec2};
use naron_proto::{Backend, ClientEvent, ServerEvent, request};
use settings::{Settings, TargetKind};
use settings_ui::{SettingsLive, SettingsSheet, SettingsTab};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use style::{ButtonKind, Chip, Icon, Palette, alpha, button};

/// Full = decorations move (blobs drift); Fast = everything parked, repaint only on input or
/// while a colour transition runs; None = flat solid colours with no gradients or decorative motion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effects {
    Full,
    Fast,
    None,
}

/// The command that lets other apps run Termux commands (web `TERMUX_ALLOW_CMD`). Safe to run again:
/// it sets the line instead of adding another.
const TERMUX_ALLOW_CMD: &str = "mkdir -p ~/.termux && touch ~/.termux/termux.properties && { grep -q '^allow-external-apps' ~/.termux/termux.properties && sed -i 's/^allow-external-apps.*/allow-external-apps = true/' ~/.termux/termux.properties || echo 'allow-external-apps = true' >> ~/.termux/termux.properties; } && termux-reload-settings";

fn agent_of(b: Backend) -> Agent {
    match b {
        Backend::Agy => Agent::Agy,
        Backend::Claude => Agent::Claude,
        Backend::Codex => Agent::Codex,
        Backend::Kimi => Agent::Kimi,
        Backend::Local => Agent::Local,
    }
}

/// Short name on the agent chip (`agents.tsx` `short`).
fn agent_short(b: Backend) -> &'static str {
    match b {
        Backend::Agy => "agy",
        Backend::Claude => "Claude",
        Backend::Codex => "Codex",
        Backend::Kimi => "Kimi",
        Backend::Local => "Local",
    }
}

/// The next agent on the chip (web `nextAgent`): Local only on PC bridges.
fn next_agent(b: Backend, kind: TargetKind) -> Backend {
    let list: &[Backend] = if kind == TargetKind::Pc {
        &Backend::ALL
    } else {
        &Backend::ALL[..4]
    };
    let i = list.iter().position(|x| *x == b).map_or(0, |i| i + 1);
    list[i % list.len()]
}

/// Active main view tab (PLAN Z2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ViewTab {
    #[default]
    Chat,
    Files,
    Editor,
    Shell,
    Git,
}

/// A short message at the bottom (web `showToast`).
struct Toast {
    text: String,
    until: Instant,
}

pub struct NaronApp {
    #[allow(dead_code)]
    started: Instant,
    /// demo: fixed animation clock (seconds) for reproducible screenshots
    demo_clock: Option<f32>,
    settings: Settings,
    /// Where settings are saved; `None` = not persisted (screenshots, tests).
    store: Option<PathBuf>,
    #[cfg(feature = "premium-preview")]
    premium: premium::Preview,
    dirty_since: Option<Instant>,
    conn: Connection,
    direct_chat: direct_chat::DirectChatManager,
    active_tab: ViewTab,
    previous_tab: ViewTab,
    active_session: Option<String>,
    topbar_renaming: bool,
    topbar_rename_focus: bool,
    topbar_rename_draft: String,
    chat: chat::Chat,
    changes: changes::ChangesPanel,
    tasks: tasks::TasksPanel,
    composer: ComposerState,
    composer_panel_height: f32,
    composer_only_height: f32,
    permissions: permissions::PermissionState,
    shells: terminal::shell_tabs::ShellTabs,
    /// A file from another app, waiting for the phone bridge (`external_open.rs`).
    external_open: Option<platform::ExternalOpen>,
    agent_term: terminal::TerminalSession,
    show_agent_tui: bool,
    editor: editor::EditorState,
    git_chart: git_chart::GitChartState,
    git_forge: forge::glue::GitForge,
    pending_prompt: Option<(Backend, String)>,
    pending_prompt_req: Option<u64>,
    skill_request: Option<(u64, Instant)>,
    pending_cmd: Option<(u64, usize)>,
    drawer_open: bool,
    drawer: drawer::DrawerState,
    backdrop: Backdrop,
    sheet: Option<SettingsSheet>,
    /// One-time confirmation modal before switching into `auto` (bypass permissions) mode.
    auto_mode_prompt: Option<bool>,
    /// First-time setup on the screen (`onboarding.rs`).
    onboarding: Option<onboarding::Onboarding>,
    /// Terms waiting for the user's agreement, over whatever asked.
    tos_modal: Option<consent::PendingTos>,
    /// The API settings to save once its provider's terms are accepted.
    api_draft: Option<settings::DirectApiEntry>,
    /// The automatic Termux permission request happened in this run.
    termux_permission_asked: bool,
    settings_live: SettingsLive,
    termux_status_queried: bool,
    bridge_update_pushed: bool,
    last_termux_sync: Option<(settings::ThemeMode, Backend, bool, settings::CustomPalette)>,
    workspace: workspace::WorkspacePicker,
    analytics: analytics::UsageAnalytics,
    /// The open letter (`news.rs`).
    letter: Option<letter::LetterView>,
    /// The playing Codex Recap (`news.rs`).
    recap: Option<recap::RecapView>,
    toast: Option<Toast>,
    keyboard_hint_until: Option<Instant>,
    keys: keyboard::KeyState,
    voice: voice::Voice,
    /// Termux RUN_COMMAND permission, re-checked every few seconds while it matters.
    termux_permission: Option<(bool, Instant)>,
    usage_auto_refresh: usage::UsageAutoRefresh,
    /// Frame-to-frame intervals (seconds) for the fps log.
    frame_dts: VecDeque<f32>,
    last_frame: Option<Instant>,
    frames_since_log: u32,
}

/// The safe content area in points: the screen minus the host's insets (system bars, cutout,
/// soft keyboard; see `platform`). The backdrop still fills the whole screen. Not an
/// `egui::Margin`: its fields are `i8` and a keyboard inset is taller than 127 pt.
fn safe_area(ctx: &egui::Context, screen: Rect) -> Rect {
    let ppp = ctx.pixels_per_point();
    let [l, t, r, b] = platform::insets_px().map(|v| v / ppp);
    let left = (screen.left() + l).min(screen.right());
    let top = (screen.top() + t).min(screen.bottom());
    let right = (screen.right() - r).max(left);
    let keyboard = platform::ime_bottom_px() / ppp;
    let keyboard = if keyboard < screen.height() { keyboard } else { 0.0 };
    let bottom = (screen.bottom() - b.max(keyboard)).max(top);
    Rect::from_min_max(pos2(left, top), pos2(right, bottom))
}

/// Maximum height for the approval/question card so the composer always fits below it
/// and the chat transcript keeps room above it whenever the viewport allows.
pub fn permission_max_height(body_h: f32, composer_h: f32) -> f32 {
    let overhead = 10.0; // 4pt top space + 6pt gap below the card
    let avail = (body_h - composer_h - overhead).max(0.0);
    let min_chat = (body_h * 0.25).clamp(72.0, 160.0);
    let with_chat = (avail - min_chat).max(0.0);
    with_chat.max(160.0_f32.min(avail))
}

impl NaronApp {
    /// The app with the user's saved settings.
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let store = platform::data_dir();
        let mut settings = store.as_deref().map(Settings::load).unwrap_or_default();
        // Android has the last word: an update can change the default icon.
        if let Some(icon) = settings::LauncherIcon::from_id(&platform::launcher_icon()) {
            settings.launcher_icon = icon;
        }
        let mut app = Self::with_settings(cc, settings, store);
        app.resume_setup();
        app
    }

    /// The app with given settings, saved to `store` when it changes (`None`: never saved).
    pub fn with_settings(cc: &eframe::CreationContext<'_>, settings: Settings, store: Option<PathBuf>) -> Self {
        platform::attach(&cc.egui_ctx);
        style::install_fonts(&cc.egui_ctx);
        keyboard::set_shortcuts(&settings.shortcuts);
        notify::set_enabled(settings.notifications_enabled);
        let mut backdrop = Backdrop::new(agent_of(settings.agent), settings.active().link());
        backdrop.set_theme(settings.theme, &settings.custom_palette, true);
        backdrop.set_accent_preset(settings.look.accent, true);
        backdrop.set_follow_agent(settings.follow_agent, true);
        let direct_chat = direct_chat::DirectChatManager::load(store.clone());
        let mut composer = ComposerState::default();
        for b in Backend::ALL {
            if let Some(m) = settings.agents.default_model(b) {
                composer.set_model_pref(b, m);
            }
        }
        let initial_model = composer.selected_model(settings.agent, None).to_owned();
        composer.effort_pref = settings.agents.effective_effort(&initial_model).to_owned();
        let initial_fallback = composer.mode_pref.clone();
        composer.mode_pref = settings.agents.effective_mode(settings.agent, &initial_fallback).to_owned();
        let mut conn = Connection::default();
        if settings.no_bridge {
            conn.hold();
        }
        Self {
            started: Instant::now(),
            demo_clock: None,
            settings,
            #[cfg(feature = "premium-preview")]
            premium: premium::Preview::load(store.as_deref()),
            store,
            dirty_since: None,
            conn,
            direct_chat,
            active_tab: ViewTab::Chat,
            previous_tab: ViewTab::Chat,
            active_session: None,
            topbar_renaming: false,
            topbar_rename_focus: false,
            topbar_rename_draft: String::new(),
            chat: chat::Chat::default(),
            changes: changes::ChangesPanel::default(),
            tasks: tasks::TasksPanel::default(),
            composer,
            composer_panel_height: 144.0,
            composer_only_height: 144.0,
            permissions: permissions::PermissionState::default(),
            shells: terminal::shell_tabs::ShellTabs::new(),
            external_open: None,
            agent_term: terminal::TerminalSession::new(),
            show_agent_tui: false,
            editor: editor::EditorState::default(),
            git_chart: git_chart::GitChartState::default(),
            git_forge: Default::default(),
            pending_prompt: None,
            pending_prompt_req: None,
            skill_request: None,
            pending_cmd: None,
            drawer_open: false,
            drawer: drawer::DrawerState::default(),
            backdrop,
            sheet: None,
            auto_mode_prompt: None,
            onboarding: None,
            tos_modal: None,
            api_draft: None,
            termux_permission_asked: false,
            settings_live: SettingsLive::default(),
            termux_status_queried: false,
            bridge_update_pushed: false,
            last_termux_sync: None,
            workspace: workspace::WorkspacePicker::default(),
            analytics: analytics::UsageAnalytics::default(),
            letter: None,
            recap: None,
            toast: None,
            keyboard_hint_until: None,
            keys: Default::default(),
            voice: Default::default(),
            termux_permission: None,
            usage_auto_refresh: usage::UsageAutoRefresh::default(),
            frame_dts: VecDeque::new(),
            last_frame: None,
            frames_since_log: 0,
        }
    }

    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        let ctx = egui::Context::default();
        Self::with_settings(&eframe::CreationContext::_new_kittest(ctx), Settings::default(), None)
    }

    /// Animation clock in seconds (fixed in demo mode with `--time`).
    #[allow(dead_code)]
    fn clock(&self) -> f32 {
        self.demo_clock.unwrap_or_else(|| self.started.elapsed().as_secs_f32())
    }

    pub(crate) fn find_session(&self, id: &str) -> Option<naron_proto::SessionMeta> {
        if direct_chat::is_direct_session(id) {
            self.direct_chat.find_meta(id)
        } else {
            self.conn.sessions.iter().find(|s| s.id == id).cloned()
        }
    }

    /// The user's effects, with decorative loops parked on a phone that has animations off.
    fn effects(&self) -> Effects {
        match self.settings.effects() {
            Effects::Full if platform::reduced_motion() => Effects::Fast,
            effects => effects,
        }
    }

    fn mark_dirty(&mut self) {
        self.dirty_since.get_or_insert_with(Instant::now);
    }

    /// Saves settings ~0.4 s after the last change (text fields change on every key).
    fn save_if_due(&mut self, ctx: &egui::Context, force: bool) {
        let Some(since) = self.dirty_since else { return };
        let wait = Duration::from_millis(400);
        if force || since.elapsed() >= wait {
            self.save_now();
        } else {
            ctx.request_repaint_after(wait - since.elapsed());
        }
    }

    /// Writes the settings to disk now.
    fn save_now(&mut self) {
        self.dirty_since = None;
        if let Some(dir) = &self.store
            && let Err(e) = self.settings.save(dir)
        {
            log::warn!("saving settings: {e}");
        }
        if platform::take_key_store_failure() {
            self.toast("This phone couldn't encrypt your API key, so it wasn't saved");
        }
    }

    fn toast(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            until: Instant::now() + Duration::from_millis(2600),
        });
    }

    fn close_editor(&mut self) {
        if self.editor.protected() {
            self.toast("Save or use > discard before closing");
            return;
        }
        self.editor.close_file();
        platform::hide_keyboard();
        self.active_tab = self.previous_tab;
    }

    fn termux_permission(&mut self) -> bool {
        match self.termux_permission {
            Some((ok, at)) if at.elapsed() < Duration::from_secs(3) => ok,
            _ => {
                let ok = platform::has_termux_permission();
                self.termux_permission = Some((ok, Instant::now()));
                ok
            }
        }
    }

    /// Records the frame interval; returns it (seconds) for the springs.
    fn note_frame(&mut self) -> f32 {
        if self.demo_clock.is_some() {
            return 0.1; // demo
        }
        let now = Instant::now();
        let dt = self.last_frame.map(|p| (now - p).as_secs_f32()).unwrap_or(0.0);
        if self.last_frame.is_some() {
            self.frame_dts.push_back(dt);
            while self.frame_dts.len() > 120 {
                self.frame_dts.pop_front();
            }
            // fps log for measurements (`adb logcat -s naron-egui`), about every 2 s when animating
            self.frames_since_log += 1;
            if self.frames_since_log >= 120 {
                self.frames_since_log = 0;
                let (fps, worst) = self.frame_stats();
                log::info!("fps {fps:.1} worst {worst:.1} ms effects {:?}", self.effects());
            }
        }
        self.last_frame = Some(now);
        dt
    }

    /// (average fps, worst frame in ms) over the last ~120 frames.
    fn frame_stats(&self) -> (f32, f32) {
        if self.frame_dts.is_empty() {
            return (0.0, 0.0);
        }
        let sum: f32 = self.frame_dts.iter().sum();
        let worst = self.frame_dts.iter().copied().fold(0.0, f32::max);
        (self.frame_dts.len() as f32 / sum, worst * 1000.0)
    }

}

impl eframe::App for NaronApp {
    fn raw_input_hook(&mut self, ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.handle_keys(ctx, raw);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let dt = self.note_frame();
        if platform::take_keyboard_connected() {
            self.keyboard_hint_until = Some(Instant::now() + Duration::from_secs(8));
        }

        self.track_setup();
        // Only once this phone's Termux is in use, not for a computer or an API key.
        if !self.termux_permission_asked && !self.conn.held() && self.settings.active().is_this_phone() {
            self.termux_permission_asked = true;
            platform::request_termux_permission(true);
        }
        // Connection: events in, and (re)connect unless the user is editing targets.
        if self.sheet.is_none() {
            let previous_origin = self.conn.origin;
            self.conn.ensure(self.settings.active(), &ctx);
            if self.conn.origin != previous_origin {
                self.shells.disconnect();
                self.agent_term.disconnect();
            }
        }
        let mut events = self.conn.poll(&ctx);
        for event in &events {
            if let ClientEvent::Event { event: ServerEvent::QueueEditResult { error: Some(message) }, .. } = event {
                self.toast(message);
            }
        }
        events.extend(self.direct_chat.poll());
        if self.onboarding.is_none() {
            // What other apps asked for waits until setup is closed.
            self.poll_external_open(&ctx);
        }
        self.handle_session_result();
        self.ingest_skills(&events, &ctx);
        self.ingest_completions(&events);
        self.ingest_tasks(&events, &ctx);
        self.ingest_speech(&events);
        self.ingest_usage_analytics(&events, &ctx);
        self.handle_composer_events(&events);
        self.flow_ingest(&events);
        self.handle_editor_events(&events);
        let git_out = self.git_chart.ingest(&events);
        if let Some(msg) = git_out.toast {
            self.toast(msg);
        }
        if git_out.refresh {
            self.refresh_git_chart();
        }
        if let Some(d) = git_out.diff {
            self.open_commit_diff(&d.full_path, &d.old_label, &d.new_label, &d.old_content, &d.new_content);
        }
        self.forge_tick(&events, &ctx);
        self.ingest_settings(&events);
        self.drawer_ingest(&events);
        self.poll_images(&events, &ctx);
        self.flow_mark_viewed();
        if let Some(created) = self.workspace.ingest(&events) {
            self.toast("Created folder");
            self.browse_workspace(Some(&created));
        }
        let selected = self.active_session.as_ref().and_then(|id| self.find_session(id));
        if selected.is_none() {
            self.active_session = None;
        }
        let direct_history = selected
            .as_ref()
            .filter(|s| direct_chat::is_direct_session(&s.id))
            .and_then(|s| self.direct_chat.history_for(&s.id));
        self.chat.sync(&self.conn, selected.as_ref(), direct_history, &events, &ctx);

        // Apply the user's quick UI scale before measuring layout/safe area.
        let target_zoom = self.settings.look.ui_scale.factor();
        if (ctx.zoom_factor() - target_zoom).abs() > 1e-3 {
            ctx.set_zoom_factor(target_zoom);
        }
        // Install Fx early so gradient helpers know whether Effects::None is active.
        fx::Fx::install(&ctx, self.effects(), self.demo_clock.map(f64::from));
        self.voice_tick(&ctx);

        // Colours follow the theme, agent and target (theme switches snap; Fast/None snap all).
        let snap = self.effects() != Effects::Full;
        self.backdrop.set_theme(self.settings.theme, &self.settings.custom_palette, true);
        self.backdrop.set_accent_preset(self.settings.look.accent, snap);
        self.backdrop.set(agent_of(self.settings.agent), self.settings.active().link(), snap);
        if self.backdrop.follow_agent() != self.settings.follow_agent {
            self.backdrop.set_follow_agent(self.settings.follow_agent, snap);
        }
        let moving = self.backdrop.step(dt);
        let screen = ctx.content_rect();
        let mut pal = Palette::resolve(self.settings.theme, &self.settings.custom_palette, |i| self.backdrop.token(i));
        pal.apply_look(&self.settings.look);
        #[cfg(feature = "premium-preview")]
        if !self.chat.is_streaming()
            && let Some(outcome) = self.premium.poll(self.active_session.as_deref(), self.chat.last_reply(), &ctx)
        {
            self.toast(outcome);
        }
        #[cfg(feature = "premium-preview")]
        if !self.premium.closed {
            self.premium.show(ui, safe_area(&ctx, screen));
            text_field::end_frame(&ctx);
            return;
        }
        let safe = safe_area(&ctx, screen);
        // `@media (min-width: 900px)` in web styles.css: permanent side-by-side drawer.
        let docked = screen.width() >= 900.0;
        if docked && self.drawer_open {
            self.drawer_open = false;
        }
        self.backdrop.paint_with_style(
            &ctx,
            &ctx.layer_painter(egui::LayerId::background()),
            screen,
            self.settings.look.sky,
            self.effects(),
            pal.bg_base,
        );
        let snow_clip = if cfg!(target_os = "android") {
            let x = self.drawer_visible_right(&ctx, screen, safe, docked);
            Rect::from_min_max(pos2(x, screen.top()), screen.max)
        } else {
            screen
        };
        self.snow_background(&ctx, screen, snow_clip);
        if moving || self.effects() == Effects::Full {
            ctx.request_repaint();
        }
        // Drain the hidden PTY as well so output stays bounded by its scrollback.
        self.shells.poll(&pal);
        if let Some(path) = self.shells.take_open_file() {
            platform::hide_keyboard();
            self.open_editor_tab(&path, editor::EditorMode::Visual);
            ctx.request_repaint();
        }
        if self.active_tab != ViewTab::Shell || !self.show_agent_tui || self.settings.agent == Backend::Local {
            self.agent_term.poll(&pal);
        }
        style::apply_visuals(&ctx, &pal, self.settings.theme.is_light());
        fonts::set_mode(&ctx, self.settings.font);
        if self.conn.status() == Status::Connected {
            if !self.conn.is_demo() {
                let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() * 1000.0;
                let decision = self.usage_auto_refresh.poll(
                    true,
                    self.settings.agent,
                    self.conn.limits_for(self.settings.agent),
                    self.chat.is_streaming(),
                    Instant::now(),
                    now_ms,
                );
                if decision.send_now {
                    self.conn.send(self.usage_refresh_request());
                }
                if let Some(after) = decision.next_check_after {
                    ctx.request_repaint_after(after);
                }
            }
            if !self.termux_status_queried {
                self.termux_status_queried = true;
                self.conn.send(request::termux_appearance_status());
            }
            // Auto-update the local Termux bridge when the APK bundles a newer bridge build tag.
            if !self.bridge_update_pushed
                && self.settings.active().is_this_phone()
                && !self.conn.is_demo()
                && let Some(app_tag) = platform::app_build_tag()
                && let Some(v) = self.settings_live.version_info.as_ref()
                && v.get("bridgeBuildTag").and_then(|t| t.as_str()).unwrap_or("") != app_tag
                && let Some(json) = platform::bundled_bridge_json()
                && let Ok(files) = serde_json::from_str::<serde_json::Value>(&json)
                && files.as_object().is_some_and(|m| !m.is_empty())
            {
                self.bridge_update_pushed = true;
                self.conn.send(serde_json::json!({
                    "type": "bridge:update_files",
                    "files": files,
                    "buildTag": app_tag,
                }));
                self.toast("Updating Termux bridge…");
            }
            if self.settings_live.termux_applied && !self.settings_live.termux_busy && !self.settings_live.termux_sync_paused {
                let cur = (
                    self.settings.theme,
                    self.settings.agent,
                    self.settings.follow_agent,
                    self.settings.custom_palette.clone(),
                );
                if self.last_termux_sync.as_ref() != Some(&cur) {
                    self.last_termux_sync = Some(cur);
                    self.send_termux_appearance(true);
                }
            }
        } else {
            self.termux_status_queried = false;
            self.last_termux_sync = None;
            self.usage_auto_refresh.reset();
        }
        // Back dismisses the topmost overlay or keyboard first, else leaves the app (PLAN E2).
        let (browser_back, escape) = ctx.input(|i| (i.key_pressed(egui::Key::BrowserBack), i.key_pressed(egui::Key::Escape)));
        if browser_back || escape {
            if self.recap.is_some() {
                self.close_recap();
            } else if self.letter.take().is_some() {
                // The letter lies over everything.
            } else if self.topbar_renaming {
                self.topbar_renaming = false;
                self.topbar_rename_focus = false;
            } else if self.voice.dictation.is_some() {
                self.end_dictation(&ctx, None);
            } else if self.composer.has_popup() {
                self.composer.close_popups();
            } else if self.analytics.open {
                self.analytics.open = false;
            } else if self.changes.open {
                self.changes.open = false;
            } else if self.tasks.open {
                self.tasks.open = false;
            } else if self.voice.speech.open {
                self.voice.speech.open = false;
            } else if self.workspace.open {
                self.workspace.close();
            } else if self.auto_mode_prompt.take().is_some() {
                // Dismiss the one-time auto mode safety warning.
            } else if self.close_tos_modal() {
                // The TOS modal over Settings closes before the sheet.
            } else if self.close_restore_menu() {
                // The menu over Settings closes before the sheet.
            } else if self.sheet.is_some() {
                self.close_sheet(&ctx);
            } else if self.onboarding.is_some() {
                if !platform::hide_keyboard() && !self.setup_back() && browser_back {
                    platform::move_task_to_back();
                }
            } else if !docked && self.drawer_open {
                if !self.drawer.cancel_rename() {
                    self.dismiss_drawer();
                }
            } else if docked && self.drawer.cancel_rename() {
                // Cancelled inline rename inside the docked drawer.
            } else if self.active_tab == ViewTab::Editor && self.editor.open_path.is_some() {
                self.close_editor();
            } else if let Some(terminal) = self.suggesting() {
                terminal.close_suggestions();
            } else if self.active_tab != ViewTab::Chat {
                self.active_tab = ViewTab::Chat;
            } else if !platform::hide_keyboard() && browser_back {
                platform::move_task_to_back();
            }
        }

        let inset_l = (safe.left() - screen.left()).max(0.0);
        let drawer_w = if docked { (drawer::DRAWER_W + inset_l).min(screen.width() * 0.38) } else { 0.0 };
        let drawer_rect = Rect::from_min_size(screen.min, vec2(drawer_w, screen.height()));
        let main_screen = Rect::from_min_max(pos2(screen.left() + drawer_w, screen.top()), screen.max);
        let main_safe = Rect::from_min_max(pos2(safe.left().max(main_screen.left()), safe.top()), safe.max);

        let setup = self.onboarding.is_some();
        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            if setup {
                self.setup_screen(ui, safe, &pal);
                return;
            }
            if docked {
                self.docked_drawer(ui, drawer_rect, safe, screen, &pal);
            }
            let compact = layout::is_compact(ui.ctx());
            let bar = self.top_bar(ui, main_screen, main_safe, &pal, docked);
            let bottom_pad = if compact { 4.0 } else { 12.0 };
            // Only the Chat composer + AI disclaimer gets ground clearance for snow; on Android,
            // when a gesture bar or 3-button nav bar is present, snow occupies that inset instead.
            let nav_bottom = platform::insets_px()[3] / ctx.pixels_per_point();
            let chat_snow_pad = if self.settings.snow && !(cfg!(target_os = "android") && nav_bottom > 0.0) {
                snow::GROUND_H
            } else {
                0.0
            };
            let body = if self.active_tab == ViewTab::Chat {
                let bottom = main_safe.bottom().min(main_screen.bottom() - (bottom_pad + chat_snow_pad));
                Rect::from_min_max(pos2(main_safe.left(), bar.bottom()), pos2(main_safe.right(), bottom))
            } else {
                let bottom = main_safe.bottom().min(main_screen.bottom() - bottom_pad);
                let top_pad = if compact { 4.0 } else { 8.0 };
                Rect::from_min_max(pos2(main_safe.left() + 12.0, bar.bottom() + top_pad), pos2(main_safe.right() - 12.0, bottom))
            };
            if body.is_positive() {
                ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                    ui.set_clip_rect(ui.clip_rect().intersect(body));
                    self.body(ui, &pal, docked);
                });
            }
        });
        if self.sheet.is_some() {
            self.settings_sheet(&ctx, screen, safe, &pal);
        } else if !setup
            && !self.workspace_modal(&ctx, main_screen, main_safe, &pal)
            && !self.analytics_modal(&ctx, main_screen, main_safe, &pal)
            && !self.changes_modal(&ctx, main_screen, main_safe, &pal)
            && !self.tasks_modal(&ctx, main_screen, main_safe, &pal)
            && !self.speech_modal(&ctx, main_screen, main_safe, &pal)
            && !docked
        {
            self.sessions_drawer(&ctx, screen, safe, &pal);
        }
        self.tos_modal(&ctx, safe, &pal);
        self.auto_mode_modal(&ctx, safe, &pal);
        self.snow_modal(&ctx, safe, &pal);
        #[cfg(feature = "premium-preview")]
        self.premium.overlay(&ctx);
        self.letter_overlay(&ctx, screen, safe, &pal);
        self.recap_overlay(&ctx, screen, safe);
        self.paint_toast(&ctx, safe, &pal);
        self.paint_keyboard_hint(&ctx, safe, &pal);
        text_field::end_frame(&ctx);
        self.save_if_due(&ctx, false);
    }
}

impl NaronApp {
    /// The top bar (`.topbar`): `fx::topbar` glass/ribbons/edge, menu button, Naron mark,
    /// title + pencil inline rename + status/agent chips, and right-aligned `.segmented-compact`.
    fn top_bar(&mut self, ui: &mut egui::Ui, screen: Rect, safe: Rect, pal: &Palette, docked: bool) -> Rect {
        let compact = layout::is_compact(ui.ctx());
        let scale = platform::font_scale().max(1.0);
        let height = if compact {
            (42.0 * scale).min(58.0)
        } else {
            (56.0 * scale).min(78.0)
        };
        let bar = Rect::from_min_max(screen.min, pos2(screen.right(), safe.top() + height));
        let painter = ui.painter().clone();
        let fx_clock = fx::Fx::of(ui.ctx());
        let fx_tokens = fx::Tokens::resolve(self.settings.theme, pal, None);
        let env = fx::Env {
            t: &fx_tokens,
            frost: self.backdrop.frost(),
            busy: self.chat.is_streaming(),
            launching: false,
            fx: fx_clock,
        };
        fx::topbar(&painter, bar, &env);

        let inner = Rect::from_min_max(
            pos2(safe.left() + 8.0, safe.top() + 2.0),
            pos2(safe.right() - 8.0, bar.bottom() - if compact { 2.0 } else { 4.0 }),
        );
        // Web breakpoints: @media (max-width: 520px) hides tab labels, (max-width: 380px) hides mark, (max-width: 440px) shrinks mark to 24px.
        let wide = safe.width() >= 520.0;
        // A narrow single-row bar gives the mark's and status chip's room to the title.
        let narrow_row = compact && !wide;
        let show_mark = safe.width() >= 380.0 && !narrow_row;
        let mark_size = if compact {
            22.0
        } else if safe.width() <= 440.0 {
            24.0
        } else {
            28.0
        };

        // Right-aligned `.segmented.segmented-compact` (Chat · Files · Editor · Shell · Git)
        let tabs: [(ViewTab, Icon, &str, &str); 5] = [
            (ViewTab::Chat, Icon::Chat, "Chat", "Chat conversation"),
            (ViewTab::Files, Icon::Folder, "Files", "File Manager"),
            (ViewTab::Editor, Icon::Code, "Editor", "File editor"),
            (ViewTab::Shell, Icon::Shell, "Shell", "Native interactive shell"),
            (ViewTab::Git, Icon::Branch, "Git", "Git commit graph"),
        ];
        let seg_h = if compact { 32.0 } else { 38.0 };
        let seg_pad = 2.0;
        let seg_gap = 1.0;
        let btn_h = seg_h - seg_pad * 2.0;
        let btn_widths: [f32; 5] = if wide { [64.0, 62.0, 70.0, 62.0, 52.0] } else { [32.0, 32.0, 32.0, 32.0, 32.0] };
        let seg_w: f32 = seg_pad * 2.0 + btn_widths.iter().sum::<f32>() + seg_gap * 4.0;
        let seg_rect = Rect::from_min_size(pos2(inner.right() - seg_w, inner.center().y - seg_h / 2.0), vec2(seg_w, seg_h));

        let p = ui.painter();
        p.rect(seg_rect, 12.0, pal.surface, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        let mut sx = seg_rect.left() + seg_pad;
        let rects = btn_widths.map(|width| {
            let rect = Rect::from_min_size(pos2(sx, seg_rect.top() + seg_pad), vec2(width, btn_h));
            sx += width + seg_gap;
            rect
        });
        let buttons = std::array::from_fn::<_, 5, _>(|index| {
            ui.interact(
                rects[index],
                egui::Id::unique(("topbar-tab", index)),
                egui::Sense::click(),
            )
        });
        if let Some(index) = buttons.iter().position(egui::Response::clicked) {
            let tab = tabs[index].0;
            if self.active_tab != tab {
                self.editor.cancel_trash_confirmation();
                self.previous_tab = self.active_tab;
                self.active_tab = tab;
                platform::hide_keyboard();
            }
        }
        let active_index = tabs
            .iter()
            .position(|(tab, ..)| *tab == self.active_tab)
            .unwrap_or(0);
        let active_rect = rects[active_index];
        // Animate the selector inside the fixed track. The page itself keeps its safe-area layout.
        let selector = egui::Id::unique("topbar-tab-selector");
        let left = fx::tween(
            ui.ctx(),
            selector.with("left"),
            active_rect.left() - seg_rect.left(),
            0.16,
            fx::Ease::STANDARD,
        );
        let width = fx::tween(
            ui.ctx(),
            selector.with("width"),
            active_rect.width(),
            0.16,
            fx::Ease::STANDARD,
        );
        let slide = if fx_clock.full() {
            Rect::from_min_size(
                pos2(seg_rect.left() + left, active_rect.top()),
                vec2(width, btn_h),
            )
        } else {
            active_rect
        };

        for ((brect, resp), (tab, ..)) in rects.into_iter().zip(&buttons).zip(tabs) {
            if self.active_tab != tab && resp.hovered() {
                ui.painter().rect_filled(brect, 10.0, pal.surface_hover);
            }
        }
        theme::gradient_rect(ui.painter(), slide, 10.0, &pal.fill_grad);
        for (((tab, icon, label, tip), brect), resp) in tabs.into_iter().zip(rects).zip(buttons) {
            let active = self.active_tab == tab;
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, active, label));
            let filled = slide.contains(brect.center());
            let fg = if filled { pal.on_fill } else if resp.hovered() { pal.text } else { pal.text_secondary };
            if wide {
                let g = fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W600, theme::TEXT_XS).galley(ui, label, fg);
                let total = 14.0 + 4.0 + g.size().x;
                let lx = brect.center().x - total / 2.0;
                style::paint_icon(ui.painter(), icon, pos2(lx + 7.0, brect.center().y), 14.0, fg);
                ui.painter().galley(pos2(lx + 18.0, brect.center().y - g.size().y / 2.0), g, fg);
            } else {
                style::paint_icon(ui.painter(), icon, brect.center(), 14.0, fg);
            }
            // .seg-dot when Editor has unsaved changes
            if tab == ViewTab::Editor && self.editor.is_dirty() {
                let dot_c = pos2(brect.right() - 5.0, brect.top() + 5.0);
                ui.painter().circle_filled(dot_c, 3.0, if active { pal.on_fill } else { pal.agent[0] });
            }
            resp.on_hover_text(tip);
        }

        // Left side: menu button + Naron mark + strictly bounded title/chips column (zero overlap with seg_rect)
        let left_rect = Rect::from_min_max(inner.min, pos2((seg_rect.left() - 8.0).max(inner.left() + 44.0), inner.bottom()));
        let mut commit_rename: Option<(String, String)> = None;
        ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
            ui.set_clip_rect(left_rect);
            ui.spacing_mut().item_spacing = vec2(6.0, 2.0);
            if !docked {
                let menu_size = if compact { vec2(32.0, 32.0) } else { vec2(36.0, 40.0) };
                let (r, resp) = ui.allocate_exact_size(menu_size, egui::Sense::click());
                if resp.is_pointer_button_down_on() || resp.hovered() {
                    ui.painter().rect_filled(r, 8.0, pal.surface_raised);
                }
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Open navigation"));
                style::paint_icon(ui.painter(), Icon::Menu, r.center(), 18.0, pal.text_secondary);
                if resp.on_hover_text("Open navigation").clicked() {
                    self.drawer_open = true;
                }
            }
            if show_mark && (!self.topbar_renaming || wide) {
                let (r, _) = ui.allocate_exact_size(vec2(mark_size, mark_size), egui::Sense::hover());
                style::paint_naron_mark(ui.painter(), r.center(), mark_size, pal);
            }
            let col_w = (left_rect.right() - ui.cursor().left()).max(40.0);
            let active_meta = self.active_session.as_ref().and_then(|id| self.find_session(id));
            if active_meta.is_none() {
                self.topbar_renaming = false;
                self.topbar_rename_focus = false;
            }
            let show_native_rename =
                (docked || !self.drawer_open) && self.sheet.is_none() && !self.workspace.open && !self.changes.open && !self.tasks.open && !self.voice.speech.open && !self.analytics.open && self.letter.is_none() && self.recap.is_none() && !self.composer.has_popup();
            let col_layout = if compact {
                egui::Layout::left_to_right(egui::Align::Center)
            } else {
                egui::Layout::top_down(egui::Align::LEFT)
            };
            ui.allocate_ui_with_layout(vec2(col_w, left_rect.height()), col_layout, |ui| {
                ui.set_clip_rect(Rect::from_min_size(ui.cursor().min, vec2(col_w, left_rect.height())));
                ui.spacing_mut().item_spacing = if compact { vec2(6.0, 0.0) } else { vec2(4.0, 3.0) };

                // Row 1 (or single inline row when compact): `.topbar-title-row` or `.topbar-rename-form`
                if self.topbar_renaming
                    && let Some(meta) = &active_meta
                {
                    let mut save = false;
                    let mut cancel = false;
                    let input_h = (22.0 * platform::font_scale().max(1.0)).min(30.0);
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let field_w = (col_w - 56.0).clamp(48.0, 240.0);
                        let focus = show_native_rename && std::mem::take(&mut self.topbar_rename_focus);
                        let opts = text_field::TextFieldOptions {
                            hint: "Session title",
                            kind: text_field::FieldKind::Text,
                            font_size: fonts::web_size(theme::TEXT_SM),
                            text_colour: pal.text,
                            hint_colour: pal.text_muted,
                            accent: pal.agent[1],
                            request_focus: focus,
                            ..Default::default()
                        };
                        let submitted = ui
                            .allocate_ui_with_layout(vec2(field_w, input_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                style::field_box(ui, true, pal, |ui| {
                                    if show_native_rename {
                                        text_field::text_field(ui, "topbar-rename", &mut self.topbar_rename_draft, &opts).submitted
                                    } else {
                                        let g = fonts::TextStyle::web(fonts::Family::Display, fonts::Weight::W600, theme::TEXT_SM)
                                            .galley_ellipsized(ui, &self.topbar_rename_draft, pal.text, (field_w - 12.0).max(16.0));
                                        let (r, _) = ui.allocate_exact_size(vec2((field_w - 12.0).max(16.0), input_h - 4.0), egui::Sense::hover());
                                        ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, pal.text);
                                        false
                                    }
                                })
                            })
                            .inner;
                        if submitted {
                            save = true;
                        }
                        let (sr, sresp) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::click());
                        sresp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Save session name"));
                        theme::gradient_rect(ui.painter(), sr, 6.0, &pal.fill_grad);
                        style::paint_icon(ui.painter(), Icon::Check, sr.center(), 13.0, pal.on_fill);
                        if sresp.on_hover_text("Save").clicked() {
                            save = true;
                        }
                        let (cr, cresp) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::click());
                        cresp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Cancel rename"));
                        let cbg = if cresp.hovered() || cresp.is_pointer_button_down_on() { pal.surface_hover } else { pal.surface_raised };
                        ui.painter().rect(cr, 6.0, cbg, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
                        style::paint_icon(ui.painter(), Icon::Close, cr.center(), 13.0, if cresp.hovered() { pal.text } else { pal.text_secondary });
                        if cresp.on_hover_text("Cancel").clicked() {
                            cancel = true;
                        }
                    });
                    if save {
                        let next = self.topbar_rename_draft.split_whitespace().collect::<Vec<_>>().join(" ");
                        if !next.is_empty() {
                            commit_rename = Some((meta.id.clone(), next));
                        }
                        self.topbar_renaming = false;
                        self.topbar_rename_focus = false;
                    } else if cancel {
                        self.topbar_renaming = false;
                        self.topbar_rename_focus = false;
                    }
                } else if compact {
                    // Single-line compact topbar: title + pencil + status chip + agent chip.
                    let title = active_meta.as_ref().map_or("New session", drawer::session_title);
                    let has_session = active_meta.is_some();
                    let agent_label = agent_short(self.settings.agent);
                    let ag_w = fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W600, theme::TEXT_XS)
                        .galley(ui, agent_label, pal.ink)
                        .size()
                        .x
                        + 28.0;
                    let compact_status = col_w < 380.0;
                    let show_status = !narrow_row || self.conn.status() != Status::Connected;
                    let status_reserve = if !show_status { 0.0 } else if compact_status { 86.0 } else { 148.0 };
                    let pencil_w = if has_session { 26.0 } else { 0.0 };
                    let title_w = (col_w - pencil_w - status_reserve - ag_w - 18.0).clamp(48.0, col_w);

                    let title_g = fonts::TextStyle::web(fonts::Family::Display, fonts::Weight::W700, theme::TEXT_MD)
                        .tracking(-0.01)
                        .galley_ellipsized(ui, title, pal.text, title_w);
                    let draw_w = title_g.size().x.min(title_w);
                    let (trect, tresp) = ui.allocate_exact_size(vec2(draw_w, title_g.size().y.max(22.0)), if has_session { egui::Sense::click() } else { egui::Sense::hover() });
                    ui.painter().with_clip_rect(trect).galley(pos2(trect.left(), trect.center().y - title_g.size().y / 2.0), title_g, pal.text);
                    let mut start_rename = has_session && tresp.clicked();
                    if has_session {
                        let (pr, presp) = ui.allocate_exact_size(vec2(22.0, 22.0), egui::Sense::click());
                        presp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Rename session"));
                        let active_btn = presp.hovered() || presp.is_pointer_button_down_on();
                        if active_btn {
                            ui.painter().rect(pr, 6.0, pal.surface_raised, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
                        }
                        let icon_fg = if active_btn { pal.text } else { alpha(pal.text_secondary, 0.82) };
                        style::paint_icon(ui.painter(), Icon::Pencil, pr.center(), 13.0, icon_fg);
                        if presp.on_hover_text("Rename session").clicked() {
                            start_rename = true;
                        }
                    }
                    if start_rename {
                        self.topbar_rename_draft = title.to_owned();
                        self.topbar_renaming = true;
                        self.topbar_rename_focus = true;
                    }
                    let rem_w = (left_rect.right() - ui.cursor().left()).max(0.0);
                    let status_max = (rem_w - ag_w - 6.0).clamp(48.0, 160.0);
                    if show_status && rem_w > ag_w + 54.0 {
                        self.status_chip(ui, pal, compact_status, status_max);
                    }
                    let rem_after_status = (left_rect.right() - ui.cursor().left()).max(0.0);
                    if rem_after_status >= 40.0 {
                        self.agent_chip(ui, pal, ag_w.min(rem_after_status));
                    }
                } else {
                    let title = active_meta.as_ref().map_or("New session", drawer::session_title);
                    let has_session = active_meta.is_some();
                    let title_w = if has_session { (col_w - 28.0).max(32.0) } else { col_w };
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        let title_g = fonts::TextStyle::web(fonts::Family::Display, fonts::Weight::W700, theme::TEXT_MD)
                            .tracking(-0.01)
                            .galley_ellipsized(ui, title, pal.text, title_w);
                        let draw_w = title_g.size().x.min(title_w);
                        let (trect, tresp) = ui.allocate_exact_size(vec2(draw_w, title_g.size().y.max(24.0)), if has_session { egui::Sense::click() } else { egui::Sense::hover() });
                        ui.painter().with_clip_rect(trect).galley(pos2(trect.left(), trect.center().y - title_g.size().y / 2.0), title_g, pal.text);
                        let mut start_rename = has_session && tresp.clicked();
                        if has_session {
                            let (pr, presp) = ui.allocate_exact_size(vec2(24.0, 24.0), egui::Sense::click());
                            presp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Rename session"));
                            let active_btn = presp.hovered() || presp.is_pointer_button_down_on();
                            if active_btn {
                                ui.painter().rect(pr, 6.0, pal.surface_raised, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
                            }
                            let icon_fg = if active_btn { pal.text } else { alpha(pal.text_secondary, 0.82) };
                            style::paint_icon(ui.painter(), Icon::Pencil, pr.center(), 13.0, icon_fg);
                            if presp.on_hover_text("Rename session").clicked() {
                                start_rename = true;
                            }
                        }
                        if start_rename {
                            self.topbar_rename_draft = title.to_owned();
                            self.topbar_renaming = true;
                            self.topbar_rename_focus = true;
                        }
                    });

                    // Row 2: `.topbar-chips` strictly sharing `col_w` (hidden while inline rename input is active so nothing clips)
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 0.0);
                        let agent_label = agent_short(self.settings.agent);
                        let ag_w = fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W600, theme::TEXT_XS)
                            .galley(ui, agent_label, pal.ink)
                            .size()
                            .x
                            + 28.0;
                        let status_max = (col_w - ag_w - 4.0).clamp(48.0, 180.0);
                        self.status_chip(ui, pal, safe.width() < 420.0, status_max);
                        self.agent_chip(ui, pal, ag_w.min((col_w - 48.0).max(40.0)));
                    });
                }
            });
        });
        if let Some((id, title)) = commit_rename {
            if direct_chat::is_direct_session(&id) {
                self.direct_chat.rename(&id, &title);
                self.toast("Session renamed");
            } else {
                self.conn.change_session(request::rename(&id, &title));
            }
        }
        bar
    }

    fn status_chip(&mut self, ui: &mut egui::Ui, pal: &Palette, compact: bool, max_width: f32) {
        if self.conn.status() != Status::Connected && self.settings.direct_api.is_ready(self.settings.agent) {
            let text = if compact { "API ✓" } else { "Direct API" };
            let fg = pal.success;
            let chip = Chip { icon: Some(Icon::Bolt), dot: None, text, fg, bg: alpha(fg, 0.14), border: alpha(fg, 0.3), max_width };
            if chip.show(ui).on_hover_text("Direct HTTPS API active (tap for Accounts)").clicked() {
                self.open_settings(SettingsTab::Accounts);
            }
            return;
        }
        let target = self.settings.active();
        let (state, glyph, label, fg) = match self.conn.status() {
            Status::Connected => ("Connected", "✓", target.label.as_str(), pal.success),
            Status::StartingTermux => ("Starting", "…", "Termux", pal.info),
            Status::Connecting => ("Connecting", "…", target.label.as_str(), pal.info),
            Status::Offline => ("Offline", "!", target.label.as_str(), pal.danger),
            Status::NotSetUp => {
                let chip = Chip { icon: Some(Icon::Plus), dot: None, text: "Set up", fg: pal.text_secondary, bg: pal.surface, border: pal.border, max_width };
                if chip.show(ui).on_hover_text("Set up a connection").clicked() {
                    self.revisit_setup(onboarding::Page::Welcome);
                }
                return;
            }
        };
        let text = if compact { format!("{label} {glyph}") } else { format!("{state} · {label}") };
        let icon = if target.kind == TargetKind::Phone { Icon::Phone } else { Icon::Laptop };
        let chip = Chip { icon: Some(icon), dot: None, text: &text, fg, bg: alpha(fg, 0.14), border: alpha(fg, 0.3), max_width };
        if chip.show(ui).on_hover_text(format!("{state} · {label} (tap for Bridges)")).clicked() {
            self.open_settings(SettingsTab::Bridges);
        }
    }

    fn agent_chip(&mut self, ui: &mut egui::Ui, pal: &Palette, max_width: f32) {
        let b = self.settings.agent;
        let unavailable = self.agent_unavailable(b);
        let fade = if unavailable { 0.55 } else { 1.0 };
        let chip = Chip {
            icon: None,
            dot: Some((pal.agent[0], pal.agent[1])),
            text: agent_short(b),
            fg: pal.ink.gamma_multiply(fade),
            bg: pal.soft(),
            border: pal.line(),
            max_width,
        };
        let hint = if unavailable { format!("Agent: {} (unavailable here; tap to switch)", agent_short(b)) } else { format!("Agent: {} (tap to switch)", agent_short(b)) };
        let response = chip.show(ui).on_hover_text(format!("{hint} · Hold to continue with another agent"));
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Current agent"));
        self.continuation_menu(&response, pal);
        if response.clicked() {
            let kind = if self.settings.direct_api.is_ready(Backend::Local) {
                TargetKind::Pc
            } else {
                self.settings.active().kind
            };
            self.settings.agent = next_agent(b, kind);
            self.active_session = None;
            self.mark_dirty();
        }
    }

    /// Active conversation, empty chat, or connection status below the top bar, with the
    /// composer pinned to the bottom of the safe area.
    fn body(&mut self, ui: &mut egui::Ui, pal: &Palette, docked: bool) {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        let connected = self.conn.status() == Status::Connected;
        let drawer_mounted = !docked && self.drawer_mounted(ui.ctx());
        let show_native_fields = self.sheet.is_none() && !drawer_mounted && !self.workspace.open && !self.changes.open && !self.tasks.open && !self.voice.speech.open && !self.analytics.open && self.letter.is_none() && self.recap.is_none() && self.auto_mode_prompt.is_none() && self.snow_prompt_kind().is_none();
        let mut composer_actions = Vec::new();
        let mut perm_action = None;
        let mut open_file = None;
        let mut queue_change = None;
        let mut queue_edit_expired = false;
        let mut chat_copied = false;

        let direct_ready = self.settings.direct_api.is_ready(self.settings.agent);
        // Also removes the native text overlay when the transcript is not drawn.
        if self.active_tab != ViewTab::Chat || (!connected && !direct_ready) {
            self.chat.clear_selection();
        }

        if self.active_tab == ViewTab::Chat {
            let body_h = ui.available_height();
            let perm_max_h = permission_max_height(body_h, self.composer_only_height);
            egui::Panel::bottom("composer-panel")
                .frame(egui::Frame::NONE)
                .exact_size(self.composer_panel_height.min(body_h))
                .show_separator_line(false)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let compact = layout::is_compact(ui.ctx());
                    let top = ui.cursor().top();
                    ui.add_space(if compact { 2.0 } else { 4.0 });
                    let pending_perm = if connected { self.chat.active_permission().cloned() } else { None };
                    let avail_w = ui.available_width();
                    let perm_outer = avail_w.min(820.0);
                    let perm_w = (perm_outer - 24.0).max(120.0).min(avail_w);
                    let perm_pad = ((avail_w - perm_w) * 0.5).max(0.0);
                    let perm_before = ui.cursor().top();
                    let perm_rect = Rect::from_min_size(
                        pos2(ui.cursor().left() + perm_pad, perm_before),
                        vec2(perm_w, perm_max_h),
                    );
                    ui.scope_builder(egui::UiBuilder::new().max_rect(perm_rect), |ui| {
                        perm_action = self.permissions.show(ui, pal, self.settings.theme, self.backdrop.frost(), pending_perm.as_ref(), perm_max_h);
                    });
                    if ui.cursor().top() > perm_before + 1.0 {
                        ui.add_space(if compact { 4.0 } else { 6.0 });
                    }
                    let active = self.active_session.as_ref().and_then(|id| self.find_session(id));
                    let agent = self.settings.agent;
                    let direct_ready = self.settings.direct_api.is_ready(agent);
                    let availability = if direct_ready {
                        AgentAvailability::Available
                    } else {
                        self.conn.agent_availability(self.settings.active(), agent)
                    };
                    let unavailable = availability.is_unavailable();
                    let disabled_reason = if direct_ready {
                        None
                    } else {
                        match self.conn.status() {
                            Status::Connected if availability == AgentAvailability::NotLinked => Some("Waiting for the linked bridge…"),
                            Status::Connected if availability == AgentAvailability::NeedsSetup => Some("Agent needs setup on this bridge"),
                            Status::Connected => None,
                            Status::StartingTermux => Some("Starting Termux bridge…"),
                            Status::Connecting => Some("Connecting to bridge…"),
                            Status::Offline => Some("Connect to a bridge or add an API key…"),
                            Status::NotSetUp => Some("Set up a connection first…"),
                        }
                    };
                    let available_models = if direct_ready {
                        let provider = naron_proto::direct_api::ApiProvider::from_backend(agent);
                        let entry = self.settings.direct_api.entry(provider);
                        let mut list: Vec<naron_proto::types::ModelInfo> = if !entry.cached_models.is_empty() {
                            entry
                                .cached_models
                                .iter()
                                .map(|m| naron_proto::types::ModelInfo {
                                    id: m.id.clone(),
                                    name: m.name.clone(),
                                    ..Default::default()
                                })
                                .collect()
                        } else {
                            provider.preset_models()
                        };
                        let cur = entry.effective_model(provider);
                        if !cur.is_empty() && !list.iter().any(|m| m.id == cur) {
                            list.insert(
                                0,
                                naron_proto::types::ModelInfo {
                                    id: cur.clone(),
                                    name: cur,
                                    ..Default::default()
                                },
                            );
                        }
                        list
                    } else {
                        self.conn.models_for(agent, active.as_ref())
                    };
                    let direct_model = direct_ready.then(|| {
                        let p = naron_proto::direct_api::ApiProvider::from_backend(agent);
                        self.settings.direct_api.entry(p).effective_model(p)
                    });
                    let can_listen = self.voice.can_listen() || self.linked_hears();
                    let props = ComposerProps {
                        disabled: (!connected && !direct_ready) || unavailable,
                        disabled_reason,
                        is_streaming: self.chat.is_streaming(),
                        can_queue: !direct_ready && self.can_queue(),
                        can_attach: !direct_ready && self.conn.has_feature("images"),
                        backend: agent,
                        agent_unavailable: unavailable,
                        session_mode: active.as_ref().and_then(|s| s.mode.as_deref()),
                        session_effort: active.as_ref().and_then(|s| s.effort.as_deref()),
                        session_model: direct_model.as_deref().or_else(|| active.as_ref().and_then(|s| s.model.as_deref())),
                        available_models: &available_models,
                        usage: self.chat.usage(),
                        limits: if direct_ready { None } else { self.conn.limits_for(agent) },
                        show_native_fields,
                        collapsed: self.settings.composer_collapsed,
                        approval_waiting: pending_perm.is_some(),
                        dictation: self.voice.dictation.as_ref(),
                        can_listen,
                        read_aloud: self.settings.read_aloud,
                        speaking: self.voice.speaking,
                        frost: self.backdrop.frost(),
                    };
                    let composer_top = ui.cursor().top();
                    composer_actions = self.composer.show(ui, pal, &props);
                    let comp_h = (ui.cursor().top() - composer_top).max(0.0);
                    if (comp_h - self.composer_only_height).abs() > 0.5 {
                        self.composer_only_height = comp_h;
                        ui.ctx().request_discard("Chat composer height changed");
                        ui.ctx().request_repaint();
                    }
                    let height = (ui.cursor().top() - top).min(body_h);
                    if (height - self.composer_panel_height).abs() > 0.5 {
                        self.composer_panel_height = height;
                        ui.ctx().request_discard("Chat composer height changed");
                        ui.ctx().request_repaint();
                    }
                });
        }

        egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
            if ui.available_height() <= 1.0 {
                return;
            }
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            self.keep_running_notice(ui, pal);
            self.drive_notice(ui, pal);
            if self.active_tab == ViewTab::Chat && !self.chat.has_messages() && !self.chat.needs_feedback() {
                self.news_notice(ui, pal);
            }
            if self.active_tab != ViewTab::Editor {
                self.editor.clear_preview_selection();
            }
            match self.active_tab {
                ViewTab::Chat => {
                    images::set_base(ui.ctx(), &self.current_cwd());
                    let fold = chat_fold::FoldDefaults {
                        tools_expanded: self.settings.expand_tools_by_default,
                        subagents: self.settings.subagent_visibility,
                        files_mode: self.settings.files_fold_default,
                    };
                    if self.settings.direct_api.is_ready(self.settings.agent) {
                        if self.chat.has_messages() || self.chat.needs_feedback() {
                            let chat_out = self.chat.show(ui, pal, true, show_native_fields, fold);
                            open_file = chat_out.open_file;
                            chat_copied |= chat_out.copied;
                        } else {
                            self.chat.clear_selection();
                            self.empty_chat(ui, pal);
                        }
                    } else {
                        match self.conn.status() {
                            Status::Connected => {
                                if !layout::is_squeezed(ui.ctx()) {
                                    self.workspace_bar(ui, pal);
                                }
                                if self.chat.has_messages() || self.chat.needs_feedback() {
                                    let chat_out = self.chat.show(ui, pal, true, show_native_fields, fold);
                                    open_file = chat_out.open_file;
                                    chat_copied |= chat_out.copied;
                                    queue_change = chat_out.queue_change;
                                    queue_edit_expired = chat_out.queue_edit_expired;
                                } else {
                                    self.chat.clear_selection();
                                    self.empty_chat(ui, pal);
                                }
                            }
                            Status::StartingTermux => {
                                self.loading_state(
                                    ui,
                                    pal,
                                    "Starting Termux bridge…",
                                    "Starting the bridge in Termux.",
                                    None,
                                );
                            }
                            Status::Connecting => {
                                let label = self.settings.active().label.clone();
                                self.loading_state(
                                    ui,
                                    pal,
                                    &format!("Connecting to {label} bridge…"),
                                    "Waiting for WebSocket handshake with the Naron bridge.",
                                    None,
                                );
                            }
                            Status::NotSetUp => self.not_set_up(ui, pal),
                            Status::Offline => {
                                self.offline_banner(ui, pal);
                                if self.chat.has_messages() {
                                    let chat_out = self.chat.show(ui, pal, false, show_native_fields, fold);
                                    open_file = chat_out.open_file;
                                    chat_copied |= chat_out.copied;
                                }
                            }
                        }
                    }
                }
                ViewTab::Files => {
                    self.file_manager_view(ui, pal, show_native_fields);
                }
                ViewTab::Shell => {
                    self.shell_view(ui, pal, connected, show_native_fields);
                }
                ViewTab::Editor => {
                    self.editor_view(ui, pal, show_native_fields);
                }
                ViewTab::Git => {
                    self.git_chart_view(ui, pal, show_native_fields);
                }
            }
        });

        let ctx = ui.ctx().clone();
        if queue_edit_expired {
            self.toast("Message is no longer editable");
        }
        if let Some(request) = queue_change
            && self.conn.send(request).is_none()
        {
            self.toast("Couldn’t save queued message");
        }
        if chat_copied {
            self.toast("Copied");
        }
        if let Some(req) = open_file {
            self.handle_open_file(req, &ctx);
        }
        if let Some(action) = perm_action {
            self.handle_permission_action(action);
        }
        for action in composer_actions {
            self.handle_composer_action(action, &ctx);
        }
    }

    pub(crate) fn open_external_file(&mut self, path: &str) {
        let cwd = self.current_cwd();
        let target = self.settings.active();
        let base = target.url.trim_end_matches('/');
        let url = format!("{base}/api/file?path={}&cwd={}", pct_encode(path), pct_encode(&cwd));
        let name = path.split('#').next().unwrap_or(path).rsplit(['/', '\\']).next().unwrap_or("file.txt");
        if platform::open_remote_file(&url, name, target.token.trim(), target.fingerprint.as_deref().unwrap_or_default()) {
            self.toast(format!("Opening {name}…"));
        } else if self.conn.status() == Status::Connected {
            self.conn.send(request::file_open(path, (!cwd.is_empty()).then_some(cwd.as_str())));
            self.toast(format!("Opening {name}…"));
        } else {
            self.toast("Connect to the bridge before opening this file");
        }
    }

    fn handle_open_file(&mut self, req: chat::FileOpenRequest, _ctx: &egui::Context) {
        match req.mode {
            chat::FileOpenMode::Default => {
                if editor::is_previewable(&req.path) {
                    self.open_editor_tab(&req.path, editor::EditorMode::Preview);
                } else {
                    self.open_external_file(&req.path);
                }
            }
            chat::FileOpenMode::Visual => self.open_editor_tab(&req.path, editor::EditorMode::Visual),
        }
    }

    fn handle_permission_action(&mut self, action: permissions::PermissionAction) {
        let answered = match &action {
            permissions::PermissionAction::Option { rpc_id, .. }
            | permissions::PermissionAction::Answers { rpc_id, .. }
            | permissions::PermissionAction::Skip { rpc_id } => rpc_id.clone(),
        };
        // Drop it from the hello snapshot too, so re-opening the chat can't bring it back.
        self.conn.forget_permission(&answered);
        match action {
            permissions::PermissionAction::Option { rpc_id, option_id, cancelled } => {
                self.chat.resolve_permission(&rpc_id);
                let msg = if cancelled {
                    request::permission_cancelled(&rpc_id, &option_id)
                } else {
                    request::permission(&rpc_id, &option_id)
                };
                self.conn.send(msg);
                self.toast(if cancelled || option_id.starts_with("reject") {
                    "Denied tool call".into()
                } else {
                    format!("Approved ({option_id})")
                });
            }
            permissions::PermissionAction::Answers { rpc_id, answers } => {
                self.chat.resolve_permission(&rpc_id);
                self.conn.send(request::answer_questions(&rpc_id, &answers));
                self.toast("Sent answers");
            }
            permissions::PermissionAction::Skip { rpc_id } => {
                self.chat.resolve_permission(&rpc_id);
                self.conn.send(request::skip_questions(&rpc_id));
                self.toast("Skipped question");
            }
        }
    }

    fn handle_composer_events(&mut self, events: &[ClientEvent]) {
        for ev in events {
            match ev {
                ClientEvent::Event { event, req_id } => {
                    if self.pending_prompt_req.is_some() && *req_id == self.pending_prompt_req {
                        match event {
                            ServerEvent::Error { message } => {
                                self.pending_prompt_req = None;
                                self.chat.fail_prompt(if message.is_empty() { "Prompt failed" } else { message });
                            }
                            ServerEvent::Other { kind, .. } if kind == "session:prompt_result" => {
                                self.pending_prompt_req = None;
                            }
                            _ => {}
                        }
                    }
                    if let Some((cmd_req, msg_idx)) = self.pending_cmd
                        && *req_id == Some(cmd_req)
                    {
                        self.pending_cmd = None;
                        match event {
                            ServerEvent::Other { value, .. } => {
                                let r = value.get("result").unwrap_or(value);
                                let stdout = r.get("stdout").and_then(|v| v.as_str()).unwrap_or("").trim();
                                let stderr = r.get("stderr").and_then(|v| v.as_str()).unwrap_or("").trim();
                                let exit = r.get("exitCode").and_then(|v| v.as_i64()).unwrap_or(0);
                                let ms = r.get("durationMs").and_then(|v| v.as_u64()).unwrap_or(0);
                                let out = [stdout, stderr].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("\n");
                                let body = if out.is_empty() {
                                    format!("*Completed with exit {exit} (no output) · {ms}ms*")
                                } else {
                                    format!("```text\n{out}\n```\n\n*Exit {exit} · {ms}ms*")
                                };
                                let err = (exit != 0).then(|| format!("Exit code {exit}"));
                                self.chat.finish_local_command(msg_idx, body, err);
                            }
                            ServerEvent::Error { message } => {
                                self.chat.finish_local_command(msg_idx, String::new(), Some(if message.is_empty() { "Command failed".into() } else { message.clone() }));
                            }
                            _ => {}
                        }
                    }
                    if let ServerEvent::Other { kind, value } = event
                        && kind == "session:cwd_updated"
                    {
                        if let Some(id) = value.get("session").and_then(|s| s.get("id")).and_then(|v| v.as_str()) {
                            self.active_session = Some(id.to_owned());
                        }
                        if let Some(cwd) = value.get("cwd").and_then(|v| v.as_str()) {
                            self.toast(format!("Changed directory to {cwd}"));
                        }
                    }
                }
                ClientEvent::SendFailed { req_id } => {
                    if self.pending_prompt_req == Some(*req_id) {
                        self.pending_prompt_req = None;
                        self.chat.fail_prompt("Could not send prompt to the bridge");
                    }
                    if let Some((cmd_req, msg_idx)) = self.pending_cmd
                        && cmd_req == *req_id
                    {
                        self.pending_cmd = None;
                        self.chat.finish_local_command(msg_idx, String::new(), Some("Could not send command".into()));
                    }
                }
                ClientEvent::State(naron_proto::ConnState::Disconnected { .. }) => {
                    self.pending_prompt_req = None;
                    self.pending_prompt = None;
                    self.shells.disconnect();
                    self.agent_term.disconnect();
                    self.editor.reset_for_connection();
                    self.git_chart.reset_for_connection();
                }
                _ => {}
            }
        }
    }

    fn handle_composer_action(&mut self, action: ComposerAction, ctx: &egui::Context) {
        match action {
            ComposerAction::Send(text) => {
                #[cfg(feature = "premium-preview")]
                let text = match self.premium.prepare(text, self.active_session.as_deref(), self.chat.is_streaming()) {
                    Ok(prompt) => prompt,
                    Err(message) => { self.toast(message); return; }
                };
                self.send_prompt(text, None, ctx);
            }
            #[cfg(feature = "premium-preview")]
            ComposerAction::RunCommand(cmd) if cmd.contains("naron1.") => self.toast("Use Redeem my gift key followed by the key"),
            ComposerAction::RunCommand(cmd) => self.execute_command(&cmd, ctx),
            ComposerAction::AttachImage => self.attach_image(""),
            ComposerAction::Dictate => self.dictate(ctx),
            ComposerAction::Dictation(PanelAction::Cancel) => self.end_dictation(ctx, None),
            ComposerAction::Dictation(PanelAction::Keep(then)) => self.end_dictation(ctx, Some(then)),
            ComposerAction::Dictation(PanelAction::Language) => self.choose_language_and_resume(ctx),
            ComposerAction::Speaker if self.voice.speaking && !self.settings.read_aloud => self.silence(),
            ComposerAction::Speaker => self.set_read_aloud(!self.settings.read_aloud),
            ComposerAction::Stop => {
                #[cfg(feature = "premium-preview")]
                self.premium.cancel();
                self.stop_turn();
            }
            ComposerAction::ChangeMode(mode) => self.change_mode(&mode),
            ComposerAction::ChangeEffort(effort) => self.change_effort(&effort),
            ComposerAction::ChangeModel(model) => self.change_model(&model),
            ComposerAction::RefreshUsage => {
                self.usage_auto_refresh.note_manual_refresh(Instant::now());
                self.conn.send(self.usage_refresh_request());
                self.toast("Refreshing usage…");
            }
            ComposerAction::SetCollapsed(collapsed) => {
                self.settings.composer_collapsed = collapsed;
                self.mark_dirty();
            }
        }
    }

    pub(crate) fn send_prompt_to_session(&mut self, session_id: &str, backend: Backend, text: &str) {
        let req = voice::car::prompt_request(&self.settings, session_id, backend, text);
        if self.chat.is_streaming_session(session_id) {
            // The bridge queues it and reports the queue back (`acp:queue`)
            if !self.can_queue() {
                self.toast("Update the bridge to send messages during a turn");
                self.composer.set_draft(text);
            } else if self.conn.send(req).is_none() {
                self.toast("Could not reach the bridge");
                self.composer.set_draft(text);
            }
            return;
        }
        self.chat.send_optimistic(self.conn.origin, session_id, backend, text);
        self.voice_sent(session_id);
        self.pending_prompt_req = self.conn.send(req);
    }

    fn send_prompt(&mut self, text: String, override_backend: Option<Backend>, ctx: &egui::Context) {
        let backend = override_backend.unwrap_or(self.settings.agent);
        if self.settings.direct_api.is_ready(backend) {
            let provider = naron_proto::direct_api::ApiProvider::from_backend(backend);
            let entry = self.settings.direct_api.entry(provider).clone();
            let model = entry.effective_model(provider);
            let sid = self
                .active_session
                .as_ref()
                .filter(|id| direct_chat::is_direct_session(id))
                .and_then(|id| self.direct_chat.find_meta(id))
                .filter(|m| m.backend() == backend)
                .map(|m| m.id)
                .unwrap_or_else(|| {
                    let id = self.direct_chat.create_session(backend, &model);
                    self.active_session = Some(id.clone());
                    self.chat.attach_new_session(self.conn.origin, &id, backend);
                    id
                });
            if self.direct_chat.is_streaming(&sid) {
                self.toast("Wait for the current response or tap Stop");
                self.composer.set_draft(&text);
                return;
            }
            self.chat.send_optimistic(self.conn.origin, &sid, backend, &text);
            self.voice_sent(&sid);
            let title_prompt = self
                .settings
                .agents
                .auto_title
                .then(|| self.settings.agents.effective_title_prompt().to_owned());
            self.direct_chat
                .send(&sid, backend, &entry, &text, (title_prompt.as_deref(), &self.settings.agents.custom_instructions), ctx);
            return;
        }
        if self.conn.status() != Status::Connected {
            self.toast("Connect to a bridge or enable a Direct API key");
            return;
        }
        match self.conn.agent_availability(self.settings.active(), backend) {
            AgentAvailability::NotLinked => { self.toast("Waiting for the linked bridge"); return; }
            AgentAvailability::NeedsSetup => { self.toast("Agent needs setup on this bridge"); return; }
            _ => {}
        }
        let matching_session = self
            .active_session
            .as_ref()
            .and_then(|id| self.conn.sessions.iter().find(|s| &s.id == id))
            .filter(|s| s.backend() == backend)
            .map(|s| s.id.clone());
        if let Some(sid) = matching_session {
            self.send_prompt_to_session(&sid, backend, &text);
        } else {
            self.pending_prompt = Some((backend, text));
            self.new_session_for(backend);
        }
    }

    fn can_queue(&self) -> bool {
        self.conn.hello.as_ref().is_some_and(|hello| hello.prompt_queue)
    }

    fn stop_turn(&mut self) {
        self.silence();
        // Stop drops the queue: hand its messages back instead of losing them
        let queued = self.chat.queued_texts();
        if !queued.is_empty() && self.composer.draft.trim().is_empty() {
            self.composer.set_draft(&queued.join("\n"));
        }
        if let Some(sid) = &self.active_session {
            if direct_chat::is_direct_session(sid) {
                self.direct_chat.stop();
            } else {
                self.conn.send(request::cancel(sid));
            }
        }
        self.pending_prompt = None;
        self.pending_prompt_req = None;
        self.chat.finish_stream();
    }

    fn change_mode(&mut self, mode: &str) {
        if mode == "auto" && !self.settings.has_accepted_tos(tos::AUTO_MODE_TOS_KEY) {
            self.auto_mode_prompt = Some(false);
            return;
        }
        self.apply_mode(mode);
    }

    pub(crate) fn apply_mode(&mut self, mode: &str) {
        // `/accept-edits` and the like, on an agent without that mode.
        let mode = composer::agent_mode(self.settings.agent, mode).id;
        self.composer.mode_pref = mode.to_owned();
        if self.settings.agents.persist_mode {
            self.settings.agents.set_last_mode(self.settings.agent, mode);
            self.mark_dirty();
        }
        if let Some(sid) = self.active_session.clone()
            && self.conn.status() == Status::Connected
        {
            self.conn.send(request::set_mode(&sid, mode, self.settings.agent));
            self.toast(format!("Switched mode to {mode}"));
        } else {
            self.toast(format!("Mode: {mode}"));
        }
    }

    fn change_effort(&mut self, effort: &str) {
        self.composer.effort_pref = effort.to_owned();
        self.settings.agents.default_effort = effort.to_owned();
        self.mark_dirty();
        if let Some(sid) = self.active_session.clone()
            && self.conn.status() == Status::Connected
        {
            self.conn.send(request::set_effort(&sid, effort));
            self.toast(format!("Effort set to {effort}"));
        } else {
            self.toast(format!("Effort: {effort}"));
        }
    }

    fn change_model(&mut self, model: &str) {
        let backend = self.settings.agent;
        self.composer.set_model_pref(backend, model);
        if let Some(model_effort) = self.settings.agents.model_efforts.get(model).cloned() {
            self.composer.effort_pref = model_effort;
        }
        if self.settings.direct_api.is_ready(backend) {
            let provider = naron_proto::direct_api::ApiProvider::from_backend(backend);
            self.settings.direct_api.entry_mut(provider).model = model.to_owned();
            if let Some(sid) = self.active_session.clone()
                && direct_chat::is_direct_session(&sid)
            {
                self.direct_chat.set_model(&sid, model);
            }
            self.mark_dirty();
            self.toast(format!("API model set to {model}"));
            return;
        }
        if let Some(sid) = self.active_session.clone()
            && self.conn.status() == Status::Connected
        {
            self.conn.send(request::set_model(&sid, model, backend));
            self.toast(format!("Model set to {model}"));
        } else {
            self.toast(format!("Model: {model}"));
        }
    }

    fn switch_backend(&mut self, next: Backend) {
        if next == Backend::Local
            && self.settings.active().kind != TargetKind::Pc
            && !self.settings.direct_api.is_ready(Backend::Local)
        {
            self.toast("Local LLM needs a PC bridge or a Custom Direct API key");
            return;
        }
        self.settings.agent = next;
        self.mark_dirty();
        self.toast(format!("Switched agent to {}", composer::agent_full_name(next)));
    }

    fn run_bridge_cmd(&mut self, label: &str, kind: &str, command: Option<&str>, args: Option<&[String]>) {
        if self.conn.status() != Status::Connected {
            self.toast("Connect to a bridge first");
            return;
        }
        let cwd = self.current_cwd();
        let idx = self.chat.push_local_command(self.conn.origin, self.settings.agent, label);
        let req = self.conn.send(request::cmd_exec(kind, command, args, (!cwd.is_empty()).then_some(cwd.as_str())));
        if let Some(id) = req {
            self.pending_cmd = Some((id, idx));
        } else {
            self.chat.finish_local_command(idx, String::new(), Some("Not connected".into()));
        }
    }

    fn current_cwd(&self) -> String {
        self.active_session
            .as_ref()
            .and_then(|id| self.conn.sessions.iter().find(|s| &s.id == id))
            .map(|s| s.cwd.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.settings.active().default_workspace.clone())
    }

    fn execute_command(&mut self, raw: &str, ctx: &egui::Context) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        if let Some(shell_cmd) = trimmed.strip_prefix('!') {
            let shell_cmd = shell_cmd.trim();
            if !shell_cmd.is_empty() {
                self.run_bridge_cmd(&format!("!{shell_cmd}"), "shell", Some(shell_cmd), None);
            }
            return;
        }
        let mut iter = trimmed.split_whitespace();
        let Some(head_raw) = iter.next() else { return };
        let head = head_raw.to_ascii_lowercase();
        let rest: Vec<String> = iter.map(str::to_owned).collect();
        let rest_text = trimmed[head_raw.len()..].trim();

        match head.as_str() {
            "/run" | "/sh" => {
                if rest_text.is_empty() {
                    self.toast("Usage: /run <command> or !<command>");
                } else {
                    self.run_bridge_cmd(trimmed, "shell", Some(rest_text), None);
                }
            }
            "/agy" => {
                if rest.is_empty() {
                    if self.settings.agent != Backend::Agy {
                        self.switch_backend(Backend::Agy);
                    } else {
                        self.run_bridge_cmd("/agy help", "agy", None, Some(&["help".into()]));
                    }
                } else {
                    self.run_bridge_cmd(trimmed, "agy", None, Some(&rest));
                }
            }
            "/models" => self.run_bridge_cmd("/models", "agy", None, Some(&["models".into()])),
            "/agents" => self.run_bridge_cmd("/agents", "agy", None, Some(&["agents".into()])),
            "/mcp" => {
                let mut args = vec!["mcp".into()];
                if rest.is_empty() {
                    args.push("list".into());
                } else {
                    args.extend(rest);
                }
                self.run_bridge_cmd(trimmed, "agy", None, Some(&args));
            }
            "/plugins" => {
                let mut args = vec!["plugins".into()];
                if rest.is_empty() {
                    args.push("list".into());
                } else {
                    args.extend(rest);
                }
                self.run_bridge_cmd(trimmed, "agy", None, Some(&args));
            }
            "/new" => self.new_session(),
            "/skills" => self.open_skills(ctx),
            "/changes" => self.open_changes(),
            "/task" | "/tasks" => self.task_command(rest_text, false),
            "/usage" => self.open_usage(ctx),
            "/letter" => self.open_letter(ctx),
            "/recap" => self.open_recap(ctx),
            "/cloud" => self.cloud_command(&rest),
            "/rename" => {
                if rest_text.is_empty() {
                    if let Some(meta) = self
                        .active_session
                        .as_ref()
                        .and_then(|id| self.conn.sessions.iter().find(|s| &s.id == id))
                    {
                        self.topbar_rename_draft = drawer::session_title(meta).to_owned();
                        self.topbar_renaming = true;
                        self.topbar_rename_focus = true;
                    } else {
                        self.toast("Usage: /rename <new session title>");
                    }
                } else if let Some(sid) = self.active_session.clone() {
                    self.conn.change_session(request::rename(&sid, rest_text));
                } else {
                    self.toast("Start or select a session first");
                }
            }
            "/cd" | "/workspace" => {
                if rest_text.is_empty() {
                    self.open_workspace_picker();
                } else {
                    self.change_directory(rest_text);
                }
            }
            "/pwd" => {
                let cwd = self.current_cwd();
                self.toast(if cwd.is_empty() { "(default workspace)".into() } else { cwd });
            }
            "/clear" => {
                self.chat.clear();
                self.toast("Cleared stream");
            }
            "/halt" | "/stop" => {
                self.stop_turn();
                self.toast("Stopped active turn");
            }
            "/backend" => {
                if let Some(arg) = rest.first().and_then(|s| Backend::parse(&s.to_ascii_lowercase())) {
                    self.switch_backend(arg);
                } else {
                    let next = next_agent(self.settings.agent, self.settings.active().kind);
                    self.switch_backend(next);
                }
            }
            "/claude" => {
                if self.settings.agent != Backend::Claude {
                    self.switch_backend(Backend::Claude);
                }
                if !rest_text.is_empty() {
                    self.send_prompt(rest_text.to_owned(), Some(Backend::Claude), ctx);
                }
            }
            "/codex" => {
                if self.settings.agent != Backend::Codex {
                    self.switch_backend(Backend::Codex);
                }
                if !rest_text.is_empty() {
                    self.send_prompt(rest_text.to_owned(), Some(Backend::Codex), ctx);
                }
            }
            "/local" => {
                if self.settings.active().kind != TargetKind::Pc {
                    self.toast("Local LLM is only available when connected to a PC bridge");
                    return;
                }
                if self.settings.agent != Backend::Local {
                    self.switch_backend(Backend::Local);
                }
                if !rest_text.is_empty() {
                    self.send_prompt(rest_text.to_owned(), Some(Backend::Local), ctx);
                }
            }
            "/model" => {
                if rest_text.is_empty() {
                    self.toast("Usage: /model <id> (or tap the model pill)");
                } else {
                    self.change_model(rest_text);
                }
            }
            "/mode" => {
                if let Some(m) = rest.first() {
                    self.change_mode(m);
                } else {
                    self.toast("Usage: /mode <id> (or tap the mode pill)");
                }
            }
            "/auto" => self.change_mode("auto"),
            "/accept-edits" => self.change_mode("accept-edits"),
            "/manual" => self.change_mode("manual"),
            "/effort" => {
                if let Some(e) = rest.first() {
                    self.change_effort(e);
                } else {
                    self.toast("Usage: /effort <level> (or tap the effort pill)");
                }
            }
            "/reconnect" if self.conn.held() => self.revisit_setup(onboarding::Page::Welcome),
            "/reconnect" => {
                let target = self.settings.active().clone();
                if self.conn.status() == Status::Connected {
                    self.conn.send(request::bridge_restart());
                    self.toast("Restarting Naron bridge…");
                } else if target.is_this_phone() && platform::can_start_termux() {
                    self.conn.start_termux(&target, ctx, true);
                    self.toast("Sent start command to Termux");
                } else {
                    self.conn.connect(&target, ctx);
                    self.toast("Reconnecting…");
                }
            }
            "/update-bridge" | "/termux-setup" => {
                if self.conn.status() == Status::Connected {
                    self.conn.send(request::bridge_run_setup());
                    self.toast("Running termux-setup.sh & restarting bridge…");
                } else {
                    self.toast("Connect to the Phone bridge first");
                }
            }
            "/theme" => {
                if rest_text.is_empty() {
                    self.settings.cycle_theme(1);
                    self.mark_dirty();
                    self.toast(format!("Theme: {}", self.settings.theme_display_name()));
                } else {
                    let key = |t: &str| t.to_ascii_lowercase().replace([' ', '-', '_'], "");
                    let want = key(rest_text);
                    let custom_id = self.settings.custom_themes.iter()
                        .find(|t| key(&t.name) == want)
                        .map(|t| t.id.clone());
                    let stock = settings::ThemeMode::ALL.into_iter()
                        .find(|t| key(t.id()) == want || key(t.label()) == want);
                    if let Some(id) = custom_id {
                        self.settings.select_custom_theme(&id);
                        self.mark_dirty();
                        self.toast(format!("Theme: {}", self.settings.theme_display_name()));
                    } else if let Some(theme) = stock {
                        self.settings.select_stock_theme(theme);
                        self.mark_dirty();
                        self.toast(format!("Theme: {}", theme.label()));
                    } else {
                        self.toast(format!("Unknown theme: {rest_text}"));
                    }
                }
            }
            "/login" => {
                let b = self.settings.agent;
                self.open_settings(SettingsTab::Accounts);
                self.start_auth(b);
            }
            "/sync" => match rest.first().map(|a| a.to_ascii_lowercase()).as_deref() {
                None => self.open_settings(SettingsTab::Sync),
                Some(action @ ("pull" | "push" | "status")) => {
                    if self.conn.status() != Status::Connected && !self.conn.is_demo() {
                        self.toast("Connect to a bridge first");
                        return;
                    }
                    self.open_settings(SettingsTab::Sync);
                    if let Some(mut sheet) = self.sheet.take() {
                        self.run_setup_sync(action, None, &mut sheet);
                        self.sheet = Some(sheet);
                    }
                }
                Some(_) => self.toast("Usage: /sync pull|push|status"),
            },
            "/rc" => {
                if rest_text.starts_with("https://claude.ai") {
                    self.open_claude_rc(ctx, rest_text);
                    return;
                }
                self.open_settings(SettingsTab::Bridges);
                if let Some(mut sheet) = self.sheet.take() {
                    if rest_text.is_empty() {
                        sheet.link_type = settings_ui::LinkType::Claude;
                    } else {
                        // The pairing flow asks for the code to be confirmed on both devices.
                        sheet.pair = rest_text.to_owned();
                        Self::apply_pair_input(&mut sheet, ctx);
                        if !sheet.url_error.is_empty() {
                            let error = sheet.url_error.clone();
                            self.toast(error);
                        }
                    }
                    self.sheet = Some(sheet);
                }
            }
            "/copy" => match self.chat.last_reply().map(str::to_owned) {
                Some(text) => {
                    platform::copy_to_clipboard(ctx, &text);
                    self.toast("Copied the last reply");
                }
                None => self.toast("No reply to copy yet"),
            },
            "/allow" | "/always" | "/deny" => {
                let kinds: &[&str] = match head.as_str() {
                    "/allow" => &["allow_once", "allow_always"],
                    "/always" => &["allow_always", "allow_once"],
                    _ => &["reject_once", "reject_always"],
                };
                if !self.answer_permission(kinds) {
                    self.toast("No approval is pending");
                }
            }
            "/dictate" | "/voice" => self.dictate(ctx),
            "/tts" => match rest_text {
                "" => self.set_read_aloud(!self.settings.read_aloud),
                "on" => self.set_read_aloud(true),
                "off" => self.set_read_aloud(false),
                _ => self.toast("Usage: /tts [on|off]"),
            },
            "/speech" => self.open_speech(),
            "/speak" => self.speak_last_reply(),
            "/drive" => self.drive(),
            "/top" => self.run_key(ctx, keyboard::Cmd::Page(-1000)),
            "/bottom" => self.run_key(ctx, keyboard::Cmd::Page(1000)),
            "/image" => self.attach_image(rest_text),
            "/hex" => {
                if !rest_text.is_empty() {
                    self.open_editor_tab(rest_text, editor::EditorMode::Hex);
                } else if self.editor.open_path.is_some() {
                    self.active_tab = ViewTab::Editor;
                    self.request_editor_mode(editor::EditorMode::Hex);
                } else {
                    self.active_tab = ViewTab::Editor;
                    self.toast("Usage: /hex <path>");
                }
            }
            "/files" => self.active_tab = ViewTab::Files,
            "/shell" => self.active_tab = ViewTab::Shell,
            "/git" => self.open_forge(forge::View::Chart, ""),
            "/issues" => self.open_forge(forge::View::Issues, rest_text),
            "/prs" => self.open_forge(forge::View::Pulls, rest_text),
            "/edit" | "/open" | "/editor" => self.open_editor_tab(rest_text, editor::EditorMode::Visual),
            "/settings" => match rest.first() {
                None => self.open_settings(SettingsTab::Accounts),
                Some(name) => match SettingsTab::from_name(name) {
                    Some(tab) => self.open_settings(tab),
                    None => self.toast(format!("Unknown settings tab: {name}")),
                },
            },
            "/terminal" => self.run_key(ctx, keyboard::Cmd::TerminalMode),
            "/resume" => self.run_key(ctx, keyboard::Cmd::Resume),
            "/pause" => self.flow_pause(),
            "/unpause" => self.flow_unpause(),
            "/continue" if !rest_text.is_empty() => match Backend::parse(&rest_text.to_ascii_lowercase()) {
                Some(target) => self.continue_with(target, ctx),
                None => self.toast("Choose agy, claude, codex, kimi or local"),
            },
            "/continue" => self.flow_continue(),
            "/resend" => self.flow_resend(),
            "/rollover" | "/handoff-new" | "/cycle-session" => self.flow_rollover(),
            _ => self.send_prompt(trimmed.to_owned(), None, ctx),
        }
    }

    /// Web `.state-center` loading screen (`NaronScene small` + `.state-title` + `.state-body`).
    fn loading_state(&self, ui: &mut egui::Ui, pal: &Palette, title: &str, body: &str, action: Option<&str>) -> bool {
        let agent = self.settings.agent;
        let mut clicked = false;
        let size = ui.available_height().mul_add(0.40, -16.0).clamp(72.0, planet::SMALL);
        let group_h = size + 96.0;
        let top_pad = ((ui.available_height() - group_h) * 0.42).max(16.0);
        egui::ScrollArea::vertical().id_salt("naron-loading-state").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(top_pad);
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = 12.0;
                let (scene, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
                planet::paint(ui.painter(), scene.center(), size, true, agent, pal, fx::Fx::of(ui.ctx()));

                let tg = fonts::TextStyle::web(fonts::Family::Display, fonts::Weight::W700, theme::TEXT_LG)
                    .tracking(-0.01)
                    .galley_wrapped(ui, title, pal.text, (ui.available_width() - 32.0).max(120.0));
                let (tr, _) = ui.allocate_exact_size(tg.size(), egui::Sense::hover());
                ui.painter().galley(tr.min, tg, pal.text);

                let bg = fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W400, theme::TEXT_SM)
                    .line_height(1.5)
                    .galley_wrapped(ui, body, pal.text_secondary, (ui.available_width() - 32.0).clamp(120.0, 340.0));
                let (br, _) = ui.allocate_exact_size(bg.size(), egui::Sense::hover());
                ui.painter().galley(br.min, bg, pal.text_secondary);
                if let Some(action) = action {
                    ui.add_space(4.0);
                    clicked = button(ui, ButtonKind::Primary, None, action, pal, true).clicked();
                }
            });
            ui.add_space(24.0);
        });
        clicked
    }

    /// No bridge is set up (API key only, or setup was closed): an invitation, not an error.
    fn not_set_up(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let name = chat::agent_author(self.settings.agent);
        let body = "Connect a computer or set up this phone to use it, or add an API key to chat.";
        if self.loading_state(ui, pal, &format!("{name} isn't set up"), body, Some("Set up a connection")) {
            self.revisit_setup(onboarding::Page::Welcome);
        }
    }

    /// Web `.state-center.state-hero`: animated `NaronScene`, hero heading + `.state-agent-model`
    /// pill, `.unavailable-callout` when setup is needed, or the 4-card `.suggest-grid`.
    fn empty_chat(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let agent = self.settings.agent;
        let name = match agent {
            Backend::Agy => "Antigravity",
            Backend::Claude => "Claude Code",
            Backend::Codex => "Codex",
            Backend::Kimi => "Kimi Code",
            Backend::Local => "Local LLM",
        };
        let chosen = self
            .active_session
            .as_ref()
            .and_then(|id| self.find_session(id));
        let direct_ready = self.settings.direct_api.is_ready(agent);
        let model = if direct_ready {
            let p = naron_proto::direct_api::ApiProvider::from_backend(agent);
            format!(
                "Direct API · {}",
                self.settings.direct_api.entry(p).effective_model(p)
            )
        } else {
            let selected = chosen.as_ref().and_then(|s| s.model.as_deref()).or_else(|| self.composer.model_pref(agent));
            self.model_caption(agent, selected)
        };
        let availability = if direct_ready {
            AgentAvailability::Available
        } else {
            self.conn.agent_availability(self.settings.active(), agent)
        };
        let target_label = self.settings.active().label.clone();
        let target_is_phone = self.settings.active().kind == TargetKind::Phone;
        let avail_h = ui.available_height();
        let avail_w = ui.available_width();
        let compact_h = avail_h < 240.0;
        let size = if compact_h {
            avail_h.mul_add(0.32, -8.0).clamp(56.0, 80.0)
        } else {
            avail_h.mul_add(0.42, -24.0).clamp(88.0, planet::LARGE)
        };
        let extra_h = if availability == AgentAvailability::NeedsSetup {
            230.0
        } else if avail_w < 360.0 {
            292.0
        } else {
            196.0
        };
        let group_h = size + extra_h;
        let top_pad = if compact_h { 4.0 } else { ((avail_h - group_h) * 0.36).max(8.0) };

        let mut suggest_prompt: Option<&'static str> = None;
        let mut open_install = false;
        let mut check_again = false;
        let fx_clock = fx::Fx::of(ui.ctx());

        egui::ScrollArea::vertical().id_salt("naron-home-hero").auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(top_pad);
            ui.vertical_centered(|ui| {
                ui.spacing_mut().item_spacing.y = if compact_h { 6.0 } else { 12.0 };

                // Animated planet scene (.naron-scene, 168px); the suggestions need the room more
                if avail_h >= 200.0 {
                    let (scene, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
                    planet::paint(ui.painter(), scene.center(), size, size < 130.0, agent, pal, fx_clock);
                }

                // .state-hero-heading (gap 4px)
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    // .state-title.state-title-hero (.agent-text)
                    let title_g = fonts::TextStyle::web(fonts::Family::Display, fonts::Weight::W700, theme::TEXT_XL)
                        .tracking(-0.01)
                        .line_height(1.15)
                        .galley(ui, name, pal.agent[0]);
                    let (tr, _) = ui.allocate_exact_size(title_g.size(), egui::Sense::hover());
                    ui.painter().galley(tr.min, title_g, pal.agent[0]);

                    // .state-agent-subtitle.state-agent-model
                    let model_g = fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W700, theme::TEXT_XS)
                        .galley(ui, &model, pal.text);
                    let pill_w = (12.0 + 11.0 + 5.0 + model_g.size().x + 12.0).min((ui.available_width() - 24.0).max(80.0));
                    let pill_h = (model_g.size().y + 6.0).max(24.0);
                    let (chip, _) = ui.allocate_exact_size(vec2(pill_w, pill_h), egui::Sense::hover());
                    let p = ui.painter();
                    p.rect(chip, pill_h / 2.0, pal.soft(), egui::Stroke::new(1.0, pal.line()), egui::StrokeKind::Inside);
                    style::paint_icon(p, Icon::Bolt, pos2(chip.left() + 12.0 + 5.5, chip.center().y), 11.0, pal.ink);
                    let clip = egui::Rect::from_min_max(pos2(chip.left() + 28.0, chip.top()), pos2(chip.right() - 10.0, chip.bottom()));
                    p.with_clip_rect(p.clip_rect().intersect(clip)).galley(pos2(chip.left() + 28.0, chip.center().y - model_g.size().y / 2.0), model_g, pal.text);
                });

                if availability == AgentAvailability::NotLinked {
                    let g = fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W400, theme::TEXT_SM)
                        .line_height(1.5)
                        .galley_wrapped(ui, "Waiting for the linked bridge…", pal.text_secondary, (ui.available_width() - 32.0).min(340.0));
                    let (r, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
                    ui.painter().galley(r.min, g, pal.text_secondary);
                } else if availability == AgentAvailability::NeedsSetup {
                    // .unavailable-callout (max-width 360px, fx::floating(Floating::UnavailableCallout))
                    let card_w = (ui.available_width() - 32.0).clamp(160.0, 360.0);
                    let fx_tokens = fx::Tokens::resolve(self.settings.theme, pal, None);
                    let env = fx::Env { t: &fx_tokens, frost: self.backdrop.frost(), busy: false, launching: false, fx: fx_clock };
                    let h_id = egui::Id::unique("naron-unavail-h");
                    let prev_h = ui.ctx().data(|d| d.get_temp::<f32>(h_id)).unwrap_or(0.0);

                    ui.allocate_ui_with_layout(vec2(card_w, 0.0), egui::Layout::top_down(egui::Align::LEFT), |ui| {
                        let start = ui.cursor().min;
                        let slot = ui.painter().add(egui::Shape::Noop);
                        if prev_h > 0.5 {
                            fx::floating(ui.painter(), egui::Rect::from_min_size(start, vec2(card_w, prev_h)), fx::Floating::UnavailableCallout, &env);
                        }
                        let inner = egui::Frame::new().inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
                            ui.set_width((card_w - 32.0).max(80.0));
                            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                            ui.horizontal(|ui| {
                                let (ir, _) = ui.allocate_exact_size(vec2(26.0, 26.0), egui::Sense::hover());
                                ui.painter().rect_filled(ir, pal.corners.control, pal.warning_tint);
                                style::paint_icon(ui.painter(), Icon::Alert, ir.center(), 15.0, pal.warning);
                                let head = format!("{name} needs setup on {target_label}");
                                let hg = fonts::TextStyle::web(fonts::Family::Display, fonts::Weight::W700, theme::TEXT_SM)
                                    .galley_wrapped(ui, &head, pal.text, (ui.available_width() - 34.0).max(60.0));
                                let (hr, _) = ui.allocate_exact_size(hg.size(), egui::Sense::hover());
                                ui.painter().galley(hr.min, hg, pal.text);
                            });
                            let body = if agent == Backend::Local {
                                "Make sure localcoder or Ollama is running on your PC bridge.".to_owned()
                            } else {
                                format!("Install the {name} CLI on this bridge to start chatting.")
                            };
                            let bg = fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W400, theme::TEXT_XS)
                                .line_height(1.5)
                                .galley_wrapped(ui, &body, pal.text_secondary, ui.available_width());
                            let (br, _) = ui.allocate_exact_size(bg.size(), egui::Sense::hover());
                            ui.painter().galley(br.min, bg, pal.text_secondary);

                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                                let can_install = agent == Backend::Claude || agent == Backend::Codex || agent == Backend::Kimi || (agent == Backend::Agy && target_is_phone);
                                if can_install {
                                    let label = match agent {
                                        Backend::Claude => "Install Claude Code",
                                        Backend::Codex => "Install Codex CLI",
                                        Backend::Kimi => "Install Kimi Code",
                                        _ => "Install Antigravity CLI",
                                    };
                                    if button(ui, ButtonKind::Primary, None, label, pal, true).clicked() {
                                        open_install = true;
                                    }
                                }
                                if button(ui, ButtonKind::Secondary, Some(Icon::Refresh), "Check again", pal, true).clicked() {
                                    check_again = true;
                                }
                            });
                        });
                        let rect = inner.response.rect;
                        if (rect.height() - prev_h).abs() > 0.5 {
                            ui.ctx().data_mut(|d| d.insert_temp(h_id, rect.height()));
                            ui.ctx().request_repaint();
                        }
                        if prev_h <= 0.5 {
                            ui.painter().set(
                                slot,
                                egui::Shape::Vec(vec![
                                    egui::Shape::rect_filled(rect, egui::CornerRadius::same(pal.corners.card as u8), pal.glass),
                                    egui::Shape::rect_stroke(rect, egui::CornerRadius::same(pal.corners.card as u8), egui::Stroke::new(1.0, theme::mix(pal.warning, 0.36, pal.border)), egui::StrokeKind::Inside),
                                ]),
                            );
                        }
                    });
                } else {
                    // .suggest-grid (max-width 400px, centered wrapping pill cards)
                    // With only an API key there are no files or tools to work with.
                    const CHAT_SUGGESTIONS: [(&str, &str, theme::Tone, Icon); 4] = [
                        ("Explain a concept", "Explain how Git branches work, with a short example.", theme::Tone::Read, Icon::File),
                        ("Write a script", "Write a small Python script that renames all photos in a folder by the date they were taken.", theme::Tone::Exec, Icon::Code),
                        ("Compare options", "Compare SQLite and PostgreSQL for a small web app. Which would you pick, and why?", theme::Tone::Search, Icon::Search),
                        ("Plan a project", "Help me plan a small programming project step by step. Ask me what I want to build first.", theme::Tone::Edit, Icon::Pencil),
                    ];
                    const SUGGESTIONS: [(&str, &str, theme::Tone, Icon); 4] = [
                        (
                            "Map this repo",
                            "Give me a quick map of this repository: main modules, entry points and how data flows between them.",
                            theme::Tone::Read,
                            Icon::File,
                        ),
                        (
                            "Pick up work",
                            "Check what other agents were working on in this project using any available shared sessions, handoffs and task notes. Compare them with recent commits, uncommitted changes and the code itself. Explain what problem the code was meant to solve, where the work left off and what to do next. Cite the evidence and flag any gaps or guesses. Don't change anything.",
                            theme::Tone::Exec,
                            Icon::Refresh,
                        ),
                        (
                            "Find improvements",
                            "Inspect this project and suggest three improvements that would help its users or maintainers. For each, point to the relevant code, explain the benefit and estimate the effort. Recommend which to tackle first. Don't change anything.",
                            theme::Tone::Search,
                            Icon::Search,
                        ),
                        (
                            "Plan a feature",
                            "Help me plan a new feature step by step before touching any code. Ask me what it should do first.",
                            theme::Tone::Edit,
                            Icon::Pencil,
                        ),
                    ];

                    if direct_ready {
                        let g = fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W400, theme::TEXT_XS)
                            .galley_wrapped(ui, "Chat only: no files or commands", pal.text_muted, (ui.available_width() - 32.0).max(120.0));
                        let (r, _) = ui.allocate_exact_size(g.size(), egui::Sense::hover());
                        ui.painter().galley(r.min, g, pal.text_muted);
                    }
                    ui.add_space(4.0);
                    let grid_w = (ui.available_width() - 24.0).clamp(160.0, 400.0);
                    let card_style = fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W600, theme::TEXT_SM);
                    // Measure each card to pack into centered rows like CSS flex-wrap: wrap; justify-content: center
                    let items: Vec<_> = if direct_ready { CHAT_SUGGESTIONS } else { SUGGESTIONS }
                        .iter()
                        .map(|&(title, prompt, tone, icon)| {
                            let g = card_style.galley(ui, title, pal.text);
                            let w = (4.0 + 28.0 + 8.0 + g.size().x + 16.0).min(grid_w);
                            (title, prompt, tone, icon, g, w)
                        })
                        .collect();
                    let mut rows: Vec<Vec<usize>> = Vec::new();
                    let mut row_w = 0.0f32;
                    for (idx, item) in items.iter().enumerate() {
                        let add = if row_w > 0.0 { 8.0 + item.5 } else { item.5 };
                        if row_w > 0.0 && row_w + add > grid_w {
                            rows.push(vec![idx]);
                            row_w = item.5;
                        } else {
                            if let Some(last) = rows.last_mut() {
                                last.push(idx);
                            } else {
                                rows.push(vec![idx]);
                            }
                            row_w += add;
                        }
                    }
                    for row in rows {
                        let total_w: f32 = row.iter().map(|&i| items[i].5).sum::<f32>() + 8.0 * (row.len().saturating_sub(1)) as f32;
                        let (rrect, _) = ui.allocate_exact_size(vec2(total_w, 40.0), egui::Sense::hover());
                        let mut x = rrect.left();
                        for &i in &row {
                            let (title, prompt, tone, icon, ref g, w) = items[i];
                            let rect = egui::Rect::from_min_size(pos2(x, rrect.top()), vec2(w, 40.0));
                            let resp = ui.interact(rect, ui.scope_id().with(("suggest", title)), egui::Sense::click());
                            let pressed = resp.is_pointer_button_down_on();
                            let draw = if pressed { rect.shrink2(rect.size() * 0.02) } else { rect };
                            let tcol = pal.tone(tone);
                            let p = ui.painter();
                            p.rect_filled(draw, 20.0, pal.glass);
                            let wash = theme::Gradient::new(90.0, &[(0.0, theme::fade(tcol, 0.14)), (0.80, Color32::TRANSPARENT), (1.0, Color32::TRANSPARENT)]);
                            theme::gradient_rect(p, draw, 20.0, &wash);
                            let border_a = if resp.hovered() { 0.65 } else { 0.32 };
                            p.rect_stroke(draw, 20.0, egui::Stroke::new(1.0, theme::fade(tcol, border_a)), egui::StrokeKind::Inside);
                            // Circular 28x28 .tool-icon
                            let icon_c = pos2(draw.left() + 6.0 + 14.0, draw.center().y);
                            p.circle_filled(icon_c, 14.0, theme::fade(tcol, 0.18));
                            style::paint_icon(p, icon, icon_c, 14.0, tcol);
                            p.galley(pos2(draw.left() + 6.0 + 28.0 + 8.0, draw.center().y - g.size().y / 2.0), g.clone(), pal.text);
                            if resp.clicked() {
                                suggest_prompt = Some(prompt);
                            }
                            x += w + 8.0;
                        }
                    }
                }
            });
            ui.add_space(if compact_h { 8.0 } else { 20.0 });
        });

        if let Some(prompt) = suggest_prompt {
            let ctx = ui.ctx().clone();
            self.send_prompt(prompt.to_owned(), None, &ctx);
        } else if open_install {
            self.open_settings(SettingsTab::Accounts);
        } else if check_again {
            let target = self.settings.active().clone();
            let ctx = ui.ctx().clone();
            self.conn.connect(&target, &ctx);
        }
    }

    /// `.workspace-bar`: full-width flush glass strip right below `.topbar` with bottom border.
    fn workspace_bar(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let compact = layout::is_compact(ui.ctx());
        let workspace = self.current_cwd();
        let display = if workspace.is_empty() { "~" } else { workspace.as_str() };
        let avail_w = ui.available_width();
        let bar_h = if compact { 26.0 } else { 34.0 };
        let trigger_h = if compact { 22.0 } else { 28.0 };
        let (bar_rect, _) = ui.allocate_exact_size(vec2(avail_w, bar_h), egui::Sense::hover());
        let p = ui.painter();
        p.rect_filled(bar_rect, 0.0, theme::fade(pal.glass, 0.82));
        p.hline(bar_rect.x_range(), bar_rect.bottom() - 0.5, egui::Stroke::new(1.0, pal.border));

        let inner_w = (avail_w - 24.0).clamp(120.0, 820.0);
        let trigger_rect = Rect::from_center_size(bar_rect.center(), vec2(inner_w, trigger_h));
        let resp = ui.interact(trigger_rect, egui::Id::unique("workspace-bar-trigger"), egui::Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Change workspace"));
        if resp.hovered() {
            p.rect(trigger_rect, pal.corners.control, pal.surface_raised, egui::Stroke::new(1.0, pal.border), egui::StrokeKind::Inside);
        }

        let cy = trigger_rect.center().y;
        let mut x = trigger_rect.left() + 8.0;
        style::paint_icon(p, Icon::Folder, pos2(x + 6.5, cy), 13.0, pal.ink);
        x += 20.0;

        let act_g = fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W600, 11.0).galley(ui, "Change", pal.ink);
        let pill_w = act_g.size().x + 16.0;
        let pill_h = if compact {
            (act_g.size().y + 4.0).max(18.0)
        } else {
            (act_g.size().y + 6.0).max(20.0)
        };
        let pill_rect = Rect::from_min_size(pos2(trigger_rect.right() - 6.0 - pill_w, cy - pill_h / 2.0), vec2(pill_w, pill_h));
        p.rect(pill_rect, pill_h / 2.0, pal.agent_soft, egui::Stroke::new(1.0, pal.agent_line), egui::StrokeKind::Inside);
        p.galley(pos2(pill_rect.center().x - act_g.size().x / 2.0, pill_rect.center().y - act_g.size().y / 2.0), act_g, pal.ink);

        let path_w = (pill_rect.left() - 8.0 - x).max(12.0);
        let path_clip = Rect::from_min_max(pos2(x, trigger_rect.top()), pos2(x + path_w, trigger_rect.bottom()));
        let path_g = fonts::TextStyle::web(fonts::Family::Mono, fonts::Weight::W400, 11.0).galley_ellipsized(ui, display, pal.text, path_w);
        p.with_clip_rect(p.clip_rect().intersect(path_clip)).galley(pos2(x, cy - path_g.size().y / 2.0), path_g, pal.text);

        if resp.clicked() {
            if self.workspace.open {
                self.workspace.close();
            } else {
                self.open_workspace_picker();
            }
        }
    }

    /// Web `ChatView` "Connection lost" banner (`.banner.banner-error` + `.termux-req-box`),
    /// with the Termux setup steps on the phone.
    fn offline_banner(&mut self, ui: &mut egui::Ui, pal: &Palette) {
        let target = self.settings.active().clone();
        let this_phone = target.is_this_phone() && platform::can_start_termux();
        let permission = !this_phone || self.termux_permission();
        let (text, raw) = self.conn.error_text().unwrap_or_else(|| ("Could not reach the Naron bridge.".into(), String::new()));
        let mut retry = false;
        let mut setup = false;
        let mut start = false;
        let mut bridge_settings = false;
        let mut copy = false;
        let avail_w = ui.available_width();
        let card_w = (avail_w - 24.0).clamp(180.0, 820.0);
        let side_pad = ((avail_w - card_w) * 0.5).max(12.0);
        let card_inner_w = (card_w - 32.0).max(140.0);
        let req_inner_w = (card_inner_w - 24.0).max(120.0);
        egui::ScrollArea::vertical().auto_shrink([false, true]).show(ui, |ui| {
            egui::Frame::new()
                .inner_margin(egui::Margin { left: side_pad.round() as i8, right: side_pad.round() as i8, top: 8, bottom: 8 })
                .show(ui, |ui| {
                    // `.banner.banner-error`: danger-tinted glass card
                    let banner_bg = theme::mix(pal.danger, 0.14, pal.glass);
                    let banner_border = theme::mix(pal.danger, 0.40, pal.border);
                    egui::Frame::new()
                        .fill(banner_bg)
                        .stroke(egui::Stroke::new(1.0, banner_border))
                        .corner_radius(pal.corners.card as u8)
                        .inner_margin(egui::Margin::symmetric(16, 12))
                        .show(ui, |ui| {
                            ui.set_width(card_inner_w);
                            ui.set_max_width(card_inner_w);
                            ui.spacing_mut().item_spacing.y = 10.0;

                            // `.banner-row`: 32x32 danger-tint icon box + `.banner-copy`
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                let (ir, _) = ui.allocate_exact_size(vec2(32.0, 32.0), egui::Sense::hover());
                                ui.painter().rect_filled(ir, pal.corners.control, pal.danger_tint);
                                style::paint_icon(ui.painter(), Icon::Alert, ir.center(), 16.0, pal.danger);

                                let copy_w = (card_inner_w - 44.0).max(100.0);
                                ui.vertical(|ui| {
                                    ui.set_width(copy_w);
                                    ui.set_max_width(copy_w);
                                    ui.spacing_mut().item_spacing.y = 4.0;
                                    ui.label(
                                        fonts::TextStyle::web(fonts::Family::Display, fonts::Weight::W700, theme::TEXT_SM)
                                            .rich("Connection lost")
                                            .color(pal.text),
                                    );
                                    ui.label(
                                        fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W400, theme::TEXT_XS)
                                            .line_height(1.45)
                                            .rich(&text)
                                            .color(pal.text_secondary),
                                    );
                                    if !raw.is_empty() {
                                        let mut job = fonts::TextStyle::web(fonts::Family::Mono, fonts::Weight::W400, 11.0)
                                            .job(&raw, pal.text_muted, copy_w);
                                        job.wrap.break_anywhere = true;
                                        ui.label(job);
                                    }
                                    if this_phone && !permission {
                                        ui.add_space(2.0);
                                        ui.label(
                                            fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W600, theme::TEXT_XS)
                                                .line_height(1.45)
                                                .rich("Naron may not run Termux commands yet: allow it when Android asks, or in App info → Permissions → Additional permissions.")
                                                .color(pal.danger),
                                        );
                                    }
                                });
                            });

                            // `.termux-req-box` (parity with ChatView.tsx + styles.css)
                            if target.kind == TargetKind::Phone {
                                copy = guide::termux_setup_steps(ui, pal, card_inner_w, this_phone);
                            } else {
                                egui::Frame::new()
                                    .fill(theme::mix(pal.tone(theme::Tone::Read), 0.08, pal.surface))
                                    .stroke(egui::Stroke::new(1.0, theme::mix(pal.tone(theme::Tone::Read), 0.35, pal.border)))
                                    .corner_radius(pal.corners.control as u8)
                                    .inner_margin(egui::Margin::symmetric(12, 10))
                                    .show(ui, |ui| {
                                        ui.set_width(req_inner_w);
                                        ui.set_max_width(req_inner_w);
                                        ui.spacing_mut().item_spacing.y = 6.0;
                                        ui.label(
                                            fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W600, theme::TEXT_XS)
                                                .rich("Is the bridge running on that PC?")
                                                .color(pal.text),
                                        );
                                        guide::pc_bridge_steps(ui, pal, req_inner_w, false);
                                    });
                            }

                            // `.banner-actions`
                            let mut open_api_settings = false;
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                                retry = button(ui, ButtonKind::Secondary, Some(Icon::Refresh), "Retry", pal, true).clicked();
                                if target.kind == TargetKind::Phone && this_phone {
                                    setup = button(ui, ButtonKind::Primary, None, "Set up Termux", pal, true).clicked();
                                }
                                if target.kind == TargetKind::Phone {
                                    start = button(ui, ButtonKind::Ghost, None, "Start Termux bridge", pal, true).clicked();
                                } else {
                                    bridge_settings = button(ui, ButtonKind::Ghost, Some(Icon::Settings), "Bridge settings", pal, true).clicked();
                                }
                                open_api_settings = button(ui, ButtonKind::Ghost, Some(Icon::Bolt), "Use Direct API key", pal, true).clicked();
                            });
                            if open_api_settings {
                                self.open_settings(settings_ui::SettingsTab::Accounts);
                            }
                        });
                });
        });
        let ctx = ui.ctx().clone();
        if retry {
            self.conn.connect(&target, &ctx);
        }
        if bridge_settings {
            self.open_settings(settings_ui::SettingsTab::Bridges);
        }
        if copy {
            platform::copy_to_clipboard(&ctx, TERMUX_ALLOW_CMD);
            self.toast("Copied Termux command");
        }
        if setup {
            let ok = self.conn.bootstrap_termux();
            self.toast(if ok { "Setting up Termux: watch it in Termux, then come back and tap Retry" } else { "Could not start the Termux setup" });
        }
        if start {
            if self.conn.start_termux(&target, &ctx, true) {
                self.toast("Sent start command to Termux");
            } else {
                platform::copy_to_clipboard(&ctx, &format!("{} --restart", platform::start_command()));
                platform::open_termux();
                self.toast("Copied start command & opened Termux");
            }
        }
    }

    fn paint_keyboard_hint(&mut self, ctx: &egui::Context, safe: Rect, pal: &Palette) {
        let Some(until) = self.keyboard_hint_until else {
            return;
        };
        let left = until.saturating_duration_since(Instant::now());
        // First-time setup has no quick actions to replace, and the hint would cover its heading.
        if left.is_zero() || self.onboarding.is_some() {
            self.keyboard_hint_until = None;
            return;
        }
        ctx.request_repaint_after(left);
        let mut open_keys = false;
        egui::Area::new(egui::Id::unique("keyboard-connected"))
            .order(egui::Order::Tooltip)
            .anchor(egui::Align2::CENTER_TOP, vec2(0.0, safe.top() + 64.0))
            .show(ctx, |ui| {
                egui::Frame::new()
                    .fill(pal.glass_strong)
                    .stroke(Stroke::new(1.0, pal.border_strong))
                    .corner_radius(CornerRadius::same(pal.corners.card as u8))
                    .inner_margin(egui::Margin::symmetric(12, 8))
                    .show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(
                                    "Keyboard connected: use shortcuts instead of quick actions",
                                )
                                .size(12.0)
                                .color(pal.text),
                            );
                            if style::button(
                                ui,
                                style::ButtonKind::Secondary,
                                None,
                                "View shortcuts",
                                pal,
                                true,
                            )
                            .clicked()
                            {
                                open_keys = true;
                            }
                        });
                    });
            });
        if open_keys {
            self.keyboard_hint_until = None;
            self.open_settings(SettingsTab::Keys);
        }
    }

    fn paint_toast(&mut self, ctx: &egui::Context, safe: Rect, pal: &Palette) {
        if let Some(t) = &self.toast {
            let left = t.until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                self.toast = None;
            } else {
                ctx.request_repaint_after(left);
            }
        }
        let open = self.toast.is_some();
        let pres = fx::presence(ctx, egui::Id::unique("naron-toast-presence"), open, fx::Motion::FloatToast);
        if !pres.mounted {
            return;
        }
        let text = if let Some(t) = &self.toast {
            ctx.data_mut(|d| d.insert_temp(egui::Id::unique("naron-toast-last"), t.text.clone()));
            t.text.clone()
        } else {
            ctx.data(|d| d.get_temp::<String>(egui::Id::unique("naron-toast-last"))).unwrap_or_default()
        };
        if text.is_empty() {
            return;
        }
        let bottom_offset = if self.active_tab == ViewTab::Chat {
            self.composer_panel_height + 16.0
        } else {
            24.0
        };
        let (anchor, y) = if self.active_tab == ViewTab::Chat && self.composer.has_popup() {
            (egui::Align2::CENTER_TOP, safe.top() - ctx.content_rect().top() + 8.0)
        } else {
            (egui::Align2::CENTER_BOTTOM, safe.bottom() - ctx.content_rect().bottom() - bottom_offset)
        };
        let fx_clock = fx::Fx::of(ctx);
        let fx_tokens = fx::Tokens::resolve(self.settings.theme, pal, None);
        let env = fx::Env { t: &fx_tokens, frost: self.backdrop.frost(), busy: false, launching: false, fx: fx_clock };
        let area_id = egui::Id::unique("toast");
        egui::Area::new(area_id)
            .order(egui::Order::Tooltip)
            .fade_in(false)
            .anchor(anchor, vec2(0.0, y))
            .show(ctx, |ui| {
                let g = fonts::TextStyle::web(fonts::Family::Sans, fonts::Weight::W600, theme::TEXT_XS)
                    .galley_wrapped(ui, &text, pal.text, (safe.width() - 64.0).max(120.0));
                let sz = vec2(g.size().x + 28.0, (g.size().y + 18.0).max(34.0));
                let (rect, _) = ui.allocate_exact_size(sz, egui::Sense::hover());
                ctx.set_transform_layer(ui.layer_id(), pres.transform(rect));
                ui.set_opacity(pres.opacity);
                ui.set_clip_rect(rect.expand(40.0));
                fx::floating(ui.painter(), rect, fx::Floating::Toast, &env);
                ui.painter().galley(rect.center() - g.size() / 2.0, g, pal.text);
            });
        if !pres.animating {
            ctx.set_transform_layer(egui::LayerId::new(egui::Order::Tooltip, area_id), egui::emath::TSTransform::IDENTITY);
        }
    }
}

fn pct_encode(s: &str) -> String {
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

/// Window title / app id used by both entry points.
pub const APP_NAME: &str = "Naron";

/// Android entry point, called by android-activity on the GameActivity's native thread.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
fn android_main(app: winit::platform::android::activity::AndroidApp) {
    android_logger::init_once(android_logger::Config::default().with_max_level(log::LevelFilter::Info).with_tag("naron-egui"));
    platform::set_android_app(&app);
    if let Some(dir) = platform::data_dir() {
        crash::install(&dir);
    }
    let options = eframe::NativeOptions {
        android_app: Some(app),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    if let Err(e) = eframe::run_native(APP_NAME, options, Box::new(|cc| Ok(Box::new(NaronApp::new(cc))))) {
        log::error!("eframe failed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_chip_skips_local_on_phones() {
        assert_eq!(next_agent(Backend::Codex, TargetKind::Phone), Backend::Kimi);
        assert_eq!(next_agent(Backend::Kimi, TargetKind::Phone), Backend::Agy);
        assert_eq!(next_agent(Backend::Codex, TargetKind::Pc), Backend::Kimi);
        assert_eq!(next_agent(Backend::Kimi, TargetKind::Pc), Backend::Local);
        assert_eq!(next_agent(Backend::Local, TargetKind::Phone), Backend::Agy);
    }

    /// Settings > About shows CARGO_PKG_VERSION; Android shows the Gradle versionName. Bump both,
    /// and the versionCode with them.
    #[test]
    fn crate_version_matches_the_native_apk() {
        let gradle = include_str!("../../android/app/build.gradle.kts");
        let native = &gradle[gradle.find("create(\"native\")").expect("native flavor")..];
        let value = |key: &str| {
            let line = native.lines().find_map(|l| l.trim().strip_prefix(key)).expect(key);
            line.trim_start_matches([' ', '=']).trim_matches('"')
        };
        let version = env!("CARGO_PKG_VERSION");
        assert_eq!(value("versionName"), version::display(version));
        assert_eq!(value("versionCode"), version::code(version).to_string());
    }
}
