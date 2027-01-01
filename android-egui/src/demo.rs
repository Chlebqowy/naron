//! Demo states: a Rust port of `web/src/api/demoStates.ts` so the native app can show the same
//! state as the web UI's `#state=...` hash without a bridge (parity screenshots, PLAN Z4).
//!
//! The data is fed through the same types a bridge would send (`ServerEvent`s into
//! `naron_proto::ChatModel`, a `Hello` into the connection), so rendering uses the normal paths.
//! Hash keys (same as the web): `state=populated|empty|loading|error|permission|question|
//! launching|shell|files|editor-home|visual|limit|warn|setup|setup-phone[-agent|-agent-picked|-install-many|-termux|-access|-configure|-bridge|-installing|-failed|-storage|-install|-signin|-ready]|setup-computer[-scanning|-connecting|-denied|-invalid|-unreachable|-advanced|-help]|setup-api|setup-api-testing|
//! setup-api-failed|setup-api-ready|not-set-up`, `agent=`, `target=phone|pc`,
//! `open=drawer|settings|skills|changes`, `theme=`, `font=`, `effects=`, `unavailable=a,b`, `perf=stream`.
//! Native-only extras: `settings-tab=accounts|bridges|look|diagnostics`, `time=<secs>`.

use crate::NaronApp;
use crate::ViewTab;
use crate::connection::Status;
use crate::editor::EditorMode;
use crate::settings::{FontMode, Settings, TargetKind, ThemeMode};
use crate::settings_ui::SettingsTab;
use naron_proto::event::Hello;
use naron_proto::{AcpUpdate, Backend, ClientEvent, Permission, ServerEvent, SessionMeta};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DemoOpen {
    Drawer,
    Settings,
    Skills,
    Changes,
    Tasks,
    TasksEmpty,
    Speech,
    Listening,
    Dictated,
    Speaking,
    Suggestions,
    Usage,
}

/// What `#state=...&...` selects.
#[derive(Debug, Clone)]
pub struct DemoOptions {
    pub state: String,
    pub agent: Option<Backend>,
    pub target: Option<TargetKind>,
    pub open: Option<DemoOpen>,
    pub theme: Option<ThemeMode>,
    pub font: Option<FontMode>,
    /// `Some(true)` = fast.
    pub fast: Option<bool>,
    pub unavailable: Vec<Backend>,
    pub perf_stream: bool,
    pub settings_tab: Option<SettingsTab>,
    pub acrux: bool,
    pub editor_hex: bool,
    pub editor_diff: bool,
    /// The editor bar to open: `cmd` or `shell`.
    pub editor_bar: String,
    /// Fixed animation clock in seconds (reproducible animated shots).
    pub time: Option<f32>,
    /// The open letter at this many seconds into its animation; negative = playing.
    pub letter: Option<f32>,
    /// The Codex Recap at this many seconds into its film; negative = playing.
    pub recap: Option<f32>,
}

