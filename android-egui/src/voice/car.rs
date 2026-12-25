//! Hands-free conversation: Android Auto and drive mode. Sound only: it speaks, listens, and the
//! car's screen shows nothing of what is said (Kotlin `CarService.kt`).
//!
//! It runs on its own thread with its own bridge connection, because the UI loop sleeps while
//! Naron is in the background or was never opened. [`Car`] is the conversation (events and
//! phrases in, [`Act`]s out, no I/O); [`run`] connects it to the bridge and the phone.

use super::commands::{self, Command};
use super::speech_text::SpeechText;
use super::Event;
use crate::notify;
use crate::settings::Settings;
use naron_proto::{AcpUpdate, Backend, BridgeClient, ClientEvent, ConnState, Permission, ServerEvent, SessionMeta, request};
use serde_json::Value;
use std::collections::HashSet;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// The phone's side of a hands-free conversation.
pub trait Host: Send {
    fn speak(&self, text: &str);
    fn silence(&self);
    fn listen(&self);
    fn stop_listening(&self);
    /// Whether a conversation is going on (the car's play / pause state).
    fn active(&self, on: bool);
    fn start_bridge(&self);
}

/// The buttons of the car, headset and notification, and phrases heard by the car itself.
#[derive(Debug, Clone, PartialEq)]
pub enum Button {
    Talk,
    Pause,
    Next,
    Previous,
    Repeat,
    Said(String),
    Quit,
}

enum Msg {
    Bridge,
    Voice(Event),
    Button(Button),
}

static ROOM: Mutex<Option<Sender<Msg>>> = Mutex::new(None);
static ENGAGED: AtomicBool = AtomicBool::new(false);

/// A hands-free conversation has the microphone and the voice; the app leaves both alone.
pub fn engaged() -> bool {
    ENGAGED.load(Ordering::Relaxed)
}

fn post(msg: Msg) -> bool {
    ROOM.lock().unwrap_or_else(std::sync::PoisonError::into_inner).as_ref().is_some_and(|room| room.send(msg).is_ok())
}

/// Gives a voice event to the conversation, if there is one.
pub(super) fn take_event(event: Event) -> Option<Event> {
    if engaged() && post(Msg::Voice(event.clone())) { None } else { Some(event) }
}

/// A button; the first one starts the conversation (`host` is only made then).
pub fn press(button: Button, host: impl FnOnce() -> Option<(Box<dyn Host>, Settings)>) {
    let mut room = ROOM.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let button = match room.as_ref().map(|r| r.send(Msg::Button(button.clone()))) {
        Some(Ok(())) => return,
        _ => button,
    };
    if matches!(button, Button::Quit | Button::Pause) {
        return;
    }
    let Some((host, settings)) = host() else { return };
    let (tx, rx) = channel();
    let _ = tx.send(Msg::Button(button));
    *room = Some(tx.clone());
    ENGAGED.store(true, Ordering::Relaxed);
    let spawned = std::thread::Builder::new().name("naron-car".into()).spawn(move || {
        run(&*host, settings, tx, &rx);
        ENGAGED.store(false, Ordering::Relaxed);
        host.active(false);
    });
    if spawned.is_err() {
        ENGAGED.store(false, Ordering::Relaxed);
        *room = None;
    }
}

/// Without a word for this long the conversation ends.
const IDLE: Duration = Duration::from_secs(30 * 60);
const CANT_LISTEN: &str = "To talk without touching the phone, start drive mode in Naron before you leave, or tell the car's assistant to play your message on Naron.";

