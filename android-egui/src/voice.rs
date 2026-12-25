//! Voice: dictating a message and having replies read aloud, both with what the phone has
//! (Kotlin `Voice.kt`); nothing is bundled, and neither runs unless its button was tapped.
//!
//! The microphone takes the send button's place while the draft is empty; listening turns the
//! composer into the voice panel (`panel.rs`: planet, wave, live transcript). The loudspeaker in
//! the empty field switches reading aloud on and off (`Settings::read_aloud`). Replies are read
//! sentence by sentence while they stream (`speech_text.rs`). Hands-free use in the car is
//! `car.rs`.

pub mod car;
pub mod commands;
pub mod panel;
pub mod speech_text;
pub mod wave;

pub(crate) use crate::theme::lerp as mix;

use crate::composer::ComposerAction;
use crate::{NaronApp, fx, platform};
use naron_proto::chat::{ChatMessage, Role};
use speech_text::SpeechText;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use wave::Wave;

/// What `Voice.kt` reports.
#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Ready,
    Level(f32),
    Partial(String),
    Final(String),
    HeardNothing,
    ListenFailed(String),
    Speaking,
    /// Everything queued was spoken, or speaking was stopped.
    Spoken,
    SpeakFailed(String),
}

impl Event {
    /// The kinds of `Voice.kt`.
    pub fn from_native(kind: i32, text: String, level: f32) -> Option<Self> {
        Some(match kind {
            0 => Self::Ready,
            1 => Self::Level(level),
            2 => Self::Partial(text),
            3 => Self::Final(text),
            4 => Self::HeardNothing,
            5 => Self::ListenFailed(text),
            6 => Self::Speaking,
            7 => Self::Spoken,
            8 => Self::SpeakFailed(text),
            _ => return None,
        })
    }
}

static EVENTS: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());

/// From the platform, on any thread.
pub fn push_event(event: Event) {
    let Some(event) = car::take_event(event) else { return };
    let mut events = EVENTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    // Levels are only worth drawing now; without frames (in the background) they'd pile up.
    if events.len() > 256 {
        events.retain(|e| !matches!(e, Event::Level(_)));
    }
    events.push_back(event);
}

/// What happens with the text once listening ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Then {
    Insert,
    Send,
}

/// The recogniser answers within a second or so of being stopped; after this the text so far counts.
const FINISH_WAIT: Duration = Duration::from_secs(4);

/// One stretch of listening.
#[derive(Debug, Clone)]
pub struct Dictation {
    pub heard: String,
    pub wave: Wave,
    /// The microphone is open.
    pub ready: bool,
    /// The effects clock when it opened (its entrance).
    pub since: f64,
    pub then: Then,
    finishing: Option<Instant>,
}

impl Dictation {
    pub fn finishing(&self) -> bool {
        self.finishing.is_some()
    }

    fn new(since: f64) -> Self {
        Self { heard: String::new(), wave: Wave::default(), ready: false, since, then: Then::Insert, finishing: None }
    }
}

/// Follows the conversation on screen and hands over new sentences.
#[derive(Default)]
struct Reader {
    session: String,
    message: usize,
    text: SpeechText,
    /// Reading from here on; off = catch up silently first.
    following: bool,
}

impl Reader {
    /// The sentences that are new since the last call.
    fn read(&mut self, session: &str, messages: &[ChatMessage], streaming: bool) -> Vec<String> {
        // Another conversation, or its history arrived: what is already there isn't read.
        let known = messages.get(self.message).map(|m| m.text.len());
        if !self.following || self.session != session || known.is_none() {
            session.clone_into(&mut self.session);
            self.following = true;
            self.message = messages.len().saturating_sub(1);
            self.text = SpeechText::default();
            if let Some(m) = messages.last() {
                self.text.skip(&m.text);
            }
        }
        let mut out = Vec::new();
        while let Some(m) = messages.get(self.message) {
            let last = self.message + 1 == messages.len();
            let open = m.streaming || (last && streaming);
            if m.role == Role::Assistant {
                out.extend(std::iter::from_fn(|| self.text.next(&m.text, !open)));
            }
            if last {
                break;
            }
            self.message += 1;
            self.text = SpeechText::default();
        }
        out
    }

    /// The reply to a message sent now is read from its start, also in a new conversation.
    fn expect_reply(&mut self, session: &str, messages: &[ChatMessage]) {
        session.clone_into(&mut self.session);
        self.following = true;
        self.message = messages.iter().rposition(|m| m.role == Role::User).unwrap_or(0);
        self.text = SpeechText::default();
    }
}