impl DemoOptions {
    /// Parses the same string the web takes after `#` (`state=populated&open=drawer`).
    /// `None` without `state=` (like the web: no demo).
    pub fn from_hash(hash: &str) -> Option<Self> {
        let hash = hash.trim().trim_start_matches('#');
        let mut o = DemoOptions {
            state: String::new(),
            agent: None,
            target: None,
            open: None,
            theme: None,
            font: None,
            fast: None,
            unavailable: Vec::new(),
            perf_stream: false,
            settings_tab: None,
            acrux: false,
            editor_hex: false,
            editor_diff: false,
            editor_bar: String::new(),
            time: None,
            letter: None,
            recap: None,
        };
        let mut have_state = false;
        for part in hash.split('&') {
            let Some((k, v)) = part.split_once('=') else { continue };
            let v = v.trim().to_ascii_lowercase();
            match k.trim().to_ascii_lowercase().as_str() {
                "state" => {
                    have_state = true;
                    o.state = v;
                }
                "agent" => o.agent = Backend::parse(&v),
                "target" => {
                    o.target = match v.as_str() {
                        "phone" => Some(TargetKind::Phone),
                        "pc" => Some(TargetKind::Pc),
                        _ => None,
                    }
                }
                "open" => {
                    o.open = match v.as_str() {
                        "drawer" => Some(DemoOpen::Drawer),
                        "settings" => Some(DemoOpen::Settings),
                        "skills" => Some(DemoOpen::Skills),
                        "changes" => Some(DemoOpen::Changes),
                        "tasks" => Some(DemoOpen::Tasks),
                        "tasks-empty" => Some(DemoOpen::TasksEmpty),
                        "speech" => Some(DemoOpen::Speech),
                        "listening" => Some(DemoOpen::Listening),
                        "dictated" => Some(DemoOpen::Dictated),
                        "speaking" => Some(DemoOpen::Speaking),
                        "suggestions" => Some(DemoOpen::Suggestions),
                        "usage" => Some(DemoOpen::Usage),
                        _ => None,
                    }
                }
                "theme" => o.theme = ThemeMode::ALL.into_iter().find(|t| t.id() == v),
                "font" => {
                    o.font = match v.as_str() {
                        "system" => Some(FontMode::System),
                        "geometric" => Some(FontMode::Geometric),
                        "mono" => Some(FontMode::Mono),
                        "default" | "orbit" | "naron" => Some(FontMode::Default),
                        _ => None,
                    }
                }
                "effects" => o.fast = Some(v == "fast"),
                "unavailable" => o.unavailable = v.split(',').filter_map(Backend::parse).collect(),
                "perf" => o.perf_stream = v == "stream",
                "settings-tab" => o.settings_tab = SettingsTab::from_name(&v),
                "acrux" => o.acrux = matches!(v.as_str(), "1" | "true" | "yes"),
                "editor" => {
                    o.editor_hex = v == "hex";
                    o.editor_diff = v == "diff";
                }
                "bar" => o.editor_bar = v,
                "time" => o.time = v.parse().ok(),
                "letter" => o.letter = v.parse().ok(),
                "recap" => o.recap = v.parse().ok(),
                _ => {}
            }
        }
        have_state.then_some(o)
    }
}

/// `agy models` as of 1.6.1, shortened.
fn sample_agy_models() -> Vec<naron_proto::types::ModelInfo> {
    serde_json::from_value(json!([
        {"id": "gemini-4-neon-high", "name": "Gemini Neon (High)"},
        {"id": "gemini-4-neon-xhigh", "name": "Gemini Neon (XHigh)"},
        {"id": "gemini-4-carbon-low", "name": "Gemini Carbon (Low)"},
        {"id": "gemini-4-carbon-medium", "name": "Gemini Carbon (Medium)"},
        {"id": "gemini-4-carbon-high", "name": "Gemini Carbon (High)"},
        {"id": "gemini-helium-low", "name": "Gemini Helium (Low)"},
        {"id": "gemini-helium-medium", "name": "Gemini Helium (Medium)"},
        {"id": "gemini-helium-high", "name": "Gemini Helium (High)"},
        {"id": "gemini-helium-xhigh", "name": "Gemini Helium (XHigh)"},
        {"id": "gemini-pro-orchestrator-neon", "name": "Orchestrator (Neon)"},
        {"id": "gemini-pro-orchestrator", "name": "Orchestrator (Carbon)"},
        {"id": "claude-opus-5-5-medium", "name": "Claude Opus 5.5 (Medium)"},
        {"id": "claude-sonnet-5-5-medium", "name": "Claude Sonnet 5.5 (Medium)"},
    ]))
    .unwrap_or_default()
}

/// Announcements with made-up words.
fn sample_news() -> Vec<crate::news::News> {
    crate::news::parse(&json!({"news": [
        {"id": "letter:demo", "agent": "claude", "title": "You've got mail", "body": "A letter from the Claude Code team", "action": "Open letter",
            "letter": {
                "front": "Dear Sam,\n\nThis is where the letter goes.\nIt has a few lines of its own, written\none after the other.\n\nAnd another thought after that.\n\nThe Claude Code team",
                "back": "Something is attached until\nthe third of January: [example.com/more](https://example.com/more)\n\n---\n\nP.S. There are stickers.\n\nTerms: [example.com/terms](https://example.com/terms)",
                "claim": "Claim your stickers"}},
        {"id": "recap:2026", "agent": "codex", "title": "Your 2026 Codex Recap", "body": "Your year in Codex", "action": "Watch now"},
    ]}))
}

fn now_ms() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() * 1000.0
}