fn run(host: &dyn Host, settings: Settings, tx: Sender<Msg>, rx: &Receiver<Msg>) {
    let target = settings.active().clone();
    let mut car = Car::new(settings);
    if car.settings.no_bridge {
        host.speak("Drive mode needs a bridge. Set one up in Naron first.");
        return;
    }
    let client = BridgeClient::connect(target.ws_target(), move || drop(tx.send(Msg::Bridge)));
    let mut failures = 0;
    loop {
        let msg = match rx.recv_timeout(IDLE) {
            Ok(msg) => msg,
            Err(RecvTimeoutError::Timeout) if car.busy() => continue,
            Err(_) => break,
        };
        let mut acts = Vec::new();
        match msg {
            Msg::Bridge => {
                for event in client.poll() {
                    match event {
                        ClientEvent::Event { event, req_id } => {
                            failures = 0;
                            car.event(&event, req_id, &mut acts);
                        }
                        ClientEvent::SendFailed { .. } => acts.push(Act::Say("That didn't reach the bridge.".into())),
                        ClientEvent::State(ConnState::Disconnected { .. }) => {
                            car.connected = false;
                            failures += 1;
                            if failures == 1 && target.is_this_phone() {
                                host.start_bridge();
                            } else if failures == 4 {
                                acts.push(Act::Say("I can't reach the bridge. I keep trying.".into()));
                            }
                        }
                        ClientEvent::State(_) => {}
                    }
                }
            }
            Msg::Voice(event) => car.voice(event, &mut acts),
            Msg::Button(Button::Quit) => break,
            Msg::Button(button) => car.button(button, &mut acts),
        }
        for act in acts {
            match act {
                Act::Say(text) => {
                    car.speaking = true;
                    host.speak(&text);
                }
                Act::Hush => {
                    car.speaking = false;
                    host.silence();
                }
                Act::Listen => {
                    car.listening = true;
                    host.active(true);
                    host.listen();
                }
                Act::StopListening => {
                    car.listening = false;
                    host.stop_listening();
                }
                Act::Active(on) => host.active(on),
                Act::End => return,
                Act::Send(msg) => car.sent(client.send(msg)),
            }
        }
    }
    host.silence();
    host.stop_listening();
}

#[derive(Debug, Clone, PartialEq)]
enum Act {
    Say(String),
    /// Forget what is still to be said.
    Hush,
    Listen,
    StopListening,
    /// Playing or paused, for the car and the headset's button.
    Active(bool),
    /// The conversation is over; the last words still finish.
    End,
    Send(Value),
}

/// The conversation.
struct Car {
    settings: Settings,
    connected: bool,
    sessions: Vec<SessionMeta>,
    /// The chat being talked to.
    session: Option<String>,
    backend: Backend,
    running: HashSet<String>,
    permissions: Vec<Permission>,
    /// The answers so far to the oldest open question card.
    answers: Vec<(String, Vec<String>)>,
    reply: String,
    read: SpeechText,
    /// Pressed before the bridge answered.
    waiting: Vec<Button>,
    /// The message for the session being created.
    first_message: Option<String>,
    creating: Option<u64>,
    /// The last sent act creates a session: its id comes with [`Self::sent`].
    creates: bool,
    /// The user talks with us (as opposed to pause).
    active: bool,
    speaking: bool,
    listening: bool,
    /// Open the microphone once everything was said.
    listen_next: bool,
}

impl Car {
    fn new(settings: Settings) -> Self {
        Self {
            backend: settings.agent,
            settings,
            connected: false,
            sessions: Vec::new(),
            session: None,
            running: HashSet::new(),
            permissions: Vec::new(),
            answers: Vec::new(),
            reply: String::new(),
            read: SpeechText::default(),
            waiting: Vec::new(),
            first_message: None,
            creating: None,
            creates: false,
            active: false,
            speaking: false,
            listening: false,
            listen_next: false,
        }
    }

    fn busy(&self) -> bool {
        !self.running.is_empty()
    }

    fn sent(&mut self, id: u64) {
        if std::mem::take(&mut self.creates) {
            self.creating = Some(id);
        }
    }

