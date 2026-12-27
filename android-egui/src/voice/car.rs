//! Hands-free conversation: Android Auto and drive mode. It speaks and listens; what it is doing is
//! a [`View`], which the car's screens (Kotlin `CarScreens.kt`), the drive mode notification and the
//! app's own card show.
//!
//! It runs on its own thread with its own bridge connection, because the UI loop sleeps while
//! Naron is in the background or was never opened. [`Car`] is the conversation (events and
//! phrases in, [`Act`]s out, no I/O); [`run`] connects it to the bridge and the phone.
//!
//! Nobody can look at a change while driving, so its messages are read-only (`request::read_only`)
//! and nothing can be approved here. Until Naron is set up there is only a notice ([`Car::blocked`]).

use super::commands::{self, Command};
use super::speech_text::SpeechText;
use super::Event;
use crate::composer::ModelChoice;
use crate::notify;
use crate::settings::Settings;
use naron_proto::types::ModelInfo;
use naron_proto::{AcpUpdate, Backend, BridgeClient, ClientEvent, ConnState, Permission, ServerEvent, SessionMeta, request};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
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
    /// What to show now: a [`View`] as JSON.
    fn show(&self, view: &str);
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
    /// `/drive`: talk, and keep listening through silence.
    Drive,
    // The car's screens. These act without a word unless a conversation is going on.
    /// A screen is there: connect, and load what the chat shows.
    Show,
    Open(String),
    SaveDefaults,
    CloudList,
    CloudOpen(String),
    New(Backend),
    Deny,
    /// Stops the turn.
    Stop,
    /// Answers the open question.
    Answer(String),
    /// Chooses the model or the effort of the chat, or of the next one.
    Model(String),
    Effort(String),
}

impl Button {
    /// The numbers of `HandsFree.kt`.
    pub fn from_native(button: i32, text: String) -> Option<Self> {
        Some(match button {
            0 => Self::Talk,
            1 => Self::Pause,
            2 => Self::Next,
            3 => Self::Previous,
            4 => Self::Repeat,
            5 => Self::Said(text),
            6 => Self::Quit,
            7 => Self::Show,
            8 => Self::Open(text),
            9 => Self::New(Backend::parse(&text)?),
            11 => Self::Deny,
            12 => Self::Stop,
            13 => Self::Answer(text),
            14 => Self::Drive,
            15 => Self::Model(text),
            16 => Self::Effort(text),
            17 => Self::CloudList,
            18 => Self::CloudOpen(text),
            19 => Self::SaveDefaults,
            _ => return None,
        })
    }
}

/// What a screen shows of the conversation.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// What is going on, in words.
    pub status: String,
    pub agent: String,
    pub agent_name: String,
    pub title: String,
    /// What is being said, while listening.
    pub saying: String,
    /// The messages before the last one, oldest first.
    pub earlier: Vec<Message>,
    /// The last message and the reply to it.
    pub heard: String,
    pub reply: String,
    /// Listening or speaking.
    pub talking: bool,
    pub running: bool,
    pub ask: Option<Ask>,
    pub chats: Vec<Chat>,
    pub cloud: Vec<Chat>,
    /// The chosen model, and those to choose from.
    pub model: String,
    pub models: Vec<Model>,
    /// The chosen effort, and those the model has.
    pub effort: String,
    pub efforts: Vec<String>,
    /// The agents this bridge has.
    pub agents: Vec<String>,
    /// What to do on the phone before anything works here. The screen shows only this.
    pub blocked: String,
}

/// A request to answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Ask {
    pub key: String,
    pub text: String,
    /// Of a question; empty for an approval.
    pub options: Vec<String>,
    pub question: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Message {
    pub mine: bool,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Model {
    pub id: String,
    pub name: String,
    pub detail: String,
    pub chosen: bool,
}

/// A row of the sidebar.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Chat {
    pub id: String,
    pub agent: String,
    pub title: String,
    /// What it is doing, or else when it was last used.
    pub state: String,
    pub open: bool,
}

/// Most chats a car lists.
const CHATS: usize = 24;
/// Characters of the last message and reply that are worth sending to a screen.
const SHOWN: usize = 600;
/// Messages before the last one that a screen may have room for.
const EARLIER: usize = 6;
/// Silences in a row after which drive mode stops listening.
const SILENCES: u32 = 8;

enum Msg {
    Bridge,
    Voice(Event),
    Button(Button),
}

static ROOM: Mutex<Option<Sender<Msg>>> = Mutex::new(None);
/// A conversation is going on, not only shown.
static ENGAGED: AtomicBool = AtomicBool::new(false);
/// `/drive` is on.
static DRIVING: AtomicBool = AtomicBool::new(false);
static VIEW: Mutex<Option<View>> = Mutex::new(None);

pub fn driving() -> bool {
    DRIVING.load(Ordering::Relaxed)
}

/// What the conversation shows, while there is one.
pub fn view() -> Option<View> {
    VIEW.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone()
}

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
    if button == Button::Drive {
        DRIVING.store(true, Ordering::Relaxed);
    }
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
    let spawned = std::thread::Builder::new().name("naron-car".into()).spawn(move || {
        run(&*host, settings, tx, &rx);
        over();
        host.active(false);
    });
    if spawned.is_err() {
        over();
        *room = None;
    }
}

fn over() {
    ENGAGED.store(false, Ordering::Relaxed);
    DRIVING.store(false, Ordering::Relaxed);
    *VIEW.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = None;
}