/// Everything one state sets (`DemoSnapshot` in the web).
struct Snapshot {
    status: Status,
    error: Option<String>,
    target: TargetKind,
    tab: ViewTab,
    sessions: Vec<Value>,
    active_session: Option<String>,
    /// Chat events in the order a bridge would send them.
    chat: Vec<ServerEvent>,
    /// Agent the state itself selects (`backend` in the web snapshot).
    backend: Option<Backend>,
    terminal: Option<String>,
    editing_file: Option<(String, String)>,
    limits: Value,
}

fn sample_sessions(now: f64) -> Vec<Value> {
    let home = "/data/data/com.termux/files/home/projects";
    vec![
        json!({"id": "sess-metrics", "title": "Fix SQLite lock contention in metrics collector",
            "cwd": format!("{home}/metrics-collector-service"), "mode": "auto", "model": "gemini-4-neon",
            "createdAt": now - 1000.0 * 60.0 * 42.0, "updatedAt": now - 1000.0 * 18.0}),
        json!({"id": "sess-dsp", "title": "Add SIMD filter pass to audio DSP loop",
            "cwd": format!("{home}/audio-dsp-engine"), "mode": "plan", "model": "opus", "backend": "claude",
            "createdAt": now - 1000.0 * 60.0 * 190.0, "updatedAt": now - 1000.0 * 60.0 * 115.0}),
        json!({"id": "sess-dotfiles", "title": "Sync workspace keybindings across monitors",
            "cwd": format!("{home}/dotfiles"), "mode": "accept-edits", "model": "gemini-3-flash",
            "createdAt": now - 1000.0 * 60.0 * 640.0, "updatedAt": now - 1000.0 * 60.0 * 520.0}),
    ]
}

fn sample_steps() -> Vec<naron_proto::types::PlanEntry> {
    [
        ("Inspect SQLite WAL pragma and busy timeout", "completed"),
        ("Batch metric inserts inside a single transaction", "in_progress"),
        ("Run concurrency stress test with 1,234,567 rows", "pending"),
    ]
    .into_iter()
    .map(|(c, s)| naron_proto::types::PlanEntry { content: c.into(), status: s.into() })
    .collect()
}

#[allow(clippy::too_many_arguments)]
fn tool(id: &str, title: &str, kind: Option<&str>, input: Option<&str>, output: Option<&str>, parent: Option<&str>) -> AcpUpdate {
    AcpUpdate::ToolCall {
        id: id.into(),
        create: true,
        title: Some(title.into()),
        kind: kind.map(Into::into),
        status: Some("completed".into()),
        raw_input: input.map(|s| Value::String(s.into())),
        raw_output: output.map(|s| Value::String(s.into())),
        parent_id: parent.map(Into::into),
    }
}

const USER_1: &str = "The metrics collector drops writes when two workers finish together. Can you switch it to WAL mode and batch inserts?";
const ASSISTANT_1: &str = "I enabled **WAL mode** and a `5000 ms` busy timeout on connection open, and wrapped the collector flush in a single transaction:\n\n```rust\nconn.execute_batch(\"\n  PRAGMA journal_mode = WAL;\n  PRAGMA synchronous = NORMAL;\n  PRAGMA busy_timeout = 5000;\n\")?;\n```\n\nNext I can run `cargo test --release` to verify concurrent writers across 1,234,567 rows.";

/// `sampleMessages` as the updates a bridge would replay.
fn sample_updates() -> Vec<AcpUpdate> {
    vec![
        AcpUpdate::UserMessage { text: USER_1.into() },
        AcpUpdate::ThoughtChunk { text: "Checking src/db/writer.rs first to see how connections are opened. If busy_timeout is unset, concurrent writers fail immediately with SQLITE_BUSY. Enabling PRAGMA journal_mode=WAL and batching per 250ms tick will fix contention.".into() },
        tool("tc-1", "Read src/db/writer.rs", Some("read"), Some("path: src/db/writer.rs (lines 1-92)"), Some("Opened Connection::open(path) without WAL pragma or busy_timeout."), None),
        tool("tc-2", "Edit src/db/writer.rs", Some("edit"), Some("Enable WAL mode, synchronous=NORMAL, busy_timeout(5000ms), and transactional flush."), Some("Updated 24 lines in src/db/writer.rs"), None),
        tool("tc-sub", "Sub-agent (Explore): find other writers of the metrics table", Some("agent"), Some("{\"description\":\"find other writers of the metrics table\",\"subagent_type\":\"Explore\"}"), None, None),
        AcpUpdate::SubagentMessage { parent_id: "tc-sub".into(), text: "Only src/db/writer.rs and src/bin/backfill.rs write to `metrics`; backfill already uses one transaction.".into() },
        tool("tc-sub-1", "Grep: INSERT INTO metrics in src", None, None, Some("2 files"), Some("tc-sub")),
        tool("tc-sub-2", "Glob: src/**/*.rs", None, None, Some("14 files"), Some("tc-sub")),
        AcpUpdate::AgentChunk { text: ASSISTANT_1.into() },
    ]
}

