//! Background notifications when an agent finishes, asks a question, or requests tool approval
//! while Naron is backgrounded on Android (mobile counterpart to Acrux's `src/orbit/notify.rs`).
//!
//! Invoked directly from `naron-proto`'s background bridge thread (`BridgeClient::connect_with_observer`)
//! so notifications fire even while Android's `GameActivity` UI loop is paused in the background.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use naron_proto::types::display_value;
use naron_proto::{AcpUpdate, Backend, Permission, ServerEvent, SessionMeta};

const SUMMARY_CHARS: usize = 140;
const REPLY_BUF_MAX: usize = 600;
const NOTIF_FINISHED: i32 = 4101;
const NOTIF_APPROVAL: i32 = 4102;
const NOTIF_QUESTION: i32 = 4103;

static ENABLED: AtomicBool = AtomicBool::new(true);

pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub id: i32,
    pub title: String,
    pub body: String,
    /// Where a reply to it goes.
    pub session: String,
}

#[derive(Default)]
struct SessionInfo {
    backend: Backend,
    place: String,
    last_reply: String,
}

#[derive(Default)]
struct State {
    sessions: HashMap<String, SessionInfo>,
    default_backend: Backend,
    /// Sessions that finished a turn or asked something and weren't shown since (the drawer's marker).
    unread: HashSet<String>,
    /// The host keeps the unread marks itself (`flow` feature), so what it reports as read is read.
    flow_host: bool,
    /// Requests nobody answered yet, for a reply from a notification.
    permissions: Vec<Permission>,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

/// The last folder of `cwd`.
pub fn place(cwd: &str) -> String {
    cwd.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Whitespace and markdown marks folded away, cut at [`SUMMARY_CHARS`] characters.
pub fn clip(text: &str) -> String {
    let flat = text
        .lines()
        .map(|line| line.trim().trim_start_matches(['#', '>', '-', '*', ' ']))
        .filter(|line| !line.is_empty() && !line.starts_with("```"))
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['*', '`'], "");
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= SUMMARY_CHARS {
        return flat;
    }
    let cut: String = flat.chars().take(SUMMARY_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

pub(crate) fn agent_label(backend: Backend) -> &'static str {
    match backend {
        Backend::Agy => "Antigravity",
        Backend::Claude => "Claude Code",
        Backend::Codex => "Codex",
        Backend::Kimi => "Kimi",
        Backend::Local => "Local LLM",
    }
}

fn source_label(backend: Backend, place: &str) -> String {
    if place.is_empty() {
        agent_label(backend).to_owned()
    } else {
        format!("{} · {place}", agent_label(backend))
    }
}

/// The host's own mark wins when it keeps one; otherwise only what the events here showed counts.
fn sync_unread(st: &mut State, meta: &SessionMeta) {
    if meta.unread {
        st.unread.insert(meta.id.clone());
    } else if st.flow_host {
        st.unread.remove(&meta.id);
    }
}

/// Whether the drawer marks this session: it finished or asked while it wasn't on screen.
pub fn is_unread(id: &str) -> bool {
    state().lock().is_ok_and(|st| st.unread.contains(id))
}

/// The session is on screen: clears its mark. True if it was marked (the host is told then).
pub fn clear_unread(id: &str) -> bool {
    state().lock().is_ok_and(|mut st| st.unread.remove(id))
}

fn remember_meta(map: &mut HashMap<String, SessionInfo>, meta: &SessionMeta, fallback: Backend) {
    let entry = map.entry(meta.id.clone()).or_insert_with(|| SessionInfo {
        backend: meta.backend.unwrap_or(fallback),
        place: place(&meta.cwd),
        last_reply: String::new(),
    });
    if let Some(b) = meta.backend {
        entry.backend = b;
    }
    if !meta.cwd.is_empty() {
        entry.place = place(&meta.cwd);
    }
}

/// "use Bash: cargo test": what a request asks for, as said aloud.
pub(crate) fn permission_text(perm: &Permission) -> String {
    let title = clip(&perm.tool_call.title);
    let detail = permission_input_summary(perm);
    match (title.is_empty(), detail.is_empty() || detail == title) {
        (false, false) => format!("use {title}: {detail}"),
        (false, true) => format!("use {title}"),
        (true, false) => format!("run {detail}"),
        (true, true) => "use a tool".into(),
    }
}

/// The app's connection, for replies that arrive while its UI sleeps.
static LINK: Mutex<Option<naron_proto::client::Link>> = Mutex::new(None);

pub(crate) fn set_link(link: Option<naron_proto::client::Link>) {
    *LINK.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = link;
}

/// A reply typed or spoken into a notification (also from the car). Whole-phrase commands work
/// as in drive mode. False if it can't be delivered.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
pub fn reply(session: &str, text: &str) -> bool {
    use crate::voice::{car, commands};
    let link = LINK.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let (Some(link), text) = (link, text.trim()) else { return false };
    if text.is_empty() || session.is_empty() {
        return false;
    }
    let (backend, permission) = {
        let Ok(mut st) = state().lock() else { return false };
        let backend = st.sessions.get(session).map_or_else(|| Backend::from_session_id(session), |s| s.backend);
        let permission = st.permissions.iter().position(|p| p.session_id == session);
        let answers = matches!(commands::parse(text), Some(commands::Command::Approve | commands::Command::Deny));
        (backend, permission.filter(|_| answers).map(|i| st.permissions.remove(i)))
    };
    let msg = match (commands::parse(text), permission) {
        (Some(commands::Command::Approve), Some(p)) => car::permission_answer(&p, true),
        (Some(commands::Command::Deny), Some(p)) => car::permission_answer(&p, false),
        (Some(commands::Command::Approve | commands::Command::Deny), None) => None,
        (Some(commands::Command::Stop), _) => Some(naron_proto::request::cancel(session)),
        _ => {
            let settings = crate::platform::data_dir().map(|dir| crate::settings::Settings::load(&dir)).unwrap_or_default();
            Some(car::prompt_request(&settings, session, backend, text))
        }
    };
    msg.is_some_and(|msg| link.send(msg))
}

fn permission_input_summary(perm: &Permission) -> String {
    let Some(raw) = &perm.tool_call.raw_input else {
        return String::new();
    };
    if let Some(obj) = raw.as_object() {
        for key in ["command", "cmd", "file_path", "path", "TargetFile", "CommandLine", "query", "url"] {
            if let Some(v) = obj.get(key).and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
                return clip(v);
            }
        }
    }
    clip(&display_value(raw))
}

fn build_permission_notice(backend: Backend, place: &str, perm: &Permission) -> Notice {
    let is_question = perm.is_question() && !perm.questions.is_empty();
    let src = source_label(backend, place);
    if is_question {
        let body = perm
            .questions
            .first()
            .map(|q| clip(&q.question))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "An agent asked a question.".into());
        Notice {
            id: NOTIF_QUESTION,
            title: format!("{src} has a question"),
            body,
            session: perm.session_id.clone(),
        }
    } else {
        let title = clip(&perm.tool_call.title);
        let detail = permission_input_summary(perm);
        let body = if detail.is_empty() || detail == title {
            title
        } else if title.is_empty() {
            detail
        } else {
            clip(&format!("{title}: {detail}"))
        };
        let body = if body.is_empty() {
            "Approval required to run a tool.".into()
        } else {
            body
        };
        Notice {
            id: NOTIF_APPROVAL,
            title: format!("{src} needs approval"),
            body,
            session: perm.session_id.clone(),
        }
    }
}