#[derive(Default)]
pub struct Voice {
    pub dictation: Option<Dictation>,
    pub speaking: bool,
    can_listen: Option<bool>,
    reader: Reader,
}

impl Voice {
    pub fn can_listen(&mut self) -> bool {
        *self.can_listen.get_or_insert_with(platform::can_listen)
    }

    /// demo: as if the microphone were open, or a reply were being read.
    pub(crate) fn demo(listening: Option<&str>, time: f64) -> Self {
        let dictation = listening.map(|heard| Dictation { heard: heard.to_owned(), wave: Wave::speaking(time), ready: true, ..Dictation::new(time - 5.0) });
        Self { speaking: dictation.is_none(), dictation, can_listen: Some(true), ..Default::default() }
    }
}

/// `draft` with `heard` after it.
fn joined(draft: &str, heard: &str) -> String {
    let gap = if draft.is_empty() || draft.ends_with(char::is_whitespace) { "" } else { " " };
    format!("{draft}{gap}{}", heard.trim())
}

impl NaronApp {
    /// Once per frame, after the conversation took in its events.
    pub(crate) fn voice_tick(&mut self, ctx: &egui::Context) {
        let now = fx::Fx::of(ctx).time;
        let events = std::mem::take(&mut *EVENTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        for event in events {
            match (event, &mut self.voice.dictation) {
                (Event::Ready, Some(d)) => d.ready = true,
                (Event::Level(level), Some(d)) => d.wave.push(now, level),
                (Event::Partial(text), Some(d)) => d.heard = text,
                (Event::Final(text), Some(d)) => {
                    d.heard = text;
                    self.finish_dictation(ctx, None);
                }
                (Event::HeardNothing, Some(_)) => self.finish_dictation(ctx, Some("Didn’t hear anything")),
                (Event::ListenFailed(why), _) => self.finish_dictation(ctx, Some(&why)),
                (Event::Speaking, _) => self.voice.speaking = true,
                (Event::Spoken, _) => self.voice.speaking = false,
                (Event::SpeakFailed(why), _) => {
                    self.voice.speaking = false;
                    self.settings.read_aloud = false;
                    self.mark_dirty();
                    self.toast(why);
                }
                _ => {}
            }
        }
        if let Some(since) = self.voice.dictation.as_ref().and_then(|d| d.finishing) {
            match FINISH_WAIT.checked_sub(since.elapsed()) {
                Some(left) => ctx.request_repaint_after(left),
                None => {
                    platform::stop_listening(false);
                    self.finish_dictation(ctx, Some("Didn’t hear anything"));
                }
            }
        }
        self.read_aloud();
    }

    fn read_aloud(&mut self) {
        if !self.settings.read_aloud || self.voice.dictation.is_some() || car::engaged() {
            self.voice.reader.following = false;
            return;
        }
        // Until the history is here, "new" means nothing.
        if self.chat.needs_feedback() {
            return;
        }
        let session = self.active_session.clone().unwrap_or_default();
        if self.voice.speaking && self.voice.reader.following && self.voice.reader.session != session {
            self.silence();
        }
        for sentence in self.voice.reader.read(&session, self.chat.messages(), self.chat.is_streaming()) {
            platform::speak(&sentence);
        }
    }

    /// A message was sent: the last reply stops and the coming one is read from its start.
    pub(crate) fn voice_sent(&mut self, session: &str) {
        self.silence();
        if self.settings.read_aloud {
            self.voice.reader.expect_reply(session, self.chat.messages());
        }
    }

    pub(crate) fn silence(&mut self) {
        if (self.voice.speaking || self.settings.read_aloud) && !car::engaged() {
            platform::silence();
        }
        self.voice.speaking = false;
    }

    /// Opens the microphone, or closes it and keeps the text.
    pub(crate) fn dictate(&mut self, ctx: &egui::Context) {
        if self.voice.dictation.is_some() {
            self.end_dictation(ctx, Some(Then::Insert));
        } else if car::engaged() {
            self.toast("Drive mode has the microphone");
        } else if !self.voice.can_listen() {
            self.toast("This device has no speech recogniser");
        } else {
            self.silence();
            platform::hide_keyboard();
            self.active_tab = crate::ViewTab::Chat;
            self.composer.close_popups();
            self.voice.dictation = Some(Dictation::new(fx::Fx::of(ctx).time));
            if !platform::start_listening() {
                self.voice.dictation = None;
                self.toast("Couldn’t open the microphone");
            }
        }
        ctx.request_repaint();
    }

    /// Stops listening: with the text, or (`None`) dropping it.
    pub(crate) fn end_dictation(&mut self, ctx: &egui::Context, then: Option<Then>) {
        let Some(d) = &mut self.voice.dictation else { return };
        platform::stop_listening(then.is_some());
        match then {
            Some(then) => {
                d.then = then;
                d.finishing.get_or_insert_with(Instant::now);
            }
            None => self.voice.dictation = None,
        }
        ctx.request_repaint();
    }

    /// The recogniser is done; `problem` is only worth a word when nothing was heard.
    fn finish_dictation(&mut self, ctx: &egui::Context, problem: Option<&str>) {
        let heard = self.voice.dictation.take().map(|d| (d.heard.trim().to_owned(), d.then));
        let Some((text, then)) = heard.filter(|(text, _)| !text.is_empty()) else {
            if let Some(problem) = problem {
                self.toast(problem);
            }
            return;
        };
        let draft = joined(&self.composer.draft, &text);
        if then == Then::Send && self.composer.attachments.ready() && (!self.chat.is_streaming() || self.can_queue()) {
            self.composer.draft.clear();
            let message = self.composer.attachments.attach_to(&draft);
            self.handle_composer_action(ComposerAction::Send(message), ctx);
        } else {
            self.composer.insert_heard(draft);
        }
    }

    /// `/drive`: a hands-free conversation that goes on with the screen off, also through the car.
    pub(crate) fn drive(&mut self) {
        if car::engaged() {
            car::press(car::Button::Quit, || None);
            self.toast("Drive mode is off");
        } else if platform::start_drive_mode() {
            self.end_dictation_quietly();
            self.toast("Drive mode is on: just talk. Say help for commands");
        } else {
            self.toast("Drive mode needs a phone");
        }
    }

    fn end_dictation_quietly(&mut self) {
        self.voice.dictation = None;
        self.voice.speaking = false;
    }

    pub(crate) fn set_read_aloud(&mut self, on: bool) {
        if !on {
            self.silence();
        }
        self.settings.read_aloud = on;
        self.voice.reader.following = false;
        self.mark_dirty();
        self.toast(if on { "Replies are read aloud" } else { "Replies stay silent" });
    }

    /// `/speak`: the last reply, whether or not replies are read aloud.
    pub(crate) fn speak_last_reply(&mut self) {
        if car::engaged() {
            self.toast("Drive mode is speaking");
            return;
        }
        let Some(reply) = self.chat.last_reply().map(str::to_owned) else {
            self.toast("No reply to read yet");
            return;
        };
        self.silence();
        let mut speech = SpeechText::default();
        let mut any = false;
        while let Some(sentence) = speech.next(&reply, true) {
            platform::speak(&sentence);
            any = true;
        }
        if !any {
            self.toast("The last reply is only code");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use naron_proto::chat::ChatModel;
    use naron_proto::{AcpUpdate, ServerEvent};

    fn chunk(model: &mut ChatModel, text: &str) {
        let update = AcpUpdate::AgentChunk { text: text.into() };
        model.apply(&ServerEvent::Update { session_id: model.session_id.clone(), update });
    }

    #[test]
    fn only_what_comes_after_switching_it_on_is_read() {
        let mut model = ChatModel::new("claude-1");
        model.send("hi");
        chunk(&mut model, "An old sentence. And the start");
        let mut reader = Reader::default();
        assert!(reader.read("claude-1", &model.messages, true).is_empty());
        chunk(&mut model, " of one. Next. Unfin");
        assert_eq!(reader.read("claude-1", &model.messages, true), ["of one.", "Next."]);
        model.finish_stream();
        assert_eq!(reader.read("claude-1", &model.messages, false), ["Unfin"]);
        assert!(reader.read("claude-1", &model.messages, false).is_empty());
        // Another conversation's history stays silent.
        assert!(reader.read("claude-2", &model.messages, false).is_empty());
    }

    #[test]
    fn a_reply_is_read_from_its_start() {
        let mut model = ChatModel::new("claude-1");
        model.send("hi");
        chunk(&mut model, "Fast answer. Mo");
        let mut reader = Reader::default();
        reader.expect_reply("claude-1", &model.messages);
        assert_eq!(reader.read("claude-1", &model.messages, true), ["Fast answer."]);
        chunk(&mut model, "re.");
        model.send("again");
        chunk(&mut model, "Second.");
        model.finish_stream();
        assert_eq!(reader.read("claude-1", &model.messages, false), ["More.", "Second."]);
    }

    #[test]
    fn heard_text_goes_after_the_draft() {
        assert_eq!(joined("", " hello "), "hello");
        assert_eq!(joined("Fix this:", "the parser"), "Fix this: the parser");
        assert_eq!(joined("a\n", "b"), "a\nb");
    }
}