    fn name(&self, id: &str) -> &'static str {
        let meta = self.sessions.iter().find(|s| s.id == id);
        crate::composer::agent_full_name(meta.map_or_else(|| Backend::from_session_id(id), SessionMeta::backend))
    }

    /// Says `text`, then listens for the answer.
    fn ask(&mut self, text: impl Into<String>, acts: &mut Vec<Act>) {
        acts.push(Act::Say(text.into()));
        self.listen_next = true;
    }

    /// Listens now, or as soon as the voice is done.
    fn listen(&mut self, acts: &mut Vec<Act>) {
        if self.speaking || acts.iter().any(|a| matches!(a, Act::Say(_))) {
            self.listen_next = true;
        } else {
            self.listen_next = false;
            acts.push(Act::Listen);
        }
    }

    // ---- the car ----

    fn button(&mut self, button: Button, acts: &mut Vec<Act>) {
        if button == Button::Pause {
            self.pause(acts);
            return;
        }
        if !self.active {
            self.active = true;
            acts.push(Act::Active(true));
        }
        if !self.connected {
            self.waiting.push(button);
            return;
        }
        match button {
            Button::Talk => {
                acts.push(Act::Hush);
                if !self.ask_permission(acts) {
                    self.listen(acts);
                }
            }
            Button::Next => self.command(Command::NextChat, acts),
            Button::Previous => self.command(Command::PreviousChat, acts),
            Button::Repeat => self.command(Command::Repeat, acts),
            Button::Said(text) => {
                if self.listening {
                    acts.push(Act::StopListening);
                }
                acts.push(Act::Hush);
                self.said(&text, acts);
            }
            Button::Pause | Button::Quit => {}
        }
    }

    fn pause(&mut self, acts: &mut Vec<Act>) {
        self.active = false;
        self.listen_next = false;
        self.waiting.clear();
        acts.extend([Act::Hush, Act::StopListening, Act::Active(false)]);
    }

    fn voice(&mut self, event: Event, acts: &mut Vec<Act>) {
        match event {
            Event::Spoken => {
                self.speaking = false;
                if self.active && std::mem::take(&mut self.listen_next) {
                    acts.push(Act::Listen);
                }
            }
            Event::Final(text) if self.active => {
                self.listening = false;
                self.said(&text, acts);
            }
            // Silence ends the listening, not the turn: replies are still read.
            Event::HeardNothing => {
                self.listening = false;
                if !self.busy() {
                    // Shown as paused, so the headset's button talks again.
                    acts.push(Act::Active(false));
                }
            }
            Event::ListenFailed(why) if self.active => {
                self.listening = false;
                acts.push(Act::Say(format!("{why}. {CANT_LISTEN}")));
            }
            _ => {}
        }
    }

    fn said(&mut self, text: &str, acts: &mut Vec<Act>) {
        let text = text.trim();
        if let Some(command) = commands::parse(text) {
            self.command(command, acts);
        } else if text.is_empty() {
            self.listen(acts);
        } else if let Some(p) = self.permission().cloned() {
            if p.is_question() && !p.questions.is_empty() {
                self.answer(&p, text, acts);
            } else {
                self.ask("There is a request to answer first. Say approve or deny.", acts);
            }
        } else {
            self.prompt(text, acts);
        }
    }

    fn command(&mut self, command: Command, acts: &mut Vec<Act>) {
        match command {
            Command::Stop => {
                let running = self.session.clone().filter(|id| self.running.contains(id));
                acts.push(Act::Hush);
                match running {
                    Some(id) => {
                        acts.push(Act::Send(request::cancel(&id)));
                        self.ask("Stopped.", acts);
                    }
                    None => self.ask("Nothing is running.", acts),
                }
            }
            Command::End => {
                self.pause(acts);
                acts.extend([Act::Say("Goodbye.".into()), Act::End]);
            }
            Command::NewChat => {
                self.session = None;
                self.ask(format!("New chat with {}. What should it do?", crate::composer::agent_full_name(self.backend)), acts);
            }
            Command::NextChat => self.step(1, acts),
            Command::PreviousChat => self.step(-1, acts),
            Command::Agent(backend) => {
                self.backend = backend;
                self.pick_latest();
                let kind = if self.session.is_some() { "" } else { " New chat." };
                self.ask(format!("{}.{kind}", crate::composer::agent_full_name(backend)), acts);
            }
            Command::Status => {
                let text = self.status();
                self.ask(text, acts);
            }
            Command::Repeat => {
                let mut speech = SpeechText::default();
                let sentences: Vec<String> = std::iter::from_fn(|| speech.next(&self.reply, true)).collect();
                acts.push(Act::Hush);
                if sentences.is_empty() {
                    self.ask("There is no reply yet.", acts);
                } else {
                    acts.extend(sentences.into_iter().map(Act::Say));
                    self.listen_next = true;
                }
            }
            Command::Approve | Command::Deny => match self.permission().cloned() {
                None => self.ask("There is nothing to approve.", acts),
                Some(p) => {
                    let yes = command == Command::Approve;
                    match permission_answer(&p, yes) {
                        Some(msg) => {
                            acts.push(Act::Send(msg));
                            self.permissions.retain(|q| q.rpc_id != p.rpc_id);
                            self.answers.clear();
                            acts.push(Act::Say(if yes { "Approved." } else { "Denied." }.into()));
                            self.ask_permission(acts);
                        }
                        None => self.ask("That can only be answered on the phone.", acts),
                    }
                }
            },
            Command::Help => self.ask(commands::HELP, acts),
        }
    }

    fn status(&self) -> String {
        let place = |id: &String| {
            let cwd = self.sessions.iter().find(|s| &s.id == id).map_or("", |s| s.cwd.as_str());
            match notify::place(cwd) {
                p if p.is_empty() => self.name(id).to_owned(),
                p => format!("{} in {p}", self.name(id)),
            }
        };
        let mut parts = Vec::new();
        match &self.session {
            Some(id) if self.running.contains(id) => parts.push(format!("{} is working.", place(id))),
            Some(id) => parts.push(format!("{} is ready.", place(id))),
            None => parts.push(format!("No chat is open. {} starts with your next message.", crate::composer::agent_full_name(self.backend))),
        }
        let others = self.running.iter().filter(|id| Some(*id) != self.session.as_ref()).count();
        if others > 0 {
            parts.push(format!("{others} more {} working.", if others == 1 { "chat is" } else { "chats are" }));
        }
        if !self.permissions.is_empty() {
            parts.push(format!("{} waiting for your approval.", self.permissions.len()));
        }
        parts.join(" ")
    }

    // ---- chats ----

    fn pick_latest(&mut self) {
        let latest = self.sessions.iter().filter(|s| s.backend() == self.backend).max_by(|a, b| a.updated_at.total_cmp(&b.updated_at));
        let id = latest.map(|s| s.id.clone());
        self.open(id);
    }

    fn open(&mut self, id: Option<String>) {
        if self.session != id {
            self.session = id;
            self.reply.clear();
            self.read = SpeechText::default();
        }
    }

    fn step(&mut self, by: isize, acts: &mut Vec<Act>) {
        let mut order: Vec<&SessionMeta> = self.sessions.iter().collect();
        order.sort_by(|a, b| b.updated_at.total_cmp(&a.updated_at));
        if order.is_empty() {
            self.ask("There are no chats yet.", acts);
            return;
        }
        let at = order.iter().position(|s| Some(&s.id) == self.session.as_ref());
        let next = at.map_or(0, |i| (i as isize + by).rem_euclid(order.len() as isize) as usize);
        let (id, title, backend) = (order[next].id.clone(), order[next].title.clone(), order[next].backend());
        self.backend = backend;
        self.open(Some(id));
        acts.push(Act::Hush);
        self.ask(format!("{}: {title}", crate::composer::agent_full_name(backend)), acts);
    }

    fn prompt(&mut self, text: &str, acts: &mut Vec<Act>) {
        match self.session.clone() {
            Some(id) => {
                if !self.running.contains(&id) {
                    self.reply.clear();
                    self.read = SpeechText::default();
                }
                acts.push(Act::Send(prompt_request(&self.settings, &id, self.backend, text)));
                acts.push(Act::Say("On it.".into()));
            }
            None => {
                let s = &self.settings;
                let model = s.agents.default_model(self.backend).unwrap_or_else(|| crate::composer::default_model_for(self.backend, None)).to_owned();
                // Never more freedom than was agreed to on the phone.
                let mode = match crate::composer::agent_mode(self.backend, s.agents.effective_mode(self.backend, "manual")).id {
                    "auto" if !s.has_accepted_tos(crate::tos::AUTO_MODE_TOS_KEY) => "manual",
                    mode => mode,
                };
                let cwd = s.active().default_workspace.trim().to_owned();
                let effort = crate::composer::default_efforts_for(self.backend).map(|_| s.agents.effective_effort(&model).to_owned());
                acts.push(Act::Send(request::new_session(&request::NewSession {
                    backend: self.backend,
                    cwd: (!cwd.is_empty()).then_some(cwd),
                    mode: Some(mode.to_owned()),
                    model: Some(model),
                    effort,
                    ..Default::default()
                })));
                self.creates = true;
                self.first_message = Some(text.to_owned());
            }
        }
    }

    // ---- approvals and questions ----

    /// The request to answer: this chat's first.
    fn permission(&self) -> Option<&Permission> {
        let mine = |p: &&Permission| Some(&p.session_id) == self.session.as_ref();
        self.permissions.iter().find(mine).or_else(|| self.permissions.first())
    }

    fn ask_permission(&mut self, acts: &mut Vec<Act>) -> bool {
        let Some(p) = self.permission().cloned() else { return false };
        let who = self.name(&p.session_id);
        let text = match p.questions.get(self.answers.len()).filter(|_| p.is_question()) {
            Some(q) => {
                let options: Vec<String> = q.options.iter().enumerate().map(|(i, o)| format!("{}: {}.", i + 1, o.label)).collect();
                format!("{who} asks: {} {}", super::speech_text::speakable(&q.question), options.join(" "))
            }
            None => format!("{who} wants to {}. Say approve or deny.", super::speech_text::speakable(&notify::permission_text(&p))),
        };
        self.ask(text, acts);
        true
    }

    fn answer(&mut self, p: &Permission, said: &str, acts: &mut Vec<Act>) {
        let Some(q) = p.questions.get(self.answers.len()) else { return };
        let plain = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
        let words = ["one", "two", "three", "four", "five", "six"];
        let heard = plain(&said.to_lowercase().replace("option", "").replace("number", ""));
        let number = heard.parse::<usize>().ok().or_else(|| words.iter().position(|w| *w == heard).map(|i| i + 1));
        let choice = number
            .and_then(|n| q.options.get(n.checked_sub(1)?))
            .or_else(|| q.options.iter().find(|o| plain(&o.label) == heard))
            .map_or_else(|| said.to_owned(), |o| o.label.clone());
        acts.push(Act::Say(format!("{choice}.")));
        self.answers.push((q.question.clone(), vec![choice]));
        if self.answers.len() >= p.questions.len() {
            acts.push(Act::Send(request::answer_questions(&p.rpc_id, &std::mem::take(&mut self.answers))));
            self.permissions.retain(|q| q.rpc_id != p.rpc_id);
        }
        self.ask_permission(acts);
    }

    // ---- the bridge ----

    fn event(&mut self, event: &ServerEvent, req_id: Option<u64>, acts: &mut Vec<Act>) {
        match event {
            ServerEvent::Hello(hello) => {
                self.connected = true;
                self.sessions = hello.sessions.clone();
                self.permissions = hello.pending_permissions.clone();
                self.answers.clear();
                self.running.clear();
                if self.session.as_ref().is_none_or(|id| !self.sessions.iter().any(|s| &s.id == id)) {
                    self.pick_latest();
                }
                for button in std::mem::take(&mut self.waiting) {
                    self.button(button, acts);
                }
            }
            ServerEvent::Sessions(list) => self.sessions = list.clone(),
            ServerEvent::SessionCreated(s) => {
                if !self.sessions.iter().any(|x| x.id == s.id) {
                    self.sessions.push(s.clone());
                }
                if req_id.is_some() && req_id == self.creating {
                    self.creating = None;
                    self.open(Some(s.id.clone()));
                    if let Some(text) = self.first_message.take() {
                        self.prompt(&text, acts);
                    }
                }
            }
            ServerEvent::SessionsDeleted(ids) => {
                self.sessions.retain(|s| !ids.contains(&s.id));
                if self.session.as_ref().is_some_and(|id| ids.contains(id)) {
                    self.open(None);
                }
            }
            ServerEvent::Error { message } if req_id.is_some() => {
                self.creating = self.creating.filter(|id| Some(*id) != req_id);
                if self.active {
                    self.ask(format!("That didn't work: {}", notify::clip(message)), acts);
                }
            }
            ServerEvent::PromptStarted { session_id, .. } => {
                self.running.insert(session_id.clone());
                if Some(session_id) == self.session.as_ref() {
                    self.reply.clear();
                    self.read = SpeechText::default();
                }
            }
            ServerEvent::Update { session_id, update } => {
                if Some(session_id) != self.session.as_ref() {
                    return;
                }
                match update {
                    AcpUpdate::AgentChunk { text } => self.reply.push_str(text),
                    // Words around a tool call are separate remarks.
                    AcpUpdate::ToolCall { .. } if !self.reply.is_empty() && !self.reply.ends_with('\n') => self.reply.push('\n'),
                    _ => return,
                }
                self.read_reply(false, acts);
            }
            ServerEvent::PromptFinished { session_id, stop_reason } => {
                self.running.remove(session_id);
                let cancelled = ["cancelled", "aborted"].iter().any(|r| stop_reason.eq_ignore_ascii_case(r));
                if !self.active || cancelled {
                    return;
                }
                if Some(session_id) == self.session.as_ref() {
                    self.read_reply(true, acts);
                    if self.reply.trim().is_empty() {
                        acts.push(Act::Say("Done.".into()));
                    }
                    if !self.ask_permission(acts) {
                        self.listen(acts);
                    }
                } else {
                    acts.push(Act::Say(format!("{} finished another chat.", self.name(session_id))));
                }
            }
            ServerEvent::PermissionRequest(p) => {
                if !self.permissions.iter().any(|q| q.rpc_id == p.rpc_id) {
                    self.permissions.push((**p).clone());
                    if self.active && self.permissions.len() == 1 {
                        self.ask_permission(acts);
                    }
                }
            }
            ServerEvent::PermissionResolved { rpc_id } => {
                if self.permission().is_some_and(|p| p.rpc_id == *rpc_id) {
                    self.answers.clear();
                }
                self.permissions.retain(|p| p.rpc_id != *rpc_id);
            }
            _ => {}
        }
    }

    fn read_reply(&mut self, done: bool, acts: &mut Vec<Act>) {
        if self.active {
            acts.extend(std::iter::from_fn(|| self.read.next(&self.reply, done)).map(Act::Say));
        } else {
            self.read.skip(&self.reply);
        }
    }
}

