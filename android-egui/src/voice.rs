//! Voice: dictating a message and having replies read aloud. The linked computer does the work when
//! it can (`linked.rs`), otherwise the phone does with what it has (Kotlin `Voice.kt`); `speech.rs`
//! is where that and the language are chosen. Nothing is bundled, and neither runs unless its
//! button was tapped.
//!
//! The microphone takes the send button's place while the draft is empty; listening turns the
//! composer into the voice panel (`panel.rs`: the voice as silk, live transcript). The loudspeaker in
//! the empty field switches reading aloud on and off (`Settings::read_aloud`). Replies are read
//! sentence by sentence while they stream (`speech_text.rs`). Hands-free use in the car is
//! `car.rs`.

pub mod car;
pub mod commands;
mod linked;
pub mod panel;
pub mod speech;
pub mod speech_text;
pub mod wave;

pub(crate) use crate::theme::lerp as mix;
pub use linked::push_sound;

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
    /// What the phone can recognise, installed or not.
    Languages(Vec<speech::Language>),
    /// Something to wait for, such as a language being installed; empty: it is over.
    Notice(String),
    /// The language the phone listens for.
    Using(String),
    /// One sentence is over.
    Said,
    /// The microphone, open for the linked computer, closed.
    Recorded,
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
            9 => Self::Languages(speech::parse(&text)),
            10 => Self::Notice(text),
            11 => Self::Using(text),
            12 => Self::Said,
            13 => Self::Recorded,
            _ => return None,
        })
    }
}

/// Naron went to the background, which closes the microphone.
static LEFT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn left() {
    LEFT.store(true, std::sync::atomic::Ordering::Relaxed);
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

/// Someone who was silent this long has finished (seconds).
const PAUSE: f64 = 1.5;
/// Finished too when no new words come for this long, in a room that is never silent.
const STALE: f64 = 4.0;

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
    /// What there is to wait for before the microphone opens.
    pub notice: String,
    /// The language listened for: its short code, and its name.
    pub language: (String, String),
    /// The effects clock when `heard` last changed.
    changed: f64,
    finishing: Option<Instant>,
}

impl Dictation {
    pub fn finishing(&self) -> bool {
        self.finishing.is_some()
    }

    /// The speaker is done, as far as can be heard (for the computer; the phone finds out itself).
    fn over(&self, now: f64) -> bool {
        let same = now - self.changed;
        !self.finishing() && !self.heard.trim().is_empty() && (same > STALE || (same > 0.6 && self.wave.quiet(now).is_some_and(|s| s > PAUSE)))
    }

