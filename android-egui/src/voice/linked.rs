//! Speech on the linked computer (Acrux; features `hear` and `speak`): the phone sends the sound of
//! its microphone (`speech:audio`) and plays the sentences the computer spoke (`speech:said`). When
//! the computer can't, the phone's own engine takes over without a word.

use super::{Event, Then, push_event, speech::Engine};
use crate::connection::Status;
use crate::{NaronApp, platform};
use naron_proto::pty::decode_base64;
use naron_proto::{ClientEvent, ServerEvent, request};
use serde_json::Value;
use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// The computer answers `speech:start` at once, if only with something to wait for.
const START_WAIT: Duration = Duration::from_secs(5);
const SAY_WAIT: Duration = Duration::from_secs(20);
/// Sentences asked for but not yet heard; the rest of a long reply waits here as text.
const AHEAD: usize = 6;

static SOUND: Mutex<Vec<u8>> = Mutex::new(Vec::new());

/// From the microphone's thread.
pub fn push_sound(pcm: &[u8]) {
    let mut sound = SOUND.lock().unwrap_or_else(PoisonError::into_inner);
    // Without frames nothing is sent: half a minute is enough to keep.
    if sound.len() < 1_000_000 {
        sound.extend_from_slice(pcm);
    }
}

fn take_sound() -> Vec<u8> {
    std::mem::take(&mut *SOUND.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Loudness from 0 (a quiet room) to 1, for the wave.
fn level(pcm: &[u8]) -> f32 {
    let samples = pcm.as_chunks::<2>().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0);
    let mean = samples.clone().map(|s| s * s).sum::<f32>() / samples.count().max(1) as f32;
    ((10.0 * mean.max(1e-9).log10() + 50.0) / 38.0).clamp(0.0, 1.0)
}

struct Hearing {
    id: u64,
    /// Until the computer's first answer.
    asked: Option<Instant>,
    open: bool,
}

#[derive(Debug, PartialEq)]
enum Sound {
    Waiting,
    Asked(Instant),
    Made(u32, Vec<u8>),
    Refused,
}

struct Line {
    id: u64,
    text: String,
    sound: Sound,
}

#[derive(Default)]
pub struct Linked {
    next: u64,
    hearing: Option<Hearing>,
    lines: VecDeque<Line>,
    /// Handed to the loudspeaker and not over yet.
    playing: usize,
}

impl Linked {
    pub fn hearing(&self) -> bool {
        self.hearing.is_some()
    }

    pub fn speaking(&self) -> bool {
        !self.lines.is_empty()
    }

    pub fn said(&mut self) {
        self.playing = self.playing.saturating_sub(1);
    }

    pub fn hush(&mut self) {
        self.lines.clear();
        self.playing = 0;
    }

    fn id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// The lines whose turn it is: made or refused, in order.
    fn due(&mut self) -> Vec<Line> {
        let mut out = Vec::new();
        while let Some(line) = self.lines.front_mut() {
            if matches!(line.sound, Sound::Asked(at) if at.elapsed() > SAY_WAIT) {
                line.sound = Sound::Refused;
            }
            if !matches!(line.sound, Sound::Made(..) | Sound::Refused) {
                break;
            }
            out.extend(self.lines.pop_front());
            self.playing += 1;
        }
        out
    }

    /// `speech:said`.
    fn answer(&mut self, value: &Value) {
        let Some(line) = value["id"].as_u64().and_then(|id| self.lines.iter_mut().find(|l| l.id == id)) else { return };
        let rate = value["rate"].as_u64().and_then(|r| u32::try_from(r).ok()).filter(|r| (8_000..=48_000).contains(r));
        line.sound = match (rate, value["data"].as_str()) {
            (Some(rate), Some(data)) => Sound::Made(rate, decode_base64(data)),
            _ => Sound::Refused,
        };
    }
}

impl NaronApp {
    fn linked_can(&self, feature: &str) -> bool {
        self.settings.speech_engine != Engine::Phone && self.conn.status() == Status::Connected && self.conn.has_feature(feature)
    }

    pub(crate) fn linked_hears(&self) -> bool {
        self.linked_can("hear")
    }

    pub(super) fn open_microphone(&mut self) -> bool {
        if !self.linked_hears() {
            return platform::start_listening(false);
        }
        let id = self.voice.linked.id();
        take_sound();
        self.conn.send(request::speech_start(id, &self.settings.speech_language));
        self.voice.linked.hearing = Some(Hearing { id, asked: Some(Instant::now()), open: false });
        true
    }

    /// The text so far is wanted (`keep`), or nothing.
    pub(super) fn close_microphone(&mut self, keep: bool) {
        platform::stop_listening(keep);
        let Some(hearing) = &self.voice.linked.hearing else { return };
        let id = hearing.id;
        if keep && hearing.open {
            self.send_sound();
            self.conn.send(request::speech_stop(id, true));
            return;
        }
        self.conn.send(request::speech_stop(id, false));
        self.voice.linked.hearing = None;
        if keep {
            push_event(Event::HeardNothing);
        }
    }

    fn send_sound(&mut self) {
        let Some(hearing) = &self.voice.linked.hearing else { return };
        let sound = take_sound();
        if !sound.is_empty() {
            push_event(Event::Level(level(&sound)));
            self.conn.send(request::speech_audio(hearing.id, &sound));
        }
    }

    /// The phone's own recogniser goes on where the computer didn't answer.
    fn hear_here(&mut self, why: &str) {
        self.voice.linked.hearing = None;
        let waiting = self.voice.dictation.as_ref().is_some_and(|d| !d.finishing() && !d.ready);
        if !(waiting && self.voice.can_listen() && platform::start_listening(false)) {
            platform::stop_listening(false);
            push_event(Event::ListenFailed(why.to_owned()));
        }
    }

    pub(crate) fn ingest_speech(&mut self, events: &[ClientEvent]) {
        for event in events {
            let ClientEvent::Event { event: ServerEvent::Other { kind, value }, .. } = event else { continue };
            match kind.as_str() {
                "speech:said" => self.voice.linked.answer(value),
                "speech:heard" => self.heard(value),
                _ => {}
            }
        }
    }

    fn heard(&mut self, value: &Value) {
        let Some(hearing) = self.voice.linked.hearing.as_mut().filter(|h| value["id"].as_u64() == Some(h.id)) else { return };
        hearing.asked = None;
        let text = value["text"].as_str().unwrap_or_default().to_owned();
        match value["state"].as_str().unwrap_or_default() {
            "notice" => push_event(Event::Notice(text)),
            "ready" if !hearing.open => {
                hearing.open = true;
                if !platform::start_listening(true) {
                    self.voice.linked.hearing = None;
                    push_event(Event::ListenFailed("Couldn’t open the microphone".into()));
                }
            }
            "partial" => push_event(Event::Partial(text)),
            "final" => {
                self.voice.linked.hearing = None;
                platform::stop_listening(false);
                push_event(if text.trim().is_empty() { Event::HeardNothing } else { Event::Final(text) });
            }
            "failed" => self.hear_here(&text),
            _ => {}
        }
    }

    /// Says `text` after what is already queued.
    pub(super) fn speak(&mut self, text: String) {
        if self.voice.linked.lines.is_empty() && !self.linked_can("speak") {
            platform::speak(&text);
            return;
        }
        let id = self.voice.linked.id();
        self.voice.linked.lines.push_back(Line { id, text, sound: Sound::Waiting });
        self.voice.speaking = true;
    }

    pub(super) fn linked_tick(&mut self, ctx: &egui::Context) {
        if self.voice.linked.hearing.as_ref().is_some_and(|h| h.open) {
            self.send_sound();
        }
        if self.voice.linked.hearing() && self.conn.status() != Status::Connected {
            if self.voice.dictation.as_ref().is_some_and(|d| !d.heard.trim().is_empty()) {
                // What was understood so far is kept.
                self.voice.linked.hearing = None;
                platform::stop_listening(false);
                if let Some(d) = &mut self.voice.dictation {
                    d.then = Then::Insert;
                    push_event(Event::Final(d.heard.clone()));
                }
            } else {
                self.hear_here("The computer is out of reach");
            }
        }
        if let Some(asked) = self.voice.linked.hearing.as_ref().and_then(|h| h.asked) {
            match START_WAIT.checked_sub(asked.elapsed()) {
                Some(left) => ctx.request_repaint_after(left),
                None => self.hear_here("The computer didn’t answer"),
            }
        }
        if self.voice.linked.lines.is_empty() {
            return;
        }
        let there = self.linked_can("speak");
        for at in 0..self.voice.linked.lines.len() {
            if self.voice.linked.playing + at >= AHEAD {
                break;
            }
            let line = &mut self.voice.linked.lines[at];
            if !there && !matches!(line.sound, Sound::Made(..)) {
                line.sound = Sound::Refused;
            } else if line.sound == Sound::Waiting {
                line.sound = Sound::Asked(Instant::now());
                self.conn.send(request::speech_say(line.id, &line.text, &self.settings.speech_language));
            }
        }
        for line in self.voice.linked.due() {
            match line.sound {
                Sound::Made(rate, pcm) => platform::play_sound(&pcm, rate),
                _ => platform::speak(&line.text),
            }
        }
        ctx.request_repaint_after(Duration::from_secs(1));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sentences_are_played_in_order_and_refused_ones_stay_text() {
        let mut linked = Linked::default();
        for text in ["one", "two", "three"] {
            let id = linked.id();
            linked.lines.push_back(Line { id, text: text.into(), sound: Sound::Asked(Instant::now()) });
        }
        linked.answer(&json!({"id": 2, "rate": 22050, "data": "AAA="}));
        assert!(linked.due().is_empty(), "the first sentence isn't here yet");
        linked.answer(&json!({"id": 1, "error": "no voice"}));
        let due: Vec<_> = linked.due().into_iter().map(|l| (l.text, l.sound)).collect();
        assert_eq!(due, [("one".into(), Sound::Refused), ("two".into(), Sound::Made(22050, vec![0, 0]))]);
        assert!(linked.speaking() && linked.playing == 2);
        // Out of the ordinary answers never reach the loudspeaker.
        linked.answer(&json!({"id": 3, "rate": 1, "data": "AAA="}));
        assert_eq!(linked.due()[0].sound, Sound::Refused);
    }

    #[test]
    fn loudness_runs_from_silence_to_shouting() {
        let tone = |v: i16| std::iter::repeat_n([v, -v], 400).flatten().flat_map(i16::to_le_bytes).collect::<Vec<_>>();
        assert_eq!(level(&[]), 0.0);
        assert_eq!(level(&tone(5)), 0.0);
        assert!((0.3..0.9).contains(&level(&tone(1500))));
        assert_eq!(level(&tone(30000)), 1.0);
    }
}