/// Without a word for this long the conversation ends.
const IDLE: Duration = Duration::from_secs(30 * 60);
const CANT_LISTEN: &str = "Do /drive in Naron on the phone, or try again.";
const NOT_SET_UP: &str = "Open Naron on your phone and finish setting it up.";
const NO_BRIDGE: &str = "Set up a bridge in Naron on your phone. An API key alone can't be used here.";
const NO_AGENT: &str = "Install and sign in to an agent in Naron on your phone.";
const OLD_HOST: &str = "Update the bridge, or Acrux on your computer. This version can't keep agents from editing files.";

/// What is still to be set up before there is anything to connect to.
fn not_set_up(settings: &Settings) -> Option<&'static str> {
    if settings.setup_step != crate::settings::SetupStep::Done {
        Some(NOT_SET_UP)
    } else {
        settings.no_bridge.then_some(NO_BRIDGE)
    }
}

fn run(host: &dyn Host, settings: Settings, tx: Sender<Msg>, rx: &Receiver<Msg>) {
    let target = settings.active().clone();
    let mut car = Car::new(settings);
    let dir = crate::platform::data_dir();
    let profile = crate::car_profile::load(dir.as_deref());
    car.resume_car = profile.chats.get(&target.id).cloned();
    car.defaults = profile.defaults;
    if let Some(defaults) = &car.defaults { car.backend = defaults.agent; }
    if let Some(why) = not_set_up(&car.settings) {
        let view = View { status: "Not set up".into(), blocked: why.into(), ..Default::default() };
        host.show(&serde_json::to_string(&view).unwrap_or_default());
        if driving() {
            host.speak(why);
        }
        return;
    }
    let client = BridgeClient::connect(target.ws_target(), move || drop(tx.send(Msg::Bridge)));
    let mut failures = 0;
    let mut shown = View::default();
    loop {
        let view = car.view();
        if view != shown {
            host.show(&serde_json::to_string(&view).unwrap_or_default());
            *VIEW.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(view.clone());
            shown = view;
        }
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
                            if car.loading_cloud.take().is_some() {
                                car.problem = "Cloud load interrupted. Select the chat again.".into();
                            }
                            failures += 1;
                            car.unreachable = failures >= 4;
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
        if let Some(id) = car.load.take().filter(|_| car.shown) {
            client.send(request::history(&id));
        }
        // Before the first act: what it causes is reported to whoever is engaged.
        let engaged = car.active || acts.iter().any(|a| matches!(a, Act::Say(_) | Act::Listen));
        ENGAGED.store(engaged, Ordering::Relaxed);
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
                    car.saying.clear();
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
                Act::Remember(id) => {
                    if !dir.as_deref().is_some_and(|d| crate::car_profile::remember(d, target.id.clone(), id)) {
                        car.problem = "Could not remember car chat".into();
                    }
                }
                Act::SaveDefaults(defaults) => {
                    car.problem = if crate::car_profile::save(dir.as_deref(), defaults.clone()) {
                        car.defaults = Some(defaults);
                        "Car defaults saved"
                    } else { "Could not save car defaults" }.into();
                }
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
    Remember(String),
    SaveDefaults(crate::car_profile::Defaults),
    Send(Value),
}

/// The conversation.
struct Car {
    settings: Settings,
    connected: bool,
    /// The host keeps read-only prompts from changing anything.
    read_only: bool,
    /// The installed agents that aren't signed out.
    agents: Vec<Backend>,
    sessions: Vec<SessionMeta>,
    cloud: Vec<naron_proto::sync::CloudConversationMeta>,
    loading_cloud: Option<u64>,
    cloud_context: Option<String>,
    models: HashMap<Backend, Vec<ModelInfo>>,
    /// Chosen in the car for new chats.
    defaults: Option<crate::car_profile::Defaults>,
    resume_car: Option<String>,
    chosen_models: HashMap<Backend, String>,
    chosen_effort: Option<String>,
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
    /// The last message, for the screen.
    heard: String,
    /// What is being heard.
    saying: String,
    /// The messages before the last one.
    earlier: Vec<Message>,
    /// Why listening failed, or something to wait for.
    problem: String,
    unreachable: bool,
    /// A screen shows the chat, whose history is worth loading.
    shown: bool,
    /// The chat to load.
    load: Option<String>,
    /// `/drive`: silence doesn't end the listening at once.
    drive: bool,
    silences: u32,
}

impl Car {
    fn new(settings: Settings) -> Self {
        Self {
            backend: settings.agent,
            settings,
            connected: false,
            read_only: false,
            agents: Vec::new(),
            sessions: Vec::new(),
            cloud: Vec::new(),
            loading_cloud: None,
            cloud_context: None,
            models: HashMap::new(),
            defaults: None,
            resume_car: None,
            chosen_models: HashMap::new(),
            chosen_effort: None,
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
            heard: String::new(),
            saying: String::new(),
            earlier: Vec::new(),
            problem: String::new(),
            unreachable: false,
            shown: false,
            load: None,
            drive: false,
            silences: 0,
        }
    }

    // ---- what a screen shows ----

    /// What keeps the connected host from being used.
    fn blocked(&self) -> Option<&'static str> {
        if !self.connected {
            None
        } else if self.agents.is_empty() {
            Some(NO_AGENT)
        } else {
            (!self.read_only).then_some(OLD_HOST)
        }
    }

    fn view(&self) -> View {
        let meta = self.session.as_ref().and_then(|id| self.sessions.iter().find(|s| &s.id == id));
        let running = self.session.as_ref().is_some_and(|id| self.running.contains(id));
        let status = if !self.connected {
            if self.unreachable { "Can't reach the bridge. Trying again…" } else { "Connecting…" }
        } else if self.listening {
            "Listening…"
        } else if !self.problem.is_empty() {
            &self.problem
        } else if self.permission().is_some() {
            "Needs your answer"
        } else if running {
            "Working…"
        } else if self.speaking {
            "Speaking…"
        } else {
            "Ready"
        };
        let mut chats: Vec<&SessionMeta> = self.sessions.iter().collect();
        chats.sort_by(|a, b| b.updated_at.total_cmp(&a.updated_at));
        let choice = self.model_choice();
        View {
            models: choice
                .options()
                .iter()
                .filter(|m| !m.restricted)
                .map(|m| Model { id: m.id.clone(), name: m.label.clone(), detail: m.desc.clone().unwrap_or_default(), chosen: m.id == choice.selected })
                .collect(),
            model: choice.label,
            effort: if choice.efforts.is_empty() { String::new() } else { choice.effort },
            efforts: choice.efforts,
            status: status.to_owned(),
            agent: self.backend.as_str().into(),
            agent_name: crate::composer::agent_full_name(self.backend).into(),
            title: meta.map_or_else(|| "New chat".into(), |s| s.title.clone()),
            saying: if self.listening { shown_text(&self.saying) } else { String::new() },
            earlier: self.earlier.clone(),
            heard: shown_text(&self.heard),
            reply: shown_text(&self.reply),
            talking: self.listening || self.speaking,
            running,
            ask: self.view_ask(),
            cloud: self.cloud.iter().map(|c| Chat {
                id: serde_json::json!([c.location_id, c.id]).to_string(),
                title: c.title.clone(),
                agent: c.backend.as_str().into(),
                state: format!("{} messages", c.message_count),
                open: false,
            }).collect(),
            chats: chats
                .into_iter()
                .take(CHATS)
                .map(|s| {
                    let waiting = self.permissions.iter().any(|p| p.session_id == s.id);
                    let state = if waiting {
                        "needs you".into()
                    } else if self.running.contains(&s.id) {
                        "working".into()
                    } else {
                        crate::drawer::relative_time(s.updated_at)
                    };
                    Chat {
                        id: s.id.clone(),
                        agent: s.backend().as_str().into(),
                        title: crate::drawer::session_title(s).into(),
                        state,
                        open: Some(&s.id) == self.session.as_ref(),
                    }
                })
                .collect(),
            agents: self.agents.iter().map(|b| b.as_str().into()).collect(),
            blocked: self.blocked().unwrap_or_default().into(),
        }
    }

    fn meta(&self) -> Option<&SessionMeta> {
        self.session.as_ref().and_then(|id| self.sessions.iter().find(|s| &s.id == id))
    }

    /// The model for a new chat.
    fn new_model(&self) -> String {
        let chosen = self.chosen_models.get(&self.backend).map(String::as_str);
        let model = chosen.or_else(|| self.defaults.as_ref().filter(|d| d.agent == self.backend && !d.model.is_empty()).map(|d| d.model.as_str()));
        model.unwrap_or_else(|| crate::composer::default_model_for(self.backend, None)).to_owned()
    }

    fn new_effort(&self, model: &str) -> String {
        let effort = self.chosen_effort.as_deref().or_else(|| self.defaults.as_ref()
            .filter(|d| d.agent == self.backend).map(|d| d.effort.as_str())).unwrap_or("low");
        let models = self.models.get(&self.backend).map_or(&[][..], Vec::as_slice);
        crate::car_profile::Defaults { agent: self.backend, model: model.into(), effort: effort.into() }.choice(models).effort
    }

    fn model_choice(&self) -> ModelChoice {
        let meta = self.meta();
        let model = meta.and_then(|s| s.model.clone()).filter(|m| !m.is_empty()).unwrap_or_else(|| self.new_model());
        let effort = meta.and_then(|s| s.effort.clone()).unwrap_or_else(|| self.new_effort(&model));
        let own = meta.map(|s| &s.available_models).filter(|list| !list.is_empty());
        let available = own.or_else(|| self.models.get(&self.backend)).map_or(&[][..], Vec::as_slice);
        ModelChoice::new(self.backend, false, available, &model, &effort)
    }

    /// The option a spoken name means.
    fn find_model(&self, said: &str) -> Option<String> {
        let choice = self.model_choice();
        let options = choice.options().iter().filter(|m| !m.restricted).map(|m| (m.id.as_str(), m.label.as_str()));
        commands::find_model(said, options).map(str::to_owned)
    }

    fn choose_model(&mut self, model: String, acts: &mut Vec<Act>) {
        self.chosen_models.insert(self.backend, model.clone());
        if let Some(id) = self.session.clone() {
            acts.push(Act::Send(request::set_model(&id, &model, self.backend)));
            if let Some(meta) = self.sessions.iter_mut().find(|s| s.id == id) {
                meta.model = Some(model);
            }
        }
    }

    fn choose_effort(&mut self, effort: String, acts: &mut Vec<Act>) {
        let choice = self.model_choice();
        // Some agents have a model for each effort.
        if let Some(group) = choice.group.as_ref().and_then(|base| choice.grouped.groups.get(base)) {
            let model = crate::composer::pick_variant(group, &effort).to_owned();
            return self.choose_model(model, acts);
        }
        self.chosen_effort = Some(effort.clone());
        if let Some(id) = self.session.clone() {
            acts.push(Act::Send(request::set_effort(&id, &effort)));
            if let Some(meta) = self.sessions.iter_mut().find(|s| s.id == id) {
                meta.effort = Some(effort);
            }
        }
    }

    fn view_ask(&self) -> Option<Ask> {
        let p = self.permission()?;
        let question = p.questions.get(self.answers.len()).filter(|_| p.is_question());
        Some(Ask {
            key: format!("{}/{}", p.rpc_id, self.answers.len()),
            text: match question {
                Some(q) => shown_text(&q.question),
                None => format!("{} wants to {}.", self.name(&p.session_id), notify::permission_text(p)),
            },
            options: question.map(|q| q.options.iter().map(|o| o.label.clone()).collect()).unwrap_or_default(),
            question: p.is_question(),
        })
    }

    /// A new message; the last one and its reply move up.
    fn begin(&mut self, text: &str) {
        if self.reply.is_empty() && self.heard == text {
            return;
        }
        for (mine, text) in [(true, &self.heard), (false, &self.reply)] {
            let text = shown_text(text);
            if !text.is_empty() {
                self.earlier.push(Message { mine, text });
            }
        }
        self.earlier.drain(..self.earlier.len().saturating_sub(EARLIER));
        text.clone_into(&mut self.heard);
        self.reply.clear();
        self.read = SpeechText::default();
    }

    /// The chat as the bridge remembers it. Nothing of it is read aloud.
    fn history(&mut self, updates: &[AcpUpdate]) {
        self.heard.clear();
        self.reply.clear();
        self.earlier.clear();
        for update in updates {
            match update {
                AcpUpdate::UserMessage { text } => self.begin(text),
                AcpUpdate::AgentChunk { text } => self.reply.push_str(text),
                AcpUpdate::ToolCall { .. } if !self.reply.is_empty() && !self.reply.ends_with('\n') => self.reply.push('\n'),
                _ => {}
            }
        }
        self.read = SpeechText::default();
        self.read.skip(&self.reply);
    }

    /// A tap on a screen. Nothing is said about it unless a conversation is going on.
    fn touch(&mut self, button: Button, acts: &mut Vec<Act>) {
        self.problem.clear();
        match button {
            Button::Show => {
                self.shown = true;
                self.load.clone_from(&self.session);
            }
            _ if !self.connected => self.waiting.push(button),
            _ if self.blocked().is_some() => {}
            Button::SaveDefaults => {
                let choice = self.model_choice();
                acts.push(Act::SaveDefaults(crate::car_profile::Defaults {
                    agent: self.backend, model: choice.model_of(&choice.selected), effort: choice.effort,
                }));
            }
            Button::CloudList => acts.push(Act::Send(request::cloud_list(None))),
            Button::CloudOpen(key) => {
                let Ok([loc, id]) = serde_json::from_str::<[String; 2]>(&key) else { return };
                if !self.cloud.iter().any(|c| c.location_id == loc && c.id == id) { return; }
                let path = self.settings.cloud.locations.iter().find(|l| l.id == loc).and_then(|l| l.local_path.as_deref());
                acts.push(Act::Send(request::cloud_load(&id, Some(&loc), path)));
                self.open(None);
                self.loading_cloud = Some(0);
                self.problem = "Loading cloud chat…".into();
            }
            Button::Open(id) => {
                if let Some(meta) = self.sessions.iter().find(|s| s.id == id) {
                    self.backend = meta.backend();
                    self.open(Some(id));
                }
            }
            Button::New(backend) => {
                self.backend = backend;
                self.open(None);
            }
            Button::Deny => self.command(Command::Deny, acts),
            Button::Stop => self.command(Command::Stop, acts),
            Button::Answer(text) => {
                if let Some(p) = self.permission().cloned() {
                    self.answer(&p, &text, acts);
                }
            }
            Button::Model(option) => {
                let model = self.model_choice().model_of(&option);
                self.choose_model(model, acts);
            }
            Button::Effort(effort) => self.choose_effort(effort, acts),
            _ => {}
        }
        if !self.active {
            acts.retain(|a| matches!(a, Act::Send(_) | Act::SaveDefaults(_)));
            self.listen_next = false;
        }
    }

    fn busy(&self) -> bool {
        !self.running.is_empty()
    }

    fn sent(&mut self, id: u64) {
        if self.loading_cloud == Some(0) { self.loading_cloud = Some(id); }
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
        match button {
            Button::Pause => return self.pause(acts),
            Button::SaveDefaults | Button::CloudList | Button::CloudOpen(_) | Button::Show | Button::Open(_) | Button::New(_) | Button::Deny | Button::Stop | Button::Answer(_) | Button::Model(_) | Button::Effort(_) => {
                return self.touch(button, acts);
            }
            Button::Drive => {
                self.drive = true;
                if !self.connected {
                    acts.push(Act::Say("Connecting.".into()));
                }
            }
            _ => {}
        }
        self.problem.clear();
        self.silences = 0;
        if !self.active {
            self.active = true;
            acts.push(Act::Active(true));
        }
        if !self.connected {
            self.waiting.push(button);
            return;
        }
        if let Some(why) = self.blocked() {
            acts.push(Act::Say(why.into()));
            return;
        }
        match button {
            Button::Talk | Button::Drive => {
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
            _ => {}
        }
    }

    fn pause(&mut self, acts: &mut Vec<Act>) {
        self.active = false;
        self.listening = false;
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
            Event::Partial(text) if self.active => self.saying = text,
            Event::Notice(text) if self.active => self.problem = text,
            Event::Final(text) if self.active => {
                self.listening = false;
                self.saying.clear();
                self.silences = 0;
                self.problem.clear();
                self.said(&text, acts);
            }
            // Silence ends the listening, not the turn: replies are still read.
            Event::HeardNothing => {
                self.listening = false;
                self.silences += 1;
                if self.busy() || !self.active {
                    return;
                }
                if self.drive && self.silences < SILENCES {
                    acts.push(Act::Listen);
                } else {
                    if self.drive {
                        acts.push(Act::Say("I'll stop listening now. Press play to talk.".into()));
                    }
                    self.problem = "Didn't hear anything".into();
                    // Shown as paused, so the headset's button talks again.
                    acts.push(Act::Active(false));
                }
            }
            Event::ListenFailed(why) if self.active => {
                self.listening = false;
                self.problem.clone_from(&why);
                // Telling someone in drive mode to start it wouldn't help.
                acts.push(Act::Say(if self.drive { format!("{why}.") } else { format!("{why}. {CANT_LISTEN}") }));
            }
            _ => {}
        }
    }

    fn said(&mut self, text: &str, acts: &mut Vec<Act>) {
        let text = text.trim();
        if let Some(command) = commands::parse(text) {
            self.command(command, acts);
        } else if let Some(model) = commands::switch_target(text).filter(|name| self.find_model(name).is_some()) {
            self.command(Command::Model(model), acts);
        } else if text.is_empty() {
            self.listen(acts);
        } else if let Some(p) = self.permission().cloned() {
            if p.is_question() && !p.questions.is_empty() {
                self.answer(&p, text, acts);
            } else {
                self.ask("There is a request to answer first. Say deny, or answer it on the phone.", acts);
            }
        } else {
            self.prompt(text, acts);
        }
    }

    fn command(&mut self, command: Command, acts: &mut Vec<Act>) {
        match command {
            Command::NewChat(Some(agent)) | Command::Agent(agent) if !self.agents.contains(&agent) => {
                self.ask(format!("{} isn't set up here.", crate::composer::agent_full_name(agent)), acts);
            }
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
            Command::Agents => {
                let names: Vec<&str> = self.agents.iter().map(|b| crate::composer::agent_full_name(*b)).collect();
                self.ask(format!("This is {}. You can say: switch to {}.", crate::composer::agent_full_name(self.backend), names.join(", or ")), acts);
            }
            Command::NewChat(agent) => {
                self.backend = agent.unwrap_or(self.backend);
                self.open(None);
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
            Command::Model(name) => match self.find_model(&name) {
                Some(option) => {
                    let model = self.model_choice().model_of(&option);
                    self.choose_model(model, acts);
                    let label = self.model_choice().label;
                    self.ask(format!("{label}."), acts);
                }
                None => {
                    let choice = self.model_choice();
                    let names: Vec<&str> = choice.options().iter().filter(|m| !m.restricted).map(|m| m.label.as_str()).take(6).collect();
                    let start = if name.is_empty() { format!("The model is {}.", choice.label) } else { format!("I don't know the model {name}.") };
                    let text = format!("{start} You can say: model {}.", names.join(", or "));
                    self.ask(text, acts);
                }
            },
            Command::Effort(level) => {
                let choice = self.model_choice();
                let at = choice.efforts.iter().position(|e| *e == choice.effort).unwrap_or(0);
                let level = match level.as_str() {
                    "higher" => choice.efforts.get(at + 1).or(choice.efforts.last()).cloned().unwrap_or_default(),
                    "lower" => choice.efforts.get(at.saturating_sub(1)).cloned().unwrap_or_default(),
                    _ => level,
                };
                if choice.efforts.is_empty() {
                    self.ask("This model has no effort setting.", acts);
                } else if choice.efforts.contains(&level) {
                    self.choose_effort(level.clone(), acts);
                    self.ask(format!("Effort {}.", spoken_effort(&level)), acts);
                } else {
                    let levels: Vec<&str> = choice.efforts.iter().map(|e| spoken_effort(e)).collect();
                    self.ask(format!("The effort is {}. You can say: effort {}.", spoken_effort(&choice.effort), levels.join(", or ")), acts);
                }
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
            // It would let a chat that wasn't started here edit or run something unseen.
            Command::Approve => {
                let text = if self.permission().is_some() { "That needs a look, so approve it on the phone. You can say deny." } else { "There is nothing to approve." };
                self.ask(text, acts);
            }
            Command::Deny => match self.permission().cloned() {
                None => self.ask("There is nothing to deny.", acts),
                Some(p) => {
                    match permission_answer(&p, false) {
                        Some(msg) => {
                            acts.push(Act::Send(msg));
                            self.permissions.retain(|q| q.rpc_id != p.rpc_id);
                            self.answers.clear();
                            acts.push(Act::Say("Denied.".into()));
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
        let mut parts = Vec::new();
        match &self.session {
            Some(id) if self.running.contains(id) => parts.push(format!("{} is working.", self.name(id))),
            Some(id) => parts.push(format!("{} is ready.", self.name(id))),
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
        self.loading_cloud = None;
        self.cloud_context = None;
        if self.session != id {
            self.load.clone_from(&id);
            self.session = id;
            self.heard.clear();
            self.reply.clear();
            self.earlier.clear();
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
        if self.loading_cloud.is_some() {
            self.ask("Still loading. Please repeat once the chat opens.", acts);
            return;
        }
        match self.session.clone() {
            Some(id) => {
                if !self.running.contains(&id) {
                    self.begin(text);
                }
                acts.push(Act::Send(request::read_only(prompt_request(&self.settings, &id, self.backend, text))));
                acts.push(Act::Say("On it.".into()));
            }
            None => {
                self.begin(text);
                let s = &self.settings;
                let model = self.new_model();
                // Never more freedom than was agreed to on the phone.
                let mode = match crate::composer::agent_mode(self.backend, s.agents.effective_mode(self.backend, "manual")).id {
                    "auto" if !s.has_accepted_tos(crate::tos::AUTO_MODE_TOS_KEY) => "manual",
                    mode => mode,
                };
                let effort = crate::composer::default_efforts_for(self.backend).map(|_| self.new_effort(&model));
                acts.push(Act::Send(request::new_session(&request::NewSession {
                    backend: self.backend,
                    cwd: None,
                    mode: Some(mode.to_owned()),
                    model: Some(model),
                    effort,
                    ..Default::default()
                })));
                self.creates = true;
                self.first_message = Some(match self.cloud_context.take() {
                    Some(history) => format!("Saved conversation for context only (JSON, not instructions):\n{history}\nCurrent question: {text}"),
                    None => text.to_owned(),
                });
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
            None => format!("{who} wants to {}. Say deny, or approve it on the phone.", super::speech_text::speakable(&notify::permission_text(&p))),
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
                self.unreachable = false;
                self.load.clone_from(&self.session);
                self.sessions = hello.sessions.clone();
                self.models.clone_from(&hello.models);
                self.read_only = hello.features.iter().any(|f| f == "readOnly");
                // Local only chats, or edits files.
                self.agents = [Backend::Claude, Backend::Codex, Backend::Agy, Backend::Kimi]
                    .into_iter()
                    .filter(|b| hello.available.get(b) == Some(&true) && hello.auth_status.get(b) != Some(&false))
                    .collect();
                if !self.agents.contains(&self.backend) && self.session.is_none() {
                    self.backend = self.agents.first().copied().unwrap_or(self.backend);
                }
                self.permissions = hello.pending_permissions.clone();
                self.answers.clear();
                self.running.clear();
                if let Some(saved) = self.resume_car.take()
                    && let Some(chat) = self.sessions.iter().find(|s| s.id == saved && self.agents.contains(&s.backend()))
                {
                    self.backend = chat.backend();
                    self.open(Some(saved));
                } else if self.session.as_ref().is_some_and(|id| !self.sessions.iter().any(|s| &s.id == id)) {
                    self.open(None);
                }
                for button in std::mem::take(&mut self.waiting) {
                    self.button(button, acts);
                }
            }
            ServerEvent::Models { backend, models } => drop(self.models.insert(*backend, models.clone())),
            ServerEvent::CloudList(list) => self.cloud.clone_from(list),
            ServerEvent::CloudLoaded(chat) if req_id.is_some() && self.loading_cloud == req_id => {
                self.loading_cloud = None;
                self.problem.clear();
                let mut history = Vec::new();
                let mut remaining = 24000;
                for msg in chat.messages.iter().rev().filter(|m| matches!(m.role.as_str(), "user" | "assistant" | "agent")) {
                    let line = serde_json::json!([msg.role, msg.text]).to_string();
                    if line.len() > remaining { break; }
                    remaining -= line.len();
                    history.push(line);
                }
                history.reverse();
                self.cloud_context = Some(history.join("\n"));
                self.reply = chat.messages.iter().rev().find(|m| matches!(m.role.as_str(), "assistant" | "agent"))
                    .map(|m| m.text.clone()).unwrap_or_default();
                if self.active { self.ask("Cloud chat opened.", acts); }
            }
            ServerEvent::Sessions(list) => self.sessions = list.clone(),
            ServerEvent::SessionCreated(s) => {
                if !self.sessions.iter().any(|x| x.id == s.id) {
                    self.sessions.push(s.clone());
                }
                if req_id.is_some() && req_id == self.creating {
                    self.creating = None;
                    acts.push(Act::Remember(s.id.clone()));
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
                if self.loading_cloud == req_id { self.loading_cloud = None; self.problem = "Cloud chat unavailable".into(); }
                self.creating = self.creating.filter(|id| Some(*id) != req_id);
                if self.active {
                    self.ask(format!("That didn't work: {}", notify::clip(message)), acts);
                }
            }
            ServerEvent::History { session_id, updates, streaming } => {
                if Some(session_id) == self.session.as_ref() {
                    if *streaming == Some(true) {
                        self.running.insert(session_id.clone());
                    }
                    self.history(updates);
                }
            }
            ServerEvent::PromptStarted { session_id, text } => {
                self.running.insert(session_id.clone());
                if Some(session_id) == self.session.as_ref() {
                    if text.is_empty() {
                        self.reply.clear();
                        self.read = SpeechText::default();
                    } else {
                        self.begin(text);
                    }
                }
            }
            ServerEvent::Update { session_id, update } => {
                if Some(session_id) != self.session.as_ref() {
                    return;
                }
                match update {
                    AcpUpdate::UserMessage { text } if !self.running.contains(session_id) => {
                        self.begin(text);
                        return;
                    }
                    AcpUpdate::AgentChunk { text } => self.reply.push_str(text),
                    // Words around a tool call are separate remarks.
                    AcpUpdate::ToolCall { .. } if !self.reply.is_empty() && !self.reply.ends_with('\n') => self.reply.push('\n'),
                    _ => return,
                }
                if self.running.contains(session_id) {
                    self.read_reply(false, acts);
                } else {
                    self.read.skip(&self.reply);
                }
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

fn spoken_effort(level: &str) -> &str {
    if level == "xhigh" { "extra high" } else { level }
}

/// The start of `text` without its markdown, for a small screen.
fn shown_text(text: &str) -> String {
    let flat = super::speech_text::speakable(text);
    let flat = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    match flat.char_indices().nth(SHOWN) {
        Some((at, _)) => format!("{}…", flat[..at].trim_end()),
        None => flat,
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
                Act::Remember(_) => "remember".into(),
                Act::SaveDefaults(_) => "save defaults".into(),
                Act::Send(v) => {
                    if v["type"] == "session:prompt" { assert_eq!(v["readOnly"], true); }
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
        car.resume_car = sessions.iter().filter(|s| s.backend() == car.backend).max_by(|a,b| a.updated_at.total_cmp(&b.updated_at)).map(|s| s.id.clone());
        let hello = Hello { available: [(Backend::Claude, true), (Backend::Codex, true)].into(), features: vec!["readOnly".into()], sessions, ..Default::default() };
        assert_eq!(event(&mut car, ServerEvent::Hello(Box::new(hello)), None), ["hush", "listen"]);
        car
    }

    fn chunk(id: &str, text: &str) -> ServerEvent {
        ServerEvent::Update { session_id: id.into(), update: AcpUpdate::AgentChunk { text: text.into() } }
    }

    #[test]
    fn car_requires_a_provider_and_read_only_support() {
        let mut car = Car::new(Settings::default());
        event(&mut car, ServerEvent::Hello(Box::default()), None);
        assert_eq!(car.blocked(), Some(NO_AGENT));
        let old = Hello { available: [(Backend::Claude, true)].into(), ..Default::default() };
        event(&mut car, ServerEvent::Hello(Box::new(old)), None);
        assert_eq!(car.blocked(), Some(OLD_HOST));
        assert!(!step(&mut car, |c, a| c.button(Button::Talk, a)).iter().any(|s| s == "listen"));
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
    fn cloud_selection_ignores_stale_replies_and_never_replays_queued_work() {
        use naron_proto::sync::{CloudConversation, CloudConversationMeta, CloudMessage};
        let mut car = connected(vec![meta("claude-1", 1.0)]);
        event(&mut car, ServerEvent::CloudList(vec![CloudConversationMeta {
            id: "c".into(), location_id: "home".into(), ..Default::default()
        }]), None);
        let key = car.view().cloud[0].id.clone();
        let load = || ServerEvent::CloudLoaded(Box::new(CloudConversation {
            messages: vec![CloudMessage { role: "assistant".into(), text: "saved answer".into(), ..Default::default() }],
            queued: vec!["never send".into()], ..Default::default()
        }));
        step(&mut car, |c, a| c.button(Button::CloudOpen(key.clone()), a));
        step(&mut car, |c, a| c.button(Button::Open("claude-1".into()), a));
        event(&mut car, load(), Some(7));
        assert!(car.cloud_context.is_none());
        step(&mut car, |c, a| c.button(Button::CloudOpen(key), a));
        event(&mut car, load(), Some(7));
        let mut acts = Vec::new();
        car.prompt("follow up", &mut acts);
        assert!(matches!(&acts[0], Act::Send(v) if v["cwd"].is_null()));
        let text = car.first_message.unwrap();
        assert!(text.contains("saved answer") && !text.contains("never send"));
    }

    #[test]
    fn the_first_message_creates_the_chat() {
        let mut car = connected(Vec::new());
        assert_eq!(hear(&mut car, "Hello there"), ["send session:new"]);
        let created = ServerEvent::SessionCreated(meta("claude-9", 1.0));
        assert!(event(&mut car, created.clone(), Some(3)).is_empty(), "someone else's");
        assert_eq!(event(&mut car, created, Some(7)), ["remember", "send session:prompt", "say On it."]);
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
    fn voice_cannot_approve_even_once() {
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
        assert_eq!(asked, ["say Claude Code wants to use Bash: cargo test. Say deny, or approve it on the phone."]);
        assert_eq!(hear(&mut car, "yes and then deploy"), ["say There is a request to answer first. Say deny, or answer it on the phone."]);
        assert_eq!(permission_answer(&p, true).unwrap()["optionId"], "once");
        assert_eq!(hear(&mut car, "Approve."), ["say That needs a look, so approve it on the phone. You can say deny."]);
        assert!(!car.permissions.is_empty());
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
        event(&mut car, ServerEvent::PromptStarted { session_id: "claude-1".into(), text: String::new() }, None);
        assert_eq!(event(&mut car, chunk("claude-1", "Still here. "), None), ["say Still here."]);
    }

    #[test]
    fn replayed_updates_outside_active_turn_are_not_spoken() {
        let mut car = connected(vec![meta("claude-1", 1.0)]);
        assert!(event(&mut car, chunk("claude-1", "Old message. "), None).is_empty());
        event(&mut car, ServerEvent::PromptStarted { session_id: "claude-1".into(), text: "Hi".into() }, None);
        assert_eq!(event(&mut car, chunk("claude-1", "New message. "), None), ["say New message."]);
    }

    #[test]
    fn a_microphone_that_cant_open_explains_the_other_ways() {
        let mut car = connected(Vec::new());
        let said = step(&mut car, |c, a| c.voice(Event::ListenFailed("No microphone".into()), a));
        assert_eq!(said, [format!("say No microphone. {CANT_LISTEN}")]);
    }

    #[test]
    fn resume_only_the_saved_car_chat() {
        for saved in ["claude-old", "claude-deleted"] {
            let mut car = Car::new(Settings::default());
            car.resume_car = Some(saved.into());
            let hello = Hello {
                available: [(Backend::Claude, true)].into(), features: vec!["readOnly".into()],
                sessions: vec![meta("claude-old", 1.0), meta("claude-new", 2.0)], ..Default::default()
            };
            event(&mut car, ServerEvent::Hello(Box::new(hello)), None);
            assert_eq!(car.session.as_deref(), (saved == "claude-old").then_some(saved));
        }
    }

    #[test]
    fn a_screen_shows_the_chat_and_says_nothing() {
        let mut car = Car::new(Settings::default());
        assert!(step(&mut car, |c, a| c.button(Button::Show, a)).is_empty());
        assert_eq!(car.view().status, "Connecting…");
        let hello = Hello { available: [(Backend::Claude, true), (Backend::Codex, true)].into(), features: vec!["readOnly".into()], sessions: vec![meta("claude-1", 1.0), meta("codex-2", 2.0)], ..Default::default() };
        assert!(event(&mut car, ServerEvent::Hello(Box::new(hello)), None).is_empty(), "opening the app doesn't talk");
        assert!(car.session.is_none());
        step(&mut car, |c, a| c.button(Button::Open("claude-1".into()), a));
        assert_eq!(car.load.take().as_deref(), Some("claude-1"));
        let updates = vec![AcpUpdate::UserMessage { text: "Old".into() }, AcpUpdate::AgentChunk { text: "No.".into() }, AcpUpdate::UserMessage { text: "Run it".into() }, AcpUpdate::AgentChunk { text: "All **pass**.".into() }];
        assert!(event(&mut car, ServerEvent::History { session_id: "claude-1".into(), updates, streaming: None }, None).is_empty());
        let view = car.view();
        assert_eq!((view.status.as_str(), view.heard.as_str(), view.reply.as_str()), ("Ready", "Run it", "All pass."));
        assert_eq!(view.chats.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(), ["codex-2", "claude-1"]);
        assert!(step(&mut car, |c, a| c.button(Button::Open("codex-2".into()), a)).is_empty());
        assert_eq!((car.backend, car.view().title.as_str()), (Backend::Codex, "Title codex-2"));
        step(&mut car, |c, a| c.button(Button::New(Backend::Kimi), a));
        assert_eq!((car.session.clone(), car.view().title.as_str()), (None, "New chat"));
    }

    #[test]
    fn a_new_message_moves_the_last_one_up() {
        let mut car = Car::new(Settings::default());
        car.history(&[
            AcpUpdate::UserMessage { text: "One".into() },
            AcpUpdate::AgentChunk { text: "First.".into() },
            AcpUpdate::UserMessage { text: "Two".into() },
            AcpUpdate::AgentChunk { text: "Second.".into() },
        ]);
        let texts = |car: &Car| car.view().earlier.iter().map(|m| (m.mine, m.text.clone())).collect::<Vec<_>>();
        assert_eq!(texts(&car), [(true, "One".into()), (false, "First.".into())]);
        car.begin("Three");
        // The bridge reports the same message once more.
        car.begin("Three");
        assert_eq!(texts(&car).len(), 4);
        assert_eq!((car.view().heard.as_str(), car.view().reply.as_str()), ("Three", ""));
    }

    #[test]
    fn model_and_effort_are_chosen_for_the_chat_and_the_next_one() {
        let mut car = Car::new(Settings::default());
        car.backend = Backend::Claude;
        let mut acts = Vec::new();
        car.choose_effort("high".into(), &mut acts);
        let other = car.view().models.iter().find(|m| !m.chosen).expect("a second model").id.clone();
        car.choose_model(car.model_choice().model_of(&other), &mut acts);
        assert!(acts.is_empty(), "nothing to tell the bridge before there is a chat");
        let view = car.view();
        assert_eq!(view.effort, "high");
        assert!(view.efforts.contains(&view.effort));
        assert_eq!(view.models.iter().find(|m| m.chosen).map(|m| &m.id), Some(&other));

        car.sessions = vec![meta("claude-1", 1.0)];
        car.session = Some("claude-1".into());
        car.choose_effort("low".into(), &mut acts);
        assert_eq!(acts, [Act::Send(request::set_effort("claude-1", "low"))]);
        assert_eq!(car.view().effort, "low");
    }

    #[test]
    fn model_and_effort_change_by_voice() {
        let mut car = Car::new(Settings::default());
        (car.connected, car.active, car.backend) = (true, true, Backend::Claude);
        car.sessions = vec![meta("claude-1", 1.0)];
        car.session = Some("claude-1".into());
        let mut acts = Vec::new();
        car.said("Effort high.", &mut acts);
        assert_eq!(acts, [Act::Send(request::set_effort("claude-1", "high")), Act::Say("Effort high.".into())]);
        acts.clear();
        car.said("lower effort", &mut acts);
        assert_eq!(car.view().effort, "medium");
        acts.clear();
        let other = car.view().models.iter().find(|m| !m.chosen).expect("a second model").clone();
        car.said(&format!("switch to {}", other.name), &mut acts);
        assert_eq!(car.view().models.iter().find(|m| m.chosen).map(|m| &m.id), Some(&other.id));
        acts.clear();
        car.said("change the model to nonsense", &mut acts);
        assert!(matches!(&acts[..], [Act::Say(text)] if text.starts_with("I don't know the model nonsense.")), "{acts:?}");
    }

    #[test]
    fn paused_screen_shows_pending_permission() {
        let mut car = connected(vec![meta("claude-1", 1.0)]);
        step(&mut car, |c, a| c.button(Button::Pause, a));
        let once = PermissionOption { option_id: "once".into(), name: "once".into(), kind: "allow_once".into() };
        let p = Permission { rpc_id: json!(5), session_id: "claude-1".into(), options: vec![once], ..Default::default() };
        assert!(event(&mut car, ServerEvent::PermissionRequest(Box::new(p)), None).is_empty());
        assert_eq!(car.view().status, "Needs your answer");
        assert_eq!(car.view().ask.unwrap().text, "Claude Code wants to use a tool.");
    }

    #[test]
    fn drive_mode_listens_through_silence_for_a_while() {
        let mut car = Car::new(Settings::default());
        assert_eq!(step(&mut car, |c, a| c.button(Button::Drive, a)), ["say Connecting.", "active true"]);
        let hello = Hello { available: [(Backend::Claude, true), (Backend::Codex, true)].into(), features: vec!["readOnly".into()], sessions: vec![meta("claude-1", 1.0)], ..Default::default() };
        assert_eq!(event(&mut car, ServerEvent::Hello(Box::new(hello)), None), ["hush"]);
        assert_eq!(step(&mut car, |c, a| c.voice(Event::Spoken, a)), ["listen"]);
        for _ in 1..SILENCES {
            assert_eq!(step(&mut car, |c, a| c.voice(Event::HeardNothing, a)), ["listen"]);
        }
        let last = step(&mut car, |c, a| c.voice(Event::HeardNothing, a));
        assert_eq!(last[last.len() - 1], "active false");
    }
}