    fn new(since: f64) -> Self {
        Self { heard: String::new(), wave: Wave::default(), ready: false, since, then: Then::Insert, notice: String::new(), language: speech::label(""), changed: since, finishing: None }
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
    linked: linked::Linked,
    pub(crate) speech: speech::SpeechPanel,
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
        // Half a message is for the user to look at. (Android's microphone question comes earlier.)
        if LEFT.swap(false, std::sync::atomic::Ordering::Relaxed)
            && let Some(d) = self.voice.dictation.as_mut().filter(|d| d.ready && !d.finishing())
        {
            d.then = Then::Insert;
        }
        let events = std::mem::take(&mut *EVENTS.lock().unwrap_or_else(std::sync::PoisonError::into_inner));
        for event in events {
            match (event, &mut self.voice.dictation) {
                (Event::Ready, Some(d)) => {
                    d.ready = true;
                    d.notice.clear();
                }
                (Event::Using(tag), Some(d)) => d.language = speech::label(&tag),
                (Event::Notice(text), dictation) => {
                    if let Some(d) = dictation {
                        d.notice.clone_from(&text);
                    }
                    self.voice.speech.notice = text;
                }
                (Event::Languages(all), _) => self.voice.speech.phone = all,
                (Event::Said, _) => self.voice.linked.said(),
                (Event::Recorded, Some(d)) if !d.finishing() && self.voice.linked.hearing() => self.end_dictation(ctx, Some(Then::Insert)),
                (Event::Level(level), Some(d)) => d.wave.push(now, level),
                (Event::Partial(text), Some(d)) => {
                    if d.heard != text {
                        d.changed = now;
                    }
                    d.heard = text;
                }
                (Event::Final(text), Some(d)) => {
                    d.heard = text;
                    self.finish_dictation(ctx, None);
                }
                (Event::HeardNothing, Some(_)) => self.finish_dictation(ctx, Some("Didn’t hear anything")),
                (Event::ListenFailed(why), dictation) => {
                    if let Some(d) = dictation {
                        d.then = Then::Insert;
                    }
                    self.finish_dictation(ctx, Some(&why));
                }
                (Event::Speaking, _) => self.voice.speaking = true,
                (Event::Spoken, _) => self.voice.speaking = self.voice.linked.speaking(),
                (Event::SpeakFailed(why), _) => {
                    self.voice.speaking = false;
                    self.settings.read_aloud = false;
                    self.mark_dirty();
                    self.toast(why);
                }
                _ => {}
            }
        }
        self.linked_tick(ctx);
        if self.settings.speech_auto_send && self.voice.linked.hearing() && self.voice.dictation.as_ref().is_some_and(|d| d.over(now)) {
            self.end_dictation(ctx, Some(Then::Send));
        }
        if let Some(since) = self.voice.dictation.as_ref().and_then(|d| d.finishing) {
            match FINISH_WAIT.checked_sub(since.elapsed()) {
                Some(left) => ctx.request_repaint_after(left),
                None => {
                    self.close_microphone(false);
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
            self.speak(sentence);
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
        self.voice.linked.hush();
        self.voice.speaking = false;
    }

    /// Opens the microphone, or closes it and keeps the text.
    pub(crate) fn dictate(&mut self, ctx: &egui::Context) {
        if self.voice.dictation.is_some() {
            self.end_dictation(ctx, Some(Then::Insert));
        } else if car::engaged() {
            self.toast("Drive mode has the microphone");
        } else if !self.linked_hears() && !self.voice.can_listen() {
            self.toast("This device has no speech recogniser");
        } else {
            self.silence();
            platform::hide_keyboard();
            self.active_tab = crate::ViewTab::Chat;
            self.composer.close_popups();
            self.voice.dictation = Some(Dictation {
                language: speech::label(&self.settings.speech_language),
                then: if self.settings.speech_auto_send { Then::Send } else { Then::Insert },
                ..Dictation::new(fx::Fx::of(ctx).time) });
            if !self.open_microphone() {
                self.voice.dictation = None;
                self.toast("Couldn’t open the microphone");
            }
        }
        ctx.request_repaint();
    }

    /// Stops listening: with the text, or (`None`) dropping it.
    pub(crate) fn end_dictation(&mut self, ctx: &egui::Context, then: Option<Then>) {
        if self.voice.dictation.is_none() {
            return;
        }
        self.close_microphone(then.is_some());
        let Some(d) = &mut self.voice.dictation else { return };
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
        if car::driving() {
            car::press(car::Button::Quit, || None);
            self.toast("Drive mode is off");
        } else if platform::start_drive_mode() {
            self.end_dictation_quietly();
        } else {
            self.toast("Drive mode needs a phone");
        }
    }

    /// While `/drive` is on: what it does, over the view.
    pub(crate) fn drive_notice(&mut self, ui: &mut egui::Ui, pal: &crate::style::Palette) {
        if !car::driving() {
            return;
        }
        // It runs on its own thread, which doesn't wake the window.
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(250));
        let view = car::view().unwrap_or_default();
        let status = if view.status.is_empty() { "Starting…" } else { &view.status };
        let body = if !view.saying.is_empty() {
            format!("{status}\nYou: {}", crate::notify::clip(&view.saying))
        } else if !view.reply.is_empty() && !view.status.starts_with("Listening") {
            format!("{status}\n{}", crate::notify::clip(&view.reply))
        } else if view.heard.is_empty() {
            format!("{status}\nSay help for the spoken commands.")
        } else {
            format!("{status}\nYou: {}", crate::notify::clip(&view.heard))
        };
        let title = if view.title.is_empty() { "Drive mode".to_owned() } else { format!("Drive mode · {}", crate::notify::clip(&view.title)) };
        let (mut talk, mut end) = (false, false);
        crate::keep_running::notice_card(ui, pal, pal.agent[0], crate::style::Icon::Mic, &title, &body, |ui| {
            use crate::style::{ButtonKind, button};
            talk = button(ui, ButtonKind::Primary, None, if view.talking { "Be quiet" } else { "Talk" }, pal, true).clicked();
            end = button(ui, ButtonKind::Ghost, None, "End", pal, true).clicked();
        });
        if talk {
            car::press(if view.talking { car::Button::Pause } else { car::Button::Talk }, || None);
        }
        if end {
            self.drive();
        }
    }

    fn end_dictation_quietly(&mut self) {
        self.close_microphone(false);
        self.voice.dictation = None;
        self.voice.linked.hush();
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
            self.speak(sentence);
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
    fn a_pause_after_words_ends_the_message() {
        let mut d = Dictation::new(0.0);
        for i in 0..40 {
            d.wave.push(f64::from(i) * 0.05, if i % 8 < 4 { 0.7 } else { 0.1 });
        }
        assert!(!d.over(9.0), "nothing was understood");
        (d.heard, d.changed) = ("hello".into(), 2.0);
        assert!(!d.over(2.8) && d.over(3.6));
        d.finishing = Some(Instant::now());
        assert!(!d.over(9.0));
    }

    #[test]
    fn heard_text_goes_after_the_draft() {
        assert_eq!(joined("", " hello "), "hello");
        assert_eq!(joined("Fix this:", "the parser"), "Fix this: the parser");
        assert_eq!(joined("a\n", "b"), "a\nb");
    }
}
