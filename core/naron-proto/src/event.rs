//! Server -> client messages.

use crate::sync::*;
use crate::types::{Backend, Limits, ModelInfo, Permission, PlanEntry, SessionMeta, Usage};
use serde_json::Value;
use std::collections::HashMap;

/// One `acp:update.update`, by `sessionUpdate` kind.
#[derive(Debug, Clone, PartialEq)]
pub enum AcpUpdate {
    /// History replay only (live turns announce themselves with `acp:prompt_started`).
    UserMessage { text: String },
    AgentChunk { text: String },
    ThoughtChunk { text: String },
    /// `tool_call` (create) and `tool_call_update` share one shape; absent fields are `None`.
    ToolCall {
        id: String,
        create: bool,
        title: Option<String>,
        kind: Option<String>,
        status: Option<String>,
        raw_input: Option<Value>,
        raw_output: Option<Value>,
        parent_id: Option<String>,
    },
    SubagentMessage { parent_id: String, text: String },
    Plan { entries: Vec<PlanEntry> },
    /// Files the turn's shell commands changed (absolute paths).
    FilesChanged { files: Vec<String> },
    /// Kinds a chat doesn't use (`available_commands_update`, ...).
    Other { kind: String },
}

impl AcpUpdate {
    pub fn parse(u: &Value) -> AcpUpdate {
        let s = |k: &str| u.get(k).and_then(Value::as_str).map(str::to_owned);
        let content_text = || u.get("content").map(content_text).unwrap_or_default();
        let kind = s("sessionUpdate").unwrap_or_default();
        match kind.as_str() {
            "user_message" | "user_message_chunk" => AcpUpdate::UserMessage { text: content_text() },
            "agent_message_chunk" => AcpUpdate::AgentChunk { text: content_text() },
            "agent_thought_chunk" => AcpUpdate::ThoughtChunk { text: content_text() },
            "tool_call" | "tool_call_update" => AcpUpdate::ToolCall {
                id: s("toolCallId").unwrap_or_default(),
                create: kind == "tool_call",
                title: s("title"),
                kind: s("kind"),
                status: s("status"),
                raw_input: u.get("rawInput").filter(|v| !v.is_null()).cloned(),
                raw_output: u.get("rawOutput").filter(|v| !v.is_null()).cloned(),
                parent_id: s("parentToolCallId"),
            },
            "subagent_message" => AcpUpdate::SubagentMessage { parent_id: s("parentToolCallId").unwrap_or_default(), text: content_text() },
            "files_changed" => AcpUpdate::FilesChanged { files: u.get("files").and_then(|f| serde_json::from_value(f.clone()).ok()).unwrap_or_default() },
            "plan" => AcpUpdate::Plan { entries: u.get("entries").and_then(|e| serde_json::from_value(e.clone()).ok()).unwrap_or_default() },
            _ => AcpUpdate::Other { kind },
        }
    }
}

/// Text of an ACP `content` value: `{text}`, a string, or an array of content blocks.
pub fn content_text(c: &Value) -> String {
    match c {
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().map(content_text).collect::<Vec<_>>().join(""),
        Value::Object(o) => o.get("text").and_then(Value::as_str).map(str::to_owned).unwrap_or_default(),
        _ => String::new(),
    }
}