/// Allows once or denies; `None` if the request has no such option.
pub(crate) fn permission_answer(p: &Permission, yes: bool) -> Option<Value> {
    if p.is_question() {
        return (!yes).then(|| request::skip_questions(&p.rpc_id));
    }
    let kinds: &[&str] = if yes { &["allow_once"] } else { &["reject_once", "reject_always"] };
    let option = kinds.iter().find_map(|kind| p.options.iter().find(|o| o.kind == *kind))?;
    Some(if yes { request::permission(&p.rpc_id, &option.option_id) } else { request::permission_cancelled(&p.rpc_id, &option.option_id) })
}

/// A prompt with the user's settings for new messages.
pub(crate) fn prompt_request(settings: &Settings, session: &str, backend: Backend, text: &str) -> Value {
    let agents = &settings.agents;
    let mut req = request::prompt_with_title(session, text, backend, agents.auto_title, Some(agents.effective_title_prompt()));
    req["runtimeNote"] = agents.runtime_note.into();
    req["customInstructions"] = agents.custom_instructions.trim().into();
    req
}

#[cfg(test)]
mod tests {
    use super::*;
    use naron_proto::event::Hello;
    use naron_proto::types::{PermissionOption, PermissionToolCall, Question, QuestionOption};
    use serde_json::json;

