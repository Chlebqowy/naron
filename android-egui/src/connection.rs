//! The connection to the active bridge target (PLAN A1): an [`naron_proto::BridgeClient`]
//! plus what the UI needs to show about it (status chip, error text, the `bridge:hello`
//! snapshot, the session list).
//!
//! Like the web client (`web/src/api/bridgeClient.ts`): connecting to this phone's own bridge
//! first asks Termux to start it (`start-bridge.sh --keep-alive`; harmless when it already
//! runs), and the chip says "Starting · Termux" until it answers. The client reconnects by
//! itself every few seconds.

use crate::keep_running::DropNotice;
use crate::platform;
use crate::revive::Revive;
use crate::settings::{BridgeTarget, TargetKind};
use naron_proto::event::Hello;
use naron_proto::types::{Limits, ModelInfo};
use naron_proto::{Backend, BridgeClient, ClientEvent, ConnState, ServerEvent, SessionMeta, Target};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// What the status chip shows (web `statusChip`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    StartingTermux,
    Connecting,
    Connected,
    Offline,
    /// No bridge was chosen yet (first-time setup) or wanted (only an API key).
    NotSetUp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AgentAvailability {
    Available,
    NotLinked,
    NeedsSetup,
    Unknown,
}

impl AgentAvailability {
    pub(crate) fn is_unavailable(self) -> bool {
        matches!(self, Self::NotLinked | Self::NeedsSetup)
    }
}

/// How long "Starting · Termux" may show before it counts as offline.
const TERMUX_START_GRACE: Duration = Duration::from_secs(15);
const SESSION_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub enum SessionChange {
    Created(String),
    Renamed,
    Deleted,
}

#[derive(Default)]
pub struct Connection {
    client: Option<BridgeClient>,
    /// The target the client was made for (id, where, how to describe it in errors).
    key: Option<(String, Target)>,
    pub origin: u64,
    url: String,
    kind: Option<TargetKind>,
    state: Option<ConnState>,
    pub hello: Option<Hello>,
    pub sessions: Vec<SessionMeta>,
    pub limits: HashMap<Backend, Limits>,
    termux_sent: Option<Instant>,
    /// The target is the bridge in this phone's Termux, which Naron can start.
    local_termux: bool,
    revive: Revive,
    pub(crate) drop_notice: DropNotice,
    /// What the host's CLIs announce (`bridge:news`).
    pub(crate) news: Vec<crate::news::News>,
    /// `news` came since the host's greeting.
    pub(crate) news_known: bool,
    /// The answer to `bridge:recap`, until the open recap takes it.
    pub(crate) recap: Option<Result<crate::recap::Stats, String>>,
    /// Why the last attempt failed; cleared on connect. Kept while the client retries.
    last_error: Option<String>,
    session_request: Option<(u64, Instant)>,
    pub session_result: Option<Result<SessionChange, String>>,
    /// Nothing connects or starts by itself until the user sets up a bridge (`Settings::no_bridge`).
    held: bool,
    /// demo: fixed status, no socket (`demo.rs`)
    demo: Option<Status>,
}

/// Identity of a filesystem on a bridge. Credentials can rotate without moving a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FileHost {
    id: String,
    url: String,
    fingerprint: Option<String>,
}

impl Connection {
    pub(crate) fn file_host(&self) -> Option<FileHost> {
        self.key.as_ref().map(|(id, target)| FileHost {
            id: id.clone(),
            url: target.base_url.clone(),
            fingerprint: target.fingerprint.clone(),
        })
    }

    pub(crate) fn agent_availability(&self, target: &BridgeTarget, agent: Backend) -> AgentAvailability {
        match (self.status(), self.hello.as_ref()) {
            (Status::Connected, Some(hello)) => match hello.available.get(&agent) {
                Some(true) => AgentAvailability::Available,
                Some(false) => AgentAvailability::NeedsSetup,
                None if !target.is_this_phone() => AgentAvailability::NeedsSetup,
                None => AgentAvailability::Unknown,
            },
            _ if !target.is_this_phone() => AgentAvailability::NotLinked,
            _ => AgentAvailability::Unknown,
        }
    }