/// The `bridge:hello` snapshot (only what a client needs).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Hello {
    pub filename_colors: Value,
    pub version: String,
    pub platform: String,
    pub multiple_shells: bool,
    /// Name of the host's default shell (`fish`, `zsh`…); empty from older bridges.
    pub shell: String,
    /// Prompts sent during a turn are queued (older bridges would run them over it).
    pub prompt_queue: bool,
    /// Optional capabilities the host lists (`flow`: pause, resend, rollover, autoresume, unread;
    /// `bridge/session-flow.mjs`). Empty from older bridges and from Acrux.
    pub features: Vec<String>,
    /// A pause checkpoint is waiting for `/unpause` (`flowPaused`).
    pub flow_paused: bool,
    /// The host resumes interrupted turns by itself (`flowAutoresume`).
    pub flow_autoresume: bool,
    pub host: String,
    pub sessions: Vec<SessionMeta>,
    pub pending_permissions: Vec<Permission>,
    pub limits: HashMap<Backend, Limits>,
    pub models: HashMap<Backend, Vec<ModelInfo>>,
    /// Which agents are usable here (`agyAvailable`, ...).
    pub available: HashMap<Backend, bool>,
    /// Which agents are signed in (`authStatus`).
    pub auth_status: HashMap<Backend, bool>,
    /// Detected app/bridge/Termux/CLI version snapshot (`versionInfo`).
    pub version_info: Option<Value>,
    /// Reachable pairing metadata (`pairing`: `pairingUri`, `primaryUrl`, `isLan`, `token`).
    pub pairing: Option<Value>,
    /// What the bridge has stored for cloud/setup sync (`syncDefaults`).
    pub sync_defaults: Option<SyncDefaults>,
}

/// A server -> client message.
#[derive(Debug, Clone, PartialEq)]
pub enum ServerEvent {
    Hello(Box<Hello>),
    Sessions(Vec<SessionMeta>),
    SessionCreated(SessionMeta),
    SessionRenamed(SessionMeta),
    SessionsDeleted(Vec<String>),
    PromptStarted { session_id: String, text: String },
    /// The session's prompts still waiting for the agent, oldest first.
    Queue { session_id: String, queued: Vec<String>, edit_ids: Vec<Option<String>> },
    QueueEditResult { error: Option<String> },
    Phase { session_id: String, phase: String },
    Update { session_id: String, update: AcpUpdate },
    PromptFinished { session_id: String, stop_reason: String },
    PermissionRequest(Box<Permission>),
    PermissionResolved { rpc_id: Value },
    SessionUsage { session_id: String, usage: Usage },
    UsageLimits(HashMap<Backend, Limits>),
    Models { backend: Backend, models: Vec<ModelInfo> },
    /// Reply to `session:history`: the raw `update` objects, oldest first.
    History { session_id: String, updates: Vec<AcpUpdate>, streaming: Option<bool> },
    Error { message: String },
    Restarting,
    /// `auth:status` reply.
    AuthStatus(AuthStatus),
    /// `auth:done`: sign-in finished; carries the refreshed status when present.
    AuthDone { ok: bool, auth_status: Option<AuthStatus> },
    /// `bridge:pairing_info` reply.
    PairingInfo(Box<PairingInfo>),
    /// `bridge:update_started` reply to `bridge:update_files` (the bridge then restarts).
    BridgeUpdateStarted { written: u32, build_tag: String },
    /// `claude:rc_status` (reply and broadcast).
    ClaudeRc(ClaudeRcStatus),
    /// `setup:accepted`: an install/update request was accepted (progress arrives as broadcasts).
    SetupAccepted,
    /// `setup:started` broadcast.
    SetupStarted(SetupStarted),
    /// `setup:log` broadcast: raw output chunk.
    SetupLog { text: String },
    /// `setup:done` broadcast.
    SetupDone(SetupDone),
    /// `sync:result` (setup sync status/pull/push).
    SyncResult(SyncResult),
    /// `sync:branch_result`.
    SyncBranchResult(SyncBranchResult),
    /// `sync:configured`.
    SyncConfigured(Box<SyncConfigured>),
    /// `sync:all_result` (reply to `sync:all`).
    SyncAllResult(SyncReport),
    /// `sync:auto_report` broadcast (background auto-sync finished; show `summary`).
    SyncAutoReport(SyncReport),
    /// `config_host:result` (reply to `config_host:push` / `config_host:pull`).
    ConfigHostResult(ConfigHostResult),
    /// `cloud:inited`.
    CloudInited(CloudInited),
    /// `cloud:result` (status/sync).
    CloudResult(CloudResult),
    /// `cloud:list` reply.
    CloudList(Vec<CloudConversationMeta>),
    /// `cloud:saved`.
    CloudSaved(Box<CloudSaved>),
    /// `cloud:loaded` (a missing id is a `bridge:error` instead).
    CloudLoaded(Box<CloudConversation>),
    /// Anything else (kept for request replies and future use).
    Other { kind: String, value: Value },
}