    fn meta(id: &str, updated_at: f64) -> SessionMeta {
        SessionMeta { id: id.into(), title: format!("Title {id}"), cwd: "/home/me/app".into(), updated_at, ..Default::default() }
    }

    /// Runs one step the way [`run`] does, returning what happened as short lines.
    fn step(car: &mut Car, f: impl FnOnce(&mut Car, &mut Vec<Act>)) -> Vec<String> {
        let mut acts = Vec::new();
        f(car, &mut acts);
        acts.into_iter()
            .map(|act| match act {
                Act::Say(t) => {
                    car.speaking = true;
                    format!("say {t}")
                }
                Act::Hush => {
                    car.speaking = false;
                    "hush".into()
                }
                Act::Listen => {
                    car.listening = true;
                    "listen".into()
                }
                Act::StopListening => "stop listening".into(),
                Act::Active(on) => format!("active {on}"),
                Act::End => "end".into(),
                Act::Send(v) => {
                    car.sent(7);
                    format!("send {}", v["type"].as_str().unwrap())
                }
            })
            .collect()
    }

    fn event(car: &mut Car, e: ServerEvent, req: Option<u64>) -> Vec<String> {
        step(car, |c, a| c.event(&e, req, a))
    }

    fn hear(car: &mut Car, text: &str) -> Vec<String> {
        step(car, |c, a| c.voice(Event::Final(text.into()), a))
    }