fn history(updates: Vec<AcpUpdate>, session: &str, streaming: bool) -> ServerEvent {
    ServerEvent::History { session_id: session.into(), updates, streaming: Some(streaming) }
}

fn permission_json(v: Value) -> ServerEvent {
    ServerEvent::PermissionRequest(Box::new(serde_json::from_value::<Permission>(v).unwrap_or_default()))
}

const VISUAL_RUST: &str = r#"// SQLite WAL batch writer for metrics-collector
use rusqlite::{params, Connection, Result};
use std::time::{Duration, Instant};

pub const DEFAULT_BUSY_TIMEOUT_MS: u64 = 5000;
pub const MAX_BATCH_ROWS: usize = 2048;

#[derive(Debug, Clone)]
pub struct MetricRow {
  pub session_id: String,
  pub timestamp_ms: i64,
  pub input_tokens: u64,
  pub output_tokens: u64,
}

pub fn open_writer(path: &str) -> Result<Connection> {
  let conn = Connection::open(path)?;
  conn.execute_batch("
    PRAGMA journal_mode = WAL;
    PRAGMA synchronous = NORMAL;
    PRAGMA busy_timeout = 5000;
    PRAGMA temp_store = MEMORY;
  ")?;
  Ok(conn)
}

pub fn flush_batch(conn: &mut Connection, rows: &[MetricRow]) -> Result<Duration> {
  let started = Instant::now();
  let tx = conn.transaction()?;
  {
    let mut stmt = tx.prepare_cached(
      "INSERT INTO metrics (session_id, ts, in_tok, out_tok) VALUES (?1, ?2, ?3, ?4)",
    )?;
    for row in rows.iter().take(MAX_BATCH_ROWS) {
      stmt.execute(params![row.session_id, row.timestamp_ms, row.input_tokens, row.output_tokens])?;
    }
  }
  tx.commit()?;
  Ok(started.elapsed())
}
"#;

const SHELL_LINES: &[&str] = &[
    "\x1b[38;2;222;231;248m~/db\x1b[38;2;180;198;235m · Git main (~) · Rust \x1b[38;2;111;214;244m❯\x1b[0m pwd",
    "/home/naron/db",
    "\x1b[38;2;222;231;248m~/db\x1b[38;2;180;198;235m · Git main (~) · Rust \x1b[38;2;111;214;244m❯\x1b[0m ls",
    "Cargo.lock  Cargo.toml  README.md  src  tests",
    "\x1b[38;2;222;231;248m~/db\x1b[38;2;180;198;235m · Git main (~) · Rust \x1b[38;2;111;214;244m❯\x1b[0m ",
];

fn build(state: &str, now: f64) -> Snapshot {
    let sessions = sample_sessions(now);
    let first = sessions[0]["id"].as_str().unwrap_or_default().to_owned();
    let mut s = Snapshot {
        status: Status::Connected,
        error: None,
        target: TargetKind::Phone,
        tab: ViewTab::Chat,
        sessions,
        active_session: Some(first.clone()),
        chat: vec![history(sample_updates(), &first, false)],
        backend: None,
        terminal: None,
        editing_file: None,
        limits: json!({}),
    };
    // The plan (steps) arrives as an update after the history.
    let plan = ServerEvent::Update { session_id: first.clone(), update: AcpUpdate::Plan { entries: sample_steps() } };
    match state {
        "empty" => {
            s.sessions.clear();
            s.active_session = None;
            s.chat.clear();
        }
        "setup" | "setup-phone" | "setup-phone-agent" | "setup-phone-agent-picked" | "setup-phone-install-many" | "setup-phone-termux" | "setup-phone-access" | "setup-phone-configure" | "setup-phone-bridge" | "setup-phone-installing" | "setup-phone-failed" | "setup-phone-storage" | "setup-phone-install" | "setup-phone-signin" | "setup-phone-ready" | "setup-computer" | "setup-computer-scanning" | "setup-computer-connecting" | "setup-computer-denied" | "setup-computer-invalid" | "setup-computer-unreachable" | "setup-computer-advanced" | "setup-computer-help" | "setup-api" | "setup-api-testing" | "setup-api-failed" | "setup-api-ready" | "not-set-up" => {
            s.status = Status::NotSetUp;
            s.backend = Some(Backend::Claude);
            s.sessions.clear();
            s.active_session = None;
            s.chat.clear();
        }
        "loading" => {
            s.status = Status::StartingTermux;
            s.chat.clear();
        }
        "error" => {
            s.status = Status::Offline;
            s.error = Some("Could not reach naron bridge at http://127.0.0.1:8787. Start Termux or run naron-start-bridge, then retry.".into());
        }
        "permission" => {
            s.target = TargetKind::Pc;
            s.chat = vec![history(sample_updates(), &first, true), plan];
            s.chat.push(permission_json(json!({
                "rpcId": 42, "sessionId": first, "createdAt": now,
                "toolCall": {"toolCallId": "tc-3", "title": "Run shell command: cargo test --release --test sqlite_concurrency",
                    "kind": "execute", "rawInput": {"command": "cargo test --release --test sqlite_concurrency"}},
                "options": [
                    {"optionId": "allow_once", "name": "Allow once", "kind": "allow_once"},
                    {"optionId": "allow_always", "name": "Always allow", "kind": "allow_always"},
                    {"optionId": "reject_once", "name": "Deny", "kind": "reject_once"}]
            })));
        }
        "question" => {
            s.backend = Some(Backend::Claude);
            s.chat = vec![history(sample_updates(), &first, true), plan];
            s.chat.push(permission_json(json!({
                "rpcId": "demo-q", "sessionId": first, "kind": "question", "createdAt": now,
                "toolCall": {"title": "Claude has a question"},
                "options": [],
                "questions": [
                    {"question": "Which storage engine should the collector use?", "header": "Storage",
                     "options": [{"label": "SQLite WAL", "description": "Keep the current file, enable WAL + batching"},
                                 {"label": "DuckDB", "description": "Columnar, better for the analytics queries"}]},
                    {"question": "Which checks should run after the change?", "header": "Checks", "multiSelect": true,
                     "options": [{"label": "cargo test"}, {"label": "clippy"}, {"label": "bench"}]}]
            })));
        }
        "launching" => {
            s.target = TargetKind::Pc;
            s.backend = Some(Backend::Local);
            s.chat = vec![
                history(vec![AcpUpdate::UserMessage { text: "Write a function that dedupes metric rows by (session, ts).".into() }], &first, true),
                ServerEvent::Phase { session_id: first.clone(), phase: "launching".into() },
            ];
        }
        "images" => {
            s.backend = Some(Backend::Codex);
            s.chat = vec![history(
                vec![
                    AcpUpdate::UserMessage { text: "Make the sun warmer and give me a tall version for the phone.\n\n![sunrise.png](/demo/sunrise.png)".into() },
                    AcpUpdate::AgentChunk {
                        text: "Both are ready. The wide one keeps your framing:\n\n![Warmer sunrise](/demo/warm.png)\n\nAnd the phone wallpaper:\n\n![Tall sunrise](/demo/tall.png)\n\nThe first draft is gone:\n\n![First draft](/demo/missing.png)".into(),
                    },
                ],
                &first,
                false,
            )];
        }
        "shell" => {
            s.tab = ViewTab::Shell;
            s.chat.push(plan);
            s.terminal = Some(SHELL_LINES.join("\r\n"));
        }
        "files" => {
            s.tab = ViewTab::Files;
            s.chat.push(plan);
        }
        "git" | "git-issues" | "git-prs" | "git-none" | "git-issue" | "git-pr" => {
            s.tab = ViewTab::Git;
            s.chat.push(plan);
        }
        "editor-home" => {
            s.tab = ViewTab::Editor;
            s.chat.push(plan);
        }
        "visual" => {
            s.tab = ViewTab::Editor;
            s.chat.push(plan);
            s.editing_file = Some(("/data/data/com.termux/files/home/projects/metrics-collector/src/db/writer.rs".into(), VISUAL_RUST.into()));
        }
        "limit" | "warn" => {
            let hit = state == "limit";
            s.backend = Some(Backend::Claude);
            s.sessions[0]["backend"] = json!("claude");
            s.sessions[0]["model"] = json!("claude-opus-5-6");
            s.sessions[0]["usage"] = json!({
                "inputTokens": 48210, "outputTokens": 2210, "cacheReadTokens": 40100, "contextWindow": 200000,
                "totalInputTokens": 61200, "totalOutputTokens": 9400, "totalCacheReadTokens": 310000, "turns": 7});
            s.chat.push(plan);
            let mins = if hit { 72.0 } else { 95.0 };
            s.limits = json!({"claude": {
                "pct5h": if hit { 1.0 } else { 0.93 }, "pct7d": if hit { 0.71 } else { 0.64 },
                "exact": true, "exact5h": true, "exact7d": true,
                "resets5hAt": now + mins * 60_000.0, "resets7dAt": now + 3.0 * 86_400_000.0,
                "limitHit": hit, "limitResetsAt": if hit { json!(now + 72.0 * 60_000.0) } else { Value::Null },
                "limitMessage": if hit { "Claude usage limit reached" } else { "" }}});
        }
        _ => {
            // populated
            s.chat.push(plan);
            s.limits = json!({
                "agy": {"pct5h": 0.08, "pct7d": 0.03, "tokens5h": 1200000, "tokens7d": 3600000, "exact": false, "exact5h": false, "exact7d": false},
                "claude": {"pct5h": null, "pct7d": null, "tokens5h": 420000, "tokens7d": 2100000, "exact": false, "exact5h": false, "exact7d": false},
                "codex": {"pct5h": null, "pct7d": null, "exact": false, "exact5h": false, "exact7d": false}
            });
        }
    }
    s
}

fn version_info(target: TargetKind) -> Value {
    let mut v = json!({
        "appVersion": env!("CARGO_PKG_VERSION"), "appBuildTag": concat!(env!("CARGO_PKG_VERSION"), "-demo"),
        "bridgeVersion": "2.1.0", "bridgeCompat": crate::version::BRIDGE_COMPAT, "bridgeBuildTag": "2.1.0-demo",
        "hostKind": "termux", "nodeVersion": "v22.14.0", "termuxVersion": "0.118.1", "termuxSetupVersion": "2.1.0",
        "agents": {
            "agy": {"installed": true, "version": "2.4.1"},
            "claude": {"installed": true, "version": "2.1.112"},
            "codex": {"installed": true, "version": "0.25.0"},
            "local": {"installed": false, "version": null}},
        "editors": {"micro": "2.0.14"}});
    if target == TargetKind::Pc {
        v["agents"]["local"] = json!({"installed": true, "version": "ollama 0.6.2 · coder 0.2.0"});
        v["hostKind"] = json!("pc");
        v["termuxVersion"] = Value::Null;
        v["termuxSetupVersion"] = json!("win32/x64");
    }
    v
}

impl NaronApp {
    /// The app showing a demo state (no bridge): `#state=...` of the web UI.
    pub fn with_demo(cc: &eframe::CreationContext<'_>, opts: DemoOptions) -> Self {
        let now = now_ms();
        let mut snap = build(&opts.state, now);
        let mut settings = Settings { agent: opts.agent.or(snap.backend).unwrap_or(Backend::Agy), ..Settings::default() };
        if let Some(t) = opts.target {
            snap.target = t;
        }
        if settings.agent == Backend::Local {
            snap.target = TargetKind::Pc; // Local LLM only runs on the PC
        }
        settings.active_target = if snap.target == TargetKind::Pc { crate::settings::PC_ID } else { crate::settings::PHONE_ID }.into();
        if let Some(t) = opts.theme {
            settings.theme = t;
        }
        if let Some(f) = opts.font {
            settings.font = f;
        }
        if let Some(fast) = opts.fast {
            settings.effects = if fast { "fast" } else { "full" }.into();
        }
        let mut app = Self::with_settings(cc, settings, None);
        app.demo_clock = opts.time;

        // The connection: what `bridge:hello` carries.
        let mut available: HashMap<Backend, bool> = Backend::ALL.into_iter().map(|b| (b, true)).collect();
        for b in &opts.unavailable {
            available.insert(*b, false);
        }
        let sessions: Vec<SessionMeta> = serde_json::from_value(Value::Array(snap.sessions.clone())).unwrap_or_default();
        let limits = snap.limits.as_object().map_or_else(HashMap::new, |o| {
            o.iter().filter_map(|(k, l)| Some((Backend::parse(k)?, serde_json::from_value(l.clone()).ok()?))).collect()
        });
        let hello = Hello {
            filename_colors: json!({
                "ezaColors": "di=1;36:*.rs=33:im=92",
                "lsColors": "di=1;34:ex=1;32:ln=36:*.toml=33:*.md=3;38;5;114"
            }),
            shell: String::new(),
            version: "2.1.0".into(),
            platform: if snap.target == TargetKind::Pc { "win32" } else { "android" }.into(),
            host: String::new(),
            multiple_shells: true,
            prompt_queue: true,
            features: vec!["images".into(), "news".into(), "tasks".into(), "programs".into()],
            sessions: sessions.clone(),
            pending_permissions: Vec::new(),
            limits,
            models: HashMap::from([(Backend::Agy, sample_agy_models())]),
            available,
            auth_status: HashMap::new(),
            version_info: Some(version_info(snap.target)),
            pairing: None,
            sync_defaults: None,
            ..Default::default()
        };
        let target = app.settings.active().clone();
        app.conn.demo_set(snap.status, hello.clone(), snap.error.clone(), &target);
        app.conn.news = sample_news();
        app.conn.news_known = true;
        if let Some(seconds) = opts.letter {
            app.open_letter(&cc.egui_ctx);
            if let Some(view) = &mut app.letter {
                view.frozen = Some(seconds).filter(|s| *s >= 0.0);
            }
        }
        if let Some(seconds) = opts.recap {
            let view = crate::recap::RecapView::demo(Some(seconds).filter(|s| *s >= 0.0));
            app.recap = Some(view);
        }
        let events = [ClientEvent::Event { event: ServerEvent::Hello(Box::new(hello)), req_id: None }];
        app.settings_live.ingest(&events);
        app.editor.ingest(&events);

        if opts.state == "images" {
            app.composer.attachments.demo_add("sunrise.png", false);
            app.composer.attachments.demo_add("Screenshot_20261217-160233_Gallery.png", true);
        }

        // The selected session and its chat.
        app.active_session = snap.active_session.clone();
        if let Some(id) = &snap.active_session {
            let mut events = std::mem::take(&mut snap.chat);
            if opts.perf_stream {
                // ~80 messages of history (`perf=stream` in the web); the token stream isn't simulated.
                let base = sample_updates();
                let updates: Vec<AcpUpdate> = (0..40).flat_map(|_| base.iter().cloned()).collect();
                events.insert(0, history(updates, id, false));
            }
            let meta = sessions.iter().find(|m| &m.id == id);
            let backend = meta.map_or(Backend::Agy, SessionMeta::backend);
            app.chat.demo_load(app.conn.origin, id, backend, meta.and_then(|m| m.usage.clone()), &events);
        }

        // Tab content.
        app.active_tab = snap.tab;
        if let Some(text) = &snap.terminal {
            app.shells.active(false).0.demo_feed(text.as_bytes());
            app.agent_term.demo_feed(b"");
        }
        if let Some((path, content)) = &snap.editing_file {
            let mode = if opts.editor_hex {
                EditorMode::Hex
            } else if opts.editor_diff {
                EditorMode::Diff
            } else {
                EditorMode::Visual
            };
            app.editor.demo_open(path, mode, content);
            app.editor.demo_tools(&opts.editor_bar);
        } else if matches!(snap.tab, ViewTab::Files | ViewTab::Editor) {
            app.editor.initialized_browser_demo();
        }
        if snap.tab == ViewTab::Git {
            app.git_chart.load_demo();
            app.git_forge.forge.load_demo(matches!(opts.state.as_str(), "git-issue" | "git-pr"));
            if opts.state == "git-none" {
                app.git_forge.forge.load_empty_demo();
            }
            app.git_forge.forge.view = match opts.state.as_str() {
                "git-issues" | "git-issue" => crate::forge::View::Issues,
                "git-prs" | "git-pr" | "git-none" => crate::forge::View::Pulls,
                _ => crate::forge::View::Chart,
            };
        }

        match opts.open {
            Some(DemoOpen::Drawer) => app.drawer_open = true,
            Some(DemoOpen::Settings) => app.open_settings(opts.settings_tab.unwrap_or(SettingsTab::Accounts)),
            Some(DemoOpen::Skills) => {
                app.composer.show_skills = true;
                app.composer.skills = serde_json::from_value(json!([
                    {"name":"handoff", "description":"Continue this work in another session. Includes the project state and next steps.", "path":"/project/.claude/skills/handoff/SKILL.md", "project":true},
                    {"name":"music", "description":"Compose and render a soundtrack, loop, jingle or stem.", "path":"/home/user/.claude/skills/music/SKILL.md", "project":false},
                    {"name":"zimage", "description":"Generate images locally with Z-Image Turbo.", "path":"/home/user/.claude/skills/zimage/SKILL.md", "project":false}
                ])).unwrap_or_default();
            }
            Some(DemoOpen::Changes) => app.open_changes(),
            Some(DemoOpen::Suggestions) => app.shells.active(false).0.demo_suggestions(),
            Some(DemoOpen::Speech) => app.voice.speech = crate::voice::speech::SpeechPanel::demo(),
            Some(DemoOpen::Tasks) => app.tasks = crate::tasks::TasksPanel::demo(false),
            Some(DemoOpen::TasksEmpty) => app.tasks = crate::tasks::TasksPanel::demo(true),
            Some(DemoOpen::Listening) => app.voice = crate::voice::Voice::demo(Some(""), app.demo_clock.unwrap_or_default().into()),
            Some(DemoOpen::Dictated) => app.voice = crate::voice::Voice::demo(Some("Look at the parser again, the second test still fails when the file ends inside a quoted string, and then run the whole suite and tell me what is left to fix"), app.demo_clock.unwrap_or_default().into()),
            Some(DemoOpen::Speaking) => {
                app.voice = crate::voice::Voice::demo(None, app.demo_clock.unwrap_or_default().into());
                app.settings.read_aloud = true;
            }
            Some(DemoOpen::Usage) => {
                app.analytics = crate::analytics::UsageAnalytics::demo();
                app.settings.agents.usage_budgets = ["1.3M", "10M", "450k", "10M"].map(str::to_owned);
            }
            None => {
                if let Some(tab) = opts.settings_tab {
                    app.open_settings(tab);
                }
            }
        }
        if snap.status == Status::NotSetUp {
            app.demo_setup(&opts.state);
        }
        if opts.acrux && let Some(sheet) = app.sheet.as_mut() {
            sheet.acrux_checked = true;
            sheet.acrux_available = true;
        }
        app
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_web_hash() {
        let o = DemoOptions::from_hash("#state=Populated&agent=claude&open=drawer&theme=light-color&unavailable=agy,codex&effects=fast").unwrap();
        assert_eq!(o.state, "populated");
        assert_eq!(o.agent, Some(Backend::Claude));
        assert_eq!(o.open, Some(DemoOpen::Drawer));
        assert_eq!(o.theme, Some(ThemeMode::LightColor));
        assert_eq!(o.unavailable, vec![Backend::Agy, Backend::Codex]);
        assert_eq!(o.fast, Some(true));
        assert!(DemoOptions::from_hash("agent=agy").is_none());
    }

    #[test]
    fn every_state_builds() {
        for s in ["populated", "empty", "loading", "error", "permission", "question", "launching", "shell", "files", "editor-home", "visual", "limit", "warn", "setup", "setup-api-ready", "not-set-up"] {
            let snap = build(s, 1.0e12);
            assert_eq!(snap.sessions.is_empty(), s == "empty" || snap.status == Status::NotSetUp, "{s}");
        }
    }
}