fn limits_map(v: Option<&Value>) -> HashMap<Backend, Limits> {
    let mut out = HashMap::new();
    if let Some(Value::Object(o)) = v {
        for (k, l) in o {
            if let (Some(b), Ok(l)) = (Backend::parse(k), serde_json::from_value::<Limits>(l.clone())) {
                out.insert(b, l);
            }
        }
    }
    out
}

impl ServerEvent {
    /// Parses one message; `None` for things that aren't JSON objects with a `type`.
    pub fn parse(v: &Value) -> Option<ServerEvent> {
        let kind = v.get("type")?.as_str()?;
        let s = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default().to_owned();
        let de = |k: &str| v.get(k).cloned().unwrap_or(Value::Null);
        Some(match kind {
            "bridge:hello" => {
                let models = match v.get("availableModelsByBackend") {
                    Some(Value::Object(o)) => o
                        .iter()
                        .filter_map(|(k, m)| Some((Backend::parse(k)?, serde_json::from_value(m.clone()).unwrap_or_default())))
                        .collect(),
                    _ => HashMap::new(),
                };
                let available = Backend::ALL
                    .into_iter()
                    .filter_map(|b| Some((b, v.get(format!("{}Available", b.as_str()))?.as_bool()?)))
                    .collect();
                let limits_v = v.get("usageLimits").map(|l| l.get("limits").unwrap_or(l));
                let auth_status = match v.get("authStatus") {
                    Some(Value::Object(o)) => o
                        .iter()
                        .filter_map(|(k, b)| Some((Backend::parse(k)?, b.as_bool()?)))
                        .collect(),
                    _ => HashMap::new(),
                };
                ServerEvent::Hello(Box::new(Hello {
                    filename_colors: de("filenameColors"),
                    version: s("version"),
                    platform: s("platform"),
                    multiple_shells: v["multipleShells"].as_bool().unwrap_or_default(),
                    shell: s("shell"),
                    prompt_queue: v["promptQueue"].as_bool().unwrap_or_default(),
                    features: serde_json::from_value(de("features")).unwrap_or_default(),
                    flow_paused: v["flowPaused"].as_bool().unwrap_or_default(),
                    flow_autoresume: v["flowAutoresume"].as_bool().unwrap_or_default(),
                    host: s("host"),
                    sessions: serde_json::from_value(de("sessions")).unwrap_or_default(),
                    pending_permissions: serde_json::from_value(de("pendingPermissions")).unwrap_or_default(),
                    limits: limits_map(limits_v),
                    models,
                    available,
                    auth_status,
                    version_info: v.get("versionInfo").filter(|x| !x.is_null()).cloned(),
                    pairing: v.get("pairing").filter(|x| !x.is_null()).cloned(),
                    sync_defaults: v.get("syncDefaults").and_then(|d| serde_json::from_value(d.clone()).ok()),
                }))
            }
            "sessions:list" => ServerEvent::Sessions(serde_json::from_value(de("sessions")).unwrap_or_default()),
            "session:created" => ServerEvent::SessionCreated(serde_json::from_value(de("session")).unwrap_or_default()),
            "session:renamed" => ServerEvent::SessionRenamed(serde_json::from_value(de("session")).ok()?),
            "session:deleted" => ServerEvent::SessionsDeleted(serde_json::from_value(de("sessionIds")).ok()?),
            "acp:prompt_started" => ServerEvent::PromptStarted { session_id: s("sessionId"), text: s("text") },
            "acp:queue" => ServerEvent::Queue {
                session_id: s("sessionId"),
                queued: serde_json::from_value(de("queued")).unwrap_or_default(),
                edit_ids: serde_json::from_value(de("queuedEditIds")).unwrap_or_default(),
            },
            "session:edit_queued_result" => ServerEvent::QueueEditResult { error: v["error"].as_str().map(str::to_owned) },
            "acp:phase" => ServerEvent::Phase { session_id: s("sessionId"), phase: s("phase") },
            "acp:update" => ServerEvent::Update { session_id: s("sessionId"), update: AcpUpdate::parse(v.get("update")?) },
            "acp:prompt_finished" => ServerEvent::PromptFinished { session_id: s("sessionId"), stop_reason: s("stopReason") },
            "acp:permission_request" => ServerEvent::PermissionRequest(Box::new(serde_json::from_value(de("permission")).ok()?)),
            "acp:permission_resolved" => ServerEvent::PermissionResolved { rpc_id: de("rpcId") },
            "session:usage" => ServerEvent::SessionUsage { session_id: s("sessionId"), usage: serde_json::from_value(de("usage")).unwrap_or_default() },
            "usage:limits" => ServerEvent::UsageLimits(limits_map(v.get("limits").map(|l| l.get("limits").unwrap_or(l)))),
            "models:list" => ServerEvent::Models {
                backend: Backend::parse(&s("backend")).unwrap_or_default(),
                models: serde_json::from_value(de("models")).unwrap_or_default(),
            },
            "session:history" => ServerEvent::History {
                session_id: s("sessionId"),
                streaming: v.get("streaming").and_then(Value::as_bool),
                updates: v
                    .get("events")
                    .and_then(Value::as_array)
                    .map(|evs| evs.iter().filter_map(|e| e.get("update")).map(AcpUpdate::parse).collect())
                    .unwrap_or_default(),
            },
            "bridge:error" => ServerEvent::Error { message: s("message") },
            "bridge:restarting" => ServerEvent::Restarting,
            "auth:status" => ServerEvent::AuthStatus(serde_json::from_value(de("authStatus")).unwrap_or_default()),
            "auth:done" => ServerEvent::AuthDone {
                ok: v.get("ok").and_then(Value::as_bool).unwrap_or(false),
                auth_status: v.get("authStatus").and_then(|a| serde_json::from_value(a.clone()).ok()),
            },
            "bridge:pairing_info" => ServerEvent::PairingInfo(Box::new(serde_json::from_value(de("pairing")).ok()?)),
            "bridge:update_started" => ServerEvent::BridgeUpdateStarted {
                written: v.get("written").and_then(Value::as_u64).unwrap_or(0) as u32,
                build_tag: s("buildTag"),
            },
            "claude:rc_status" => ServerEvent::ClaudeRc(serde_json::from_value(de("rc")).unwrap_or_default()),
            "setup:accepted" => ServerEvent::SetupAccepted,
            "setup:started" => ServerEvent::SetupStarted(SetupStarted {
                target: Backend::parse(&s("target")),
                update: v.get("update").and_then(Value::as_bool).unwrap_or(false),
            }),
            "setup:log" => ServerEvent::SetupLog { text: s("text") },
            "setup:done" => {
                let target = Backend::parse(&s("target")).unwrap_or_default();
                ServerEvent::SetupDone(SetupDone {
                    target,
                    ok: v.get("ok").and_then(Value::as_bool).unwrap_or(false),
                    exit_code: v.get("exitCode").and_then(Value::as_i64),
                    available: v.get(format!("{}Available", target.as_str())).and_then(Value::as_bool),
                })
            }
            "sync:result" => ServerEvent::SyncResult(serde_json::from_value(v.clone()).ok()?),
            "sync:branch_result" => ServerEvent::SyncBranchResult(serde_json::from_value(v.clone()).ok()?),
            "sync:configured" => ServerEvent::SyncConfigured(Box::new(serde_json::from_value(v.clone()).ok()?)),
            "sync:all_result" => ServerEvent::SyncAllResult(serde_json::from_value(v.clone()).ok()?),
            "sync:auto_report" => ServerEvent::SyncAutoReport(serde_json::from_value(v.clone()).ok()?),
            "config_host:result" => ServerEvent::ConfigHostResult(serde_json::from_value(v.clone()).ok()?),
            "cloud:inited" => ServerEvent::CloudInited(serde_json::from_value(v.clone()).ok()?),
            "cloud:result" => ServerEvent::CloudResult(serde_json::from_value(v.clone()).ok()?),
            "cloud:list" => ServerEvent::CloudList(serde_json::from_value(de("conversations")).unwrap_or_default()),
            "cloud:saved" => ServerEvent::CloudSaved(Box::new(serde_json::from_value(v.clone()).ok()?)),
            "cloud:loaded" => ServerEvent::CloudLoaded(Box::new(serde_json::from_value(de("conversation")).ok()?)),
            other => ServerEvent::Other { kind: other.to_owned(), value: v.clone() },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_the_chat_stream() {
        let e = ServerEvent::parse(&json!({"type": "acp:update", "sessionId": "claude-1", "update": {"sessionUpdate": "agent_message_chunk", "content": {"type": "text", "text": "Hi"}}})).unwrap();
        assert_eq!(e, ServerEvent::Update { session_id: "claude-1".into(), update: AcpUpdate::AgentChunk { text: "Hi".into() } });
        let e = ServerEvent::parse(&json!({"type": "acp:update", "sessionId": "c", "update": {"sessionUpdate": "tool_call_update", "toolCallId": "t1", "status": "completed", "rawOutput": [{"type": "text", "text": "ok"}]}})).unwrap();
        let ServerEvent::Update { update: AcpUpdate::ToolCall { create, title, raw_output, .. }, .. } = e else { panic!() };
        assert!(!create && title.is_none() && raw_output.is_some());
    }

    #[test]
    fn parses_hello() {
        let e = ServerEvent::parse(&json!({
            "type": "bridge:hello", "version": "1.2.0", "platform": "android",
            "claudeAvailable": true, "codexAvailable": false,
            "sessions": [{"id": "claude-1", "title": "A"}],
            "pendingPermissions": [{"rpcId": "r", "sessionId": "claude-1"}],
            "usageLimits": {"limits": {"claude": {"pct5h": 0.5}}, "updatedAt": 1},
            "availableModelsByBackend": {"claude": [{"id": "claude-sonnet-5-5", "name": "Sonnet"}]}
        }))
        .unwrap();
        let ServerEvent::Hello(h) = e else { panic!() };
        assert_eq!(h.sessions.len(), 1);
        assert_eq!(h.pending_permissions.len(), 1);
        assert_eq!(h.limits[&Backend::Claude].pct5h, Some(0.5));
        assert_eq!(h.models[&Backend::Claude][0].id, "claude-sonnet-5-5");
        assert!(!h.available[&Backend::Codex]);
    }

    #[test]
    fn history_and_unknown() {
        let e = ServerEvent::parse(&json!({"type": "session:history", "sessionId": "s", "events": [{"ts": 1, "update": {"sessionUpdate": "user_message", "content": {"text": "hi"}}}]})).unwrap();
        assert_eq!(e, ServerEvent::History { session_id: "s".into(), updates: vec![AcpUpdate::UserMessage { text: "hi".into() }], streaming: None });
        assert!(matches!(ServerEvent::parse(&json!({"type": "auth:started"})), Some(ServerEvent::Other { .. })));
        assert!(ServerEvent::parse(&json!({"no": "type"})).is_none());
    }
}