    fn connected(sessions: Vec<SessionMeta>) -> Car {
        let mut car = Car::new(Settings::default());
        assert_eq!(step(&mut car, |c, a| c.button(Button::Talk, a)), ["active true"], "waits for the bridge");
        let hello = Hello { sessions, ..Default::default() };
        assert_eq!(event(&mut car, ServerEvent::Hello(Box::new(hello)), None), ["hush", "listen"]);
        car
    }

    fn chunk(id: &str, text: &str) -> ServerEvent {
        ServerEvent::Update { session_id: id.into(), update: AcpUpdate::AgentChunk { text: text.into() } }
    }

    #[test]
    fn a_message_is_sent_read_back_and_followed_by_listening() {
        let mut car = connected(vec![meta("claude-1", 1.0), meta("claude-2", 2.0), meta("codex-3", 3.0)]);
        assert_eq!(car.session.as_deref(), Some("claude-2"), "the agent's latest chat");
        assert_eq!(hear(&mut car, "Run the tests"), ["send session:prompt", "say On it."]);
        event(&mut car, ServerEvent::PromptStarted { session_id: "claude-2".into(), text: String::new() }, None);
        assert_eq!(event(&mut car, chunk("claude-2", "All **pass**. Two are"), None), ["say All pass."]);
        assert!(event(&mut car, chunk("codex-3", "Other chat."), None).is_empty());
        let done = ServerEvent::PromptFinished { session_id: "claude-2".into(), stop_reason: "end_turn".into() };
        assert_eq!(event(&mut car, done, None), ["say Two are"]);
        assert_eq!(step(&mut car, |c, a| c.voice(Event::Spoken, a)), ["listen"]);
        assert_eq!(hear(&mut car, "repeat"), ["hush", "say All pass.", "say Two are"]);
    }