/// Pure state update + decision: returns a [`Notice`] when `event` merits a notification.
fn process_event(st: &mut State, event: &ServerEvent) -> Option<Notice> {
    match event {
        ServerEvent::Hello(h) => {
            st.permissions = h.pending_permissions.clone();
            st.flow_host = h.features.iter().any(|f| f == "flow");
            for s in &h.sessions {
                remember_meta(&mut st.sessions, s, st.default_backend);
                sync_unread(st, s);
            }
            None
        }
        ServerEvent::Sessions(list) => {
            for s in list {
                remember_meta(&mut st.sessions, s, st.default_backend);
                sync_unread(st, s);
            }
            None
        }
        ServerEvent::SessionCreated(s) | ServerEvent::SessionRenamed(s) => {
            remember_meta(&mut st.sessions, s, st.default_backend);
            sync_unread(st, s);
            None
        }
        ServerEvent::SessionsDeleted(ids) => {
            for id in ids {
                st.unread.remove(id);
            }
            None
        }
        ServerEvent::Other { kind, value } if kind == "session:unread" => {
            if let Some(id) = value.get("sessionId").and_then(|v| v.as_str()) {
                if value.get("unread").and_then(|v| v.as_bool()).unwrap_or(false) {
                    st.unread.insert(id.to_owned());
                } else {
                    st.unread.remove(id);
                }
            }
            None
        }
        ServerEvent::PromptStarted { session_id, .. } => {
            if let Some(entry) = st.sessions.get_mut(session_id) {
                entry.last_reply.clear();
            }
            None
        }
        ServerEvent::Update { session_id, update } => {
            let entry = st.sessions.entry(session_id.clone()).or_insert_with(|| SessionInfo {
                backend: Backend::from_session_id(session_id),
                place: String::new(),
                last_reply: String::new(),
            });
            match update {
                AcpUpdate::UserMessage { .. } => entry.last_reply.clear(),
                AcpUpdate::AgentChunk { text } if entry.last_reply.len() < REPLY_BUF_MAX => {
                    let room = REPLY_BUF_MAX - entry.last_reply.len();
                    let take = text.floor_char_boundary(room.min(text.len()));
                    entry.last_reply.push_str(&text[..take]);
                }
                _ => {}
            }
            None
        }
        ServerEvent::PromptFinished { session_id, stop_reason } => {
            let reply = st
                .sessions
                .get_mut(session_id)
                .map(|s| std::mem::take(&mut s.last_reply))
                .unwrap_or_default();
            if stop_reason.eq_ignore_ascii_case("cancelled")
                || stop_reason.eq_ignore_ascii_case("aborted")
            {
                return None;
            }
            st.unread.insert(session_id.clone());
            let (backend, pl) = st
                .sessions
                .get(session_id)
                .map(|s| (s.backend, s.place.as_str()))
                .unwrap_or_else(|| (Backend::from_session_id(session_id), ""));
            let body = {
                let c = clip(&reply);
                if c.is_empty() { "The turn is done.".into() } else { c }
            };
            Some(Notice {
                id: NOTIF_FINISHED,
                title: format!("{} finished", source_label(backend, pl)),
                body,
                session: session_id.clone(),
            })
        }
        ServerEvent::PermissionResolved { rpc_id } => {
            st.permissions.retain(|p| p.rpc_id != *rpc_id);
            None
        }
        ServerEvent::PermissionRequest(perm) => {
            st.permissions.push((**perm).clone());
            st.unread.insert(perm.session_id.clone());
            let (backend, pl) = st
                .sessions
                .get(&perm.session_id)
                .map(|s| (perm.backend.unwrap_or(s.backend), s.place.as_str()))
                .unwrap_or_else(|| {
                    (
                        perm.backend.unwrap_or_else(|| Backend::from_session_id(&perm.session_id)),
                        "",
                    )
                });
            Some(build_permission_notice(backend, pl, perm))
        }
        _ => None,
    }
}