    /// Whether automatic connections are off because no bridge is set up.
    pub(crate) fn held(&self) -> bool {
        self.held
    }

    /// Closes any connection and stops connecting by itself, until [`Self::release`].
    pub(crate) fn hold(&mut self) {
        self.held = true;
        self.client = None;
        self.key = None;
        self.hello = None;
        self.state = None;
        self.last_error = None;
        self.termux_sent = None;
        self.interrupt_session_request();
    }

    /// The user set up or picked a bridge. Every connection they ask for also does this.
    pub(crate) fn release(&mut self) {
        self.held = false;
    }

    /// First-time Termux setup with the bundled bridge; opens Termux.
    pub(crate) fn bootstrap_termux(&mut self) -> bool {
        let ok = platform::bootstrap_termux();
        if ok {
            self.release();
        }
        ok
    }

    /// Connects to `target` unless already connected (or connecting) to exactly that.
    pub fn ensure(&mut self, target: &BridgeTarget, ctx: &egui::Context) {
        if self.demo.is_some() || self.held {
            return; // demo
        }
        let key = (target.id.clone(), target.ws_target());
        if self.key.as_ref() != Some(&key) {
            self.connect(target, ctx);
        }
    }

    /// Drops any connection and connects to `target` now (Retry, target switch).
    pub fn connect(&mut self, target: &BridgeTarget, ctx: &egui::Context) {
        if self.demo.is_some() {
            return; // demo
        }
        let termux_sent = target.is_this_phone() && platform::can_start_termux() && platform::start_termux_bridge(false);
        self.connect_socket(target, ctx, termux_sent);
    }

    fn connect_socket(&mut self, target: &BridgeTarget, ctx: &egui::Context, termux_sent: bool) {
        self.release();
        let key = (target.id.clone(), target.ws_target());
        let target_changed = self.key.as_ref() != Some(&key);
        self.interrupt_session_request();
        self.client = None; // closes the old socket
        self.hello = None;
        if target_changed {
            self.origin += 1;
            self.revive = Revive::default();
            self.drop_notice = DropNotice::default();
            self.sessions.clear();
            self.limits.clear();
        }
        self.state = Some(ConnState::Connecting);
        self.last_error = None;
        self.termux_sent = termux_sent.then(Instant::now);
        let wake_ctx = ctx.clone();
        self.client = Some(BridgeClient::connect_with_observer(
            key.1.clone(),
            move || wake_ctx.request_repaint(),
            crate::notify::on_server_event,
        ));
        crate::notify::set_link(self.client.as_ref().map(BridgeClient::link));
        self.key = Some(key);
        self.url = target.url.clone();
        self.kind = Some(target.kind);
        self.local_termux = target.is_this_phone() && platform::can_start_termux();
    }

    /// Starts (or restarts) the Termux bridge and reconnects shortly after.
    pub fn start_termux(&mut self, target: &BridgeTarget, ctx: &egui::Context, restart: bool) -> bool {
        let sent = platform::start_termux_bridge(restart);
        if sent {
            self.connect_socket(target, ctx, true);
        }
        sent
    }

    pub(crate) fn forget_permission(&mut self, rpc_id: &serde_json::Value) {
        if let Some(hello) = &mut self.hello {
            hello.pending_permissions.retain(|q| &q.rpc_id != rpc_id);
        }
    }