    #[test]
    fn the_first_message_creates_the_chat() {
        let mut car = connected(Vec::new());
        assert_eq!(hear(&mut car, "Hello there"), ["send session:new"]);
        let created = ServerEvent::SessionCreated(meta("claude-9", 1.0));
        assert!(event(&mut car, created.clone(), Some(3)).is_empty(), "someone else's");
        assert_eq!(event(&mut car, created, Some(7)), ["send session:prompt", "say On it."]);
    }

    #[test]
    fn a_new_chat_never_gets_more_freedom_than_agreed() {
        let mut car = connected(Vec::new());
        car.settings.agents.startup_modes.insert("claude".into(), "auto".into());
        let mut acts = Vec::new();
        car.prompt("x", &mut acts);
        let mode = |acts: &[Act]| match &acts[0] {
            Act::Send(v) => v["mode"].as_str().unwrap().to_owned(),
            other => panic!("{other:?}"),
        };
        assert_eq!(mode(&acts), "manual");
        car.settings.accept_tos(crate::tos::AUTO_MODE_TOS_KEY);
        acts.clear();
        car.prompt("x", &mut acts);
        assert_eq!(mode(&acts), "auto");
    }

    #[test]
    fn approvals_need_the_word_and_allow_once() {
        let mut car = connected(vec![meta("claude-1", 1.0)]);
        let option = |id: &str, kind: &str| PermissionOption { option_id: id.into(), name: id.into(), kind: kind.into() };
        let p = Permission {
            rpc_id: json!(5),
            session_id: "claude-1".into(),
            tool_call: PermissionToolCall { title: "Bash".into(), raw_input: Some(json!({"command": "cargo test"})), ..Default::default() },
            options: vec![option("always", "allow_always"), option("once", "allow_once"), option("no", "reject_once")],
            ..Default::default()
        };
        let asked = event(&mut car, ServerEvent::PermissionRequest(Box::new(p.clone())), None);
        assert_eq!(asked, ["say Claude Code wants to use Bash: cargo test. Say approve or deny."]);
        assert_eq!(hear(&mut car, "yes and then deploy"), ["say There is a request to answer first. Say approve or deny."]);
        assert_eq!(permission_answer(&p, true).unwrap()["optionId"], "once");
        assert_eq!(hear(&mut car, "Approve."), ["send permission:respond", "say Approved."]);
        assert!(car.permissions.is_empty());
        // Only "always": not something to agree to by voice.
        assert!(permission_answer(&Permission { options: vec![option("always", "allow_always")], ..p }, true).is_none());
    }