/// Called from `BridgeClient`'s background thread as each server event arrives.
pub fn on_server_event(event: &ServerEvent) {
    let notice = {
        let Ok(mut st) = state().lock() else { return };
        process_event(&mut st, event)
    };
    if let Some(n) = notice
        && ENABLED.load(Ordering::Relaxed)
        && !crate::platform::is_foreground()
        // Hands-free: said aloud there.
        && !crate::voice::car::engaged()
    {
        crate::platform::show_notification(n.id, &n.title, &n.body, &n.session);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use naron_proto::types::{PermissionToolCall, Question, QuestionOption};
    use serde_json::json;

    #[test]
    fn clip_flattens_markdown_and_truncates() {
        assert_eq!(clip("## Done\n\n- fixed **the** `bug`\n```rust\nx\n```"), "Done fixed the bug x");
        let long = "word ".repeat(80);
        let s = clip(&long);
        assert!(s.chars().count() <= SUMMARY_CHARS && s.ends_with('…'));
        assert_eq!(place("/home/user/Projects/agy-pocket/"), "agy-pocket");
    }

    #[test]
    fn finished_skips_cancelled_and_uses_last_reply() {
        let mut st = State::default();
        process_event(
            &mut st,
            &ServerEvent::SessionCreated(SessionMeta {
                id: "claude-1".into(),
                backend: Some(Backend::Claude),
                cwd: "/home/user/naron".into(),
                ..Default::default()
            }),
        );
        process_event(
            &mut st,
            &ServerEvent::Update {
                session_id: "claude-1".into(),
                update: AcpUpdate::AgentChunk { text: "All tests pass.".into() },
            },
        );
        let note = process_event(
            &mut st,
            &ServerEvent::PromptFinished {
                session_id: "claude-1".into(),
                stop_reason: "end_turn".into(),
            },
        )
        .expect("should notify");
        assert_eq!(note.title, "Claude Code · naron finished");
        assert_eq!(note.body, "All tests pass.");

        assert!(
            process_event(
                &mut st,
                &ServerEvent::PromptFinished {
                    session_id: "claude-1".into(),
                    stop_reason: "cancelled".into(),
                },
            )
            .is_none()
        );
    }

    #[test]
    fn unread_follows_finished_turns_questions_and_the_hosts_own_mark() {
        let mut st = State::default();
        let finished = |id: &str, reason: &str| ServerEvent::PromptFinished { session_id: id.into(), stop_reason: reason.into() };
        process_event(&mut st, &finished("a", "cancelled"));
        assert!(st.unread.is_empty());
        process_event(&mut st, &finished("a", "end_turn"));
        assert!(st.unread.contains("a"));
        // A host without the flow feature always reports false: that must not clear what the events showed.
        let list = |unread: bool| ServerEvent::Sessions(vec![SessionMeta { id: "a".into(), unread, ..Default::default() }]);
        process_event(&mut st, &list(false));
        assert!(st.unread.contains("a"));
        // A host that keeps the mark is believed, in both directions.
        st.flow_host = true;
        process_event(&mut st, &list(false));
        assert!(!st.unread.contains("a"));
        process_event(&mut st, &ServerEvent::Other { kind: "session:unread".into(), value: json!({"sessionId": "b", "unread": true}) });
        assert!(st.unread.contains("b"));
        process_event(&mut st, &ServerEvent::SessionsDeleted(vec!["b".into()]));
        assert!(st.unread.is_empty());
    }

    #[test]
    fn distinguishes_question_from_tool_approval() {
        let mut st = State::default();
        let q = Permission {
            rpc_id: json!(1),
            session_id: "agy-1".into(),
            backend: Some(Backend::Agy),
            kind: Some("question".into()),
            tool_call: PermissionToolCall {
                tool_call_id: "t1".into(),
                title: "AskUserQuestion".into(),
                kind: Some("question".into()),
                raw_input: None,
            },
            options: Vec::new(),
            questions: vec![Question {
                question: "Which branch should I push to?".into(),
                header: Some("Branch".into()),
                multi_select: false,
                options: vec![QuestionOption { label: "main".into(), description: None }],
            }],
            created_at: 0.0,
        };
        let nq = process_event(&mut st, &ServerEvent::PermissionRequest(Box::new(q))).unwrap();
        assert_eq!(nq.id, NOTIF_QUESTION);
        assert!(nq.title.contains("has a question"));
        assert_eq!(nq.body, "Which branch should I push to?");

        let a = Permission {
            rpc_id: json!(2),
            session_id: "claude-2".into(),
            backend: Some(Backend::Claude),
            kind: Some("tool".into()),
            tool_call: PermissionToolCall {
                tool_call_id: "t2".into(),
                title: "Bash".into(),
                kind: Some("execute".into()),
                raw_input: Some(json!({"command": "cargo test"})),
            },
            options: Vec::new(),
            questions: Vec::new(),
            created_at: 0.0,
        };
        let na = process_event(&mut st, &ServerEvent::PermissionRequest(Box::new(a))).unwrap();
        assert_eq!(na.id, NOTIF_APPROVAL);
        assert!(na.title.contains("needs approval"));
        assert_eq!(na.body, "Bash: cargo test");
    }
}