    /// Takes what arrived: updates the state, hello and sessions; returns the server events
    /// for the rest of the app.
    pub fn poll(&mut self, ctx: &egui::Context) -> Vec<ClientEvent> {
        let events = self.client.as_ref().map_or_else(Vec::new, BridgeClient::poll);
        for ev in &events {
            match ev {
                ClientEvent::State(s) => {
                    match s {
                        ConnState::Connected => {
                            self.last_error = None;
                            self.termux_sent = None;
                            self.revive.connected();
                            self.drop_notice.connected();
                        }
                        ConnState::Disconnected { error } => {
                            // Logcat keeps the time; the bridge logs its side in its logs folder (~/.local/state/naron/logs).
                            if matches!(self.state, Some(ConnState::Connected)) {
                                log::warn!("bridge connection dropped: {error}");
                            } else if self.last_error.as_ref() != Some(error) {
                                log::warn!("bridge connect failed: {error}");
                            }
                            if self.local_termux && matches!(self.state, Some(ConnState::Connected)) {
                                self.drop_notice.dropped();
                            }
                            self.last_error = Some(error.clone());
                            self.hello = None;
                            self.interrupt_session_request();
                            // Android may have killed the bridge; the client keeps retrying the socket.
                            if self.local_termux
                                && self.revive.due(Instant::now())
                                && platform::start_termux_bridge(false)
                            {
                                self.termux_sent = Some(Instant::now());
                            }
                        }
                        ConnState::Connecting => {}
                    }
                    self.state = Some(s.clone());
                }
                ClientEvent::Event { event, req_id } => {
                    match event {
                        ServerEvent::Restarting | ServerEvent::BridgeUpdateStarted { .. } => {
                            self.drop_notice.restart_planned();
                        }
                        ServerEvent::Hello(h) => {
                            self.sessions = h.sessions.clone();
                            self.limits = h.limits.clone();
                            let mut hello = (**h).clone();
                            if self.kind == Some(TargetKind::Pc) && hello.available.get(&Backend::Local) == Some(&true) {
                                // The hello flag advertises PC support. The subsequent probe reports whether Local is usable.
                                let detected = hello.models.get(&Backend::Local).is_some_and(|models| !models.is_empty());
                                hello.available.insert(Backend::Local, detected);
                            }
                            self.hello = Some(hello);
                            self.news.clear();
                            self.news_known = false;
                        }
                        ServerEvent::Other { kind, value } if kind == "flow:state" => {
                            if let Some(hello) = self.hello.as_mut() {
                                hello.flow_paused = value.get("paused").and_then(serde_json::Value::as_bool).unwrap_or(false);
                                hello.flow_autoresume = value.get("autoresume").and_then(serde_json::Value::as_bool).unwrap_or(hello.flow_autoresume);
                            }
                        }
                        ServerEvent::Other { kind, value } if kind == "bridge:news" => {
                            self.news = crate::news::parse(value);
                            self.news_known = true;
                        }
                        ServerEvent::Other { kind, value } if kind == "bridge:recap" => self.recap = Some(crate::news::parse_recap(value)),
                        ServerEvent::Other { kind, value } if kind == "local:status" => {
                            if let (Some(hello), Some(available)) = (self.hello.as_mut(), value.get("available").and_then(serde_json::Value::as_bool)) {
                                hello.available.insert(Backend::Local, available);
                            }
                        }
                        // Keep the snapshot current: a chat model rebuilt from it (switching
                        // conversations) must not resurrect answered cards or lose new ones.
                        ServerEvent::PermissionRequest(p) => {
                            if let Some(hello) = &mut self.hello
                                && !hello.pending_permissions.iter().any(|q| q.rpc_id == p.rpc_id)
                            {
                                hello.pending_permissions.push((**p).clone());
                            }
                        }
                        ServerEvent::PermissionResolved { rpc_id } => {
                            if let Some(hello) = &mut self.hello {
                                hello.pending_permissions.retain(|q| q.rpc_id != *rpc_id);
                            }
                        }
                        ServerEvent::UsageLimits(map) => {
                            for (b, l) in map {
                                self.limits.insert(*b, l.clone());
                            }
                        }
                        ServerEvent::Sessions(list) => self.sessions = list.clone(),
                        ServerEvent::SessionCreated(s) | ServerEvent::SessionRenamed(s) if !s.id.is_empty() => {
                            if let Some(existing) = self.sessions.iter_mut().find(|x| x.id == s.id) {
                                // The list broadcast can contain a more recent update than this reply.
                                if existing.updated_at < s.updated_at {
                                    *existing = s.clone();
                                }
                            } else {
                                self.sessions.push(s.clone());
                            }
                        }
                        ServerEvent::SessionsDeleted(ids) => self.sessions.retain(|s| !ids.contains(&s.id)),
                        ServerEvent::Models { backend, models } => {
                            if let Some(hello) = &mut self.hello {
                                hello.models.insert(*backend, models.clone());
                            }
                        }
                        _ => {}
                    }
                    if self.session_request.is_some_and(|(id, _)| *req_id == Some(id)) {
                        let result = match event {
                            ServerEvent::SessionCreated(s) if !s.id.is_empty() => Ok(SessionChange::Created(s.id.clone())),
                            ServerEvent::SessionRenamed(_) => Ok(SessionChange::Renamed),
                            ServerEvent::SessionsDeleted(_) => Ok(SessionChange::Deleted),
                            ServerEvent::Error { message } => Err(message.clone()),
                            _ => Err("Unexpected session reply from the bridge".into()),
                        };
                        self.session_request = None;
                        self.session_result = Some(result);
                    }
                }
                ClientEvent::SendFailed { req_id } if self.session_request.is_some_and(|(id, _)| id == *req_id) => {
                    self.interrupt_session_request();
                }
                ClientEvent::SendFailed { .. } => {}
            }
        }
        // "Starting · Termux" ends on its own: repaint when the grace period runs out.
        if let Some(t) = self.termux_sent
            && self.status() == Status::StartingTermux
        {
            ctx.request_repaint_after(TERMUX_START_GRACE.saturating_sub(t.elapsed()) + Duration::from_millis(50));
        }
        if let Some((_, sent)) = self.session_request {
            let left = SESSION_REQUEST_TIMEOUT.saturating_sub(sent.elapsed());
            if left.is_zero() {
                self.session_request = None;
                self.session_result = Some(Err("The bridge did not confirm the session change".into()));
            } else {
                ctx.request_repaint_after(left);
            }
        }
        events
    }