    #[test]
    fn questions_are_answered_by_number_name_or_in_words() {
        let mut car = connected(vec![meta("claude-1", 1.0)]);
        let q = |text: &str| Question {
            question: text.into(),
            options: ["Red", "Dark blue"].map(|l| QuestionOption { label: l.into(), description: None }).into(),
            ..Default::default()
        };
        let p = Permission { rpc_id: json!("a"), session_id: "claude-1".into(), kind: Some("question".into()), questions: vec![q("First?"), q("Second?"), q("Third?")], ..Default::default() };
        event(&mut car, ServerEvent::PermissionRequest(Box::new(p)), None);
        assert_eq!(hear(&mut car, "Option two"), ["say Dark blue.", "say Claude Code asks: Second? 1: Red. 2: Dark blue."]);
        assert_eq!(hear(&mut car, "red")[0], "say Red.");
        assert_eq!(hear(&mut car, "something greener"), ["say something greener.", "send permission:respond"]);
    }

    #[test]
    fn pausing_goes_quiet_and_goodbye_ends() {
        let mut car = connected(vec![meta("claude-1", 1.0)]);
        assert_eq!(step(&mut car, |c, a| c.button(Button::Pause, a)), ["hush", "stop listening", "active false"]);
        assert!(event(&mut car, chunk("claude-1", "Quiet. Now"), None).is_empty());
        assert!(step(&mut car, |c, a| c.voice(Event::Spoken, a)).is_empty());
        let bye = step(&mut car, |c, a| c.button(Button::Said("goodbye".into()), a));
        assert_eq!(bye[bye.len() - 2..], ["say Goodbye.", "end"]);
        assert!(!car.active);
    }

    #[test]
    fn silence_shows_as_paused_but_replies_are_still_read() {
        let mut car = connected(vec![meta("claude-1", 1.0)]);
        assert_eq!(step(&mut car, |c, a| c.voice(Event::HeardNothing, a)), ["active false"]);
        assert_eq!(event(&mut car, chunk("claude-1", "Still here. "), None), ["say Still here."]);
    }

    #[test]
    fn a_microphone_that_cant_open_explains_the_other_ways() {
        let mut car = connected(Vec::new());
        let said = step(&mut car, |c, a| c.voice(Event::ListenFailed("No microphone".into()), a));
        assert_eq!(said, [format!("say No microphone. {CANT_LISTEN}")]);
    }
}