    pub(crate) fn is_demo(&self) -> bool {
        self.demo.is_some()
    }

    pub fn can_change_session(&self) -> bool {
        self.status() == Status::Connected && self.hello.is_some() && self.session_request.is_none()
    }

    pub fn change_session(&mut self, message: serde_json::Value) -> bool {
        if self.can_change_session() && let Some(id) = self.send(message) {
            self.session_request = Some((id, Instant::now()));
            true
        } else {
            false
        }
    }

    fn interrupt_session_request(&mut self) {
        if self.session_request.take().is_some() {
            self.session_result = Some(Err("The connection changed before the bridge confirmed the session change".into()));
        }
    }

    /// demo: pretends to be in `status` without a socket.
    pub(crate) fn demo_set(&mut self, status: Status, hello: Hello, error: Option<String>, target: &BridgeTarget) {
        self.demo = Some(status);
        self.url = target.url.clone();
        self.kind = Some(target.kind);
        self.last_error = error;
        self.sessions = hello.sessions.clone();
        self.limits = hello.limits.clone();
        // Offline states keep the session list but have no `bridge:hello`.
        self.hello = (status == Status::Connected).then_some(hello);
    }

    pub fn status(&self) -> Status {
        if let Some(s) = self.demo {
            return s; // demo
        }
        if self.held {
            return Status::NotSetUp;
        }
        match &self.state {
            Some(ConnState::Connected) => Status::Connected,
            None => Status::Offline,
            Some(s) => {
                if self.termux_sent.is_some_and(|t| t.elapsed() < TERMUX_START_GRACE) {
                    Status::StartingTermux
                } else if matches!(s, ConnState::Connecting) && self.last_error.is_none() {
                    Status::Connecting
                } else {
                    Status::Offline
                }
            }
        }
    }

    /// Why the connection is down, in words (web `bridgeClient` `onclose`), plus the raw error.
    pub fn error_text(&self) -> Option<(String, String)> {
        if self.status() == Status::Connected {
            return None;
        }
        let raw = self.last_error.clone()?;
        let text = if raw.contains("require HTTPS") || raw.contains("only allowed on loopback") {
            "This remote bridge needs an HTTPS link. Import a fresh invitation from its launcher.".into()
        } else if raw.contains("ApplicationVerificationFailure") {
            "The bridge certificate does not match the saved invitation. Get a fresh invitation directly from the host.".into()
        } else if raw.contains("401") || raw.contains("403") {
            format!("The bridge at {} refused the auth token. Check the token in Bridges.", self.url)
        } else {
            let which = if self.kind == Some(TargetKind::Phone) { "the Termux bridge" } else { "the PC bridge (start-pc.ps1)" };
            format!("Could not reach the bridge at {}. Check that {which} is running.", self.url)
        };
        Some((text, raw))
    }

    pub fn send(&self, msg: serde_json::Value) -> Option<u64> {
        self.client.as_ref().map(|c| c.send(msg))
    }

    /// Whether the connected host lists the optional capability `name`.
    pub(crate) fn has_feature(&self, name: &str) -> bool {
        self.hello.as_ref().is_some_and(|h| h.features.iter().any(|f| f == name))
    }

    pub fn limits_for(&self, backend: Backend) -> Option<&Limits> {
        self.limits.get(&backend)
    }

    /// Models reported by the bridge for `backend` (`App.tsx` `modelsFor`).
    pub fn models_for(&self, backend: Backend, active_session: Option<&SessionMeta>) -> Vec<ModelInfo> {
        if backend == Backend::Agy
            && let Some(s) = active_session
            && s.backend() == Backend::Agy
            && !s.available_models.is_empty()
        {
            return s.available_models.clone();
        }
        if let Some(list) = self.hello.as_ref().and_then(|h| h.models.get(&backend))
            && !list.is_empty()
        {
            return list.clone();
        }
        if let Some(s) = active_session
            && s.backend() == backend
            && !s.available_models.is_empty()
        {
            return s.available_models.clone();
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dirty_editor_can_only_write_back_to_its_original_host() {
        let mut conn = Connection::default();
        let mut ed = crate::editor::EditorState::default();
        let mut pc = BridgeTarget::pc();
        pc.url = "https://first".into();
        conn.key = Some((pc.id.clone(), pc.ws_target()));
        conn.origin = 1;
        ed.sync_host(&conn);
        ed.demo_open("/work/a", crate::editor::EditorMode::Visual, "original");
        ed.bind_host(&conn);
        ed.draft.push('!');
        pc.url = "https://second".into();
        conn.key = Some((pc.id.clone(), pc.ws_target()));
        conn.origin += 1;
        ed.sync_host(&conn);
        assert!(!ed.on_host(&conn));
        assert_eq!(ed.draft, "original!");
        pc.url = "https://first".into();
        pc.token = "rotated".into();
        conn.key = Some((pc.id.clone(), pc.ws_target()));
        conn.origin += 1;
        ed.sync_host(&conn);
        assert!(ed.on_host(&conn));
        assert!(ed.is_dirty());
    }

    #[test]
    fn nothing_connects_before_a_bridge_is_set_up() {
        let ctx = egui::Context::default();
        let mut conn = Connection::default();
        conn.hold();
        conn.ensure(&BridgeTarget::phone(), &ctx);
        assert!(conn.client.is_none());
        assert_eq!(conn.status(), Status::NotSetUp);
        // Asking for a connection is the user's choice, and lasts.
        conn.connect(&BridgeTarget::phone(), &ctx);
        assert!(conn.client.is_some() && !conn.held());
        conn.hold();
        assert!(conn.client.is_none() && conn.error_text().is_none());
    }

    #[test]
    fn linked_agents_distinguish_disconnection_from_missing_setup() {
        let target = BridgeTarget::pc();
        let mut conn = Connection::default();
        for agent in Backend::ALL {
            assert_eq!(conn.agent_availability(&target, agent), AgentAvailability::NotLinked);
        }
        let hello = Hello { available: HashMap::from([(Backend::Claude, true), (Backend::Codex, false)]), ..Default::default() };
        conn.demo_set(Status::Connected, hello, None, &target);
        assert_eq!(conn.agent_availability(&target, Backend::Claude), AgentAvailability::Available);
        assert_eq!(conn.agent_availability(&target, Backend::Codex), AgentAvailability::NeedsSetup);
        assert_eq!(conn.agent_availability(&target, Backend::Agy), AgentAvailability::NeedsSetup);
    }
}
