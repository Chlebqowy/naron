//! Hardware-keyboard modes and shortcuts, ported from Acrux (`acrux/src/ui/commands.rs`).
//! Naron has one chat, file manager, editor and terminal view, so there is no tab mode and
//! nothing cycles; there are no key guide cards either.
//!
//! This file is the pure part: modes, the shortcut table and the queue Android fills. On
//! Android only keys from a physical keyboard get here (`EguiActivity.dispatchKeyEvent`), so
//! without one nothing changes. `keyboard/actions.rs` applies them to the app.

mod actions;
mod cursor;
pub mod shortcuts;

pub(crate) use actions::KeyState;
pub(crate) use cursor::{cursor_row, focus_menu, fold_request, fold_request_for, menu_row, reset_menu, scroll_here, set_fold_request};
pub use shortcuts::{Overrides as ShortcutOverrides, set_active as set_shortcuts};

use crate::editor::micro::{self, MicroAction};
use egui::{Key, Modifiers};
use naron_proto::Backend;

/// Where the keyboard is, read from the app's state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Composer,
    Conversation,
    Sidebar,
    Files,
    Editor,
    Terminal,
    Git,
    Settings,
    /// A modal is open: only Esc (the app's Back handling).
    Overlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cmd {
    ComposerMode,
    ConversationMode,
    SidebarMode,
    FilesMode,
    TerminalMode,
    EditorMode,
    GitMode,
    GitIssues,
    GitPulls,
    Settings,
    Usage,
    Workspace,
    Theme(i32),
    Fold,
    Zoom(i8),
    Agent(Backend),
    Model,
    Mode,
    Effort,
    Commands,
    Skills,
    NewSession,
    Resume,
    CloudSave,
    CloudSync,
    CloudNext,
    /// Opens the microphone, or closes it and keeps the text.
    Dictate,
    /// Switches reading replies aloud.
    ReadAloud,
    Stop,
    Pause,
    Resend,
    Allow,
    Always,
    Deny,
    Thought,
    Page(i32),
    ShellOrTui,
    /// Runs the project's task of this name.
    Task(&'static str),
    SettingsTab(i32),
    Micro(MicroAction),
}

/// The shortcut for a key chord in `mode`. Plain keys of a mode are read in `actions.rs`.
pub fn shortcut(mode: Mode, key: Key, m: Modifiers) -> Option<Cmd> {
    if mode == Mode::Overlay {
        return None;
    }
    // Check mode-wide/custom bindings first; Editor delegates remaining chords to micro's bindings.
    if let Some(cmd) = shortcuts::lookup(mode, key, m) {
        return Some(cmd);
    }
    if mode == Mode::Editor {
        return micro::with_bindings(|bindings| bindings.lookup(key, m)).map(Cmd::Micro);
    }
    None
}

/// What Android needs to know to decide, on its UI thread, who gets a key that was pressed in
/// a native text field.
#[derive(Debug, Clone, Copy, Default)]
pub struct FieldContext {
    pub mode: Mode,
    pub composer_focused: bool,
    /// Up / Down walk the prompt history (the draft is empty or a recalled prompt).
    pub history: bool,
    /// A composer menu is open: it takes Up, Down and Enter.
    pub menu: bool,
    /// The editor's `>` / `$` bar has the cursor: it takes Up, Down, Tab and Enter.
    pub bar: bool,
    /// The terminal composer has suggestions: they take Up, Down and Tab. Enter still sends.
    pub suggestions: bool,
}

/// Whether the app takes this key from a focused text field. Everything else stays with the
/// field, so typing and Android's own editing shortcuts are untouched.
pub fn takes_from_field(c: FieldContext, key: Key, m: Modifiers) -> bool {
    let plain = !(m.ctrl || m.alt || m.command);
    if key == Key::Escape || shortcut(c.mode, key, m).is_some() {
        return true;
    }
    if plain && !m.shift && c.bar && matches!(key, Key::Enter | Key::Tab | Key::ArrowUp | Key::ArrowDown) {
        return true;
    }
    if plain && !m.shift && c.suggestions && matches!(key, Key::Tab | Key::ArrowUp | Key::ArrowDown) {
        return true;
    }
    plain
        && !m.shift
        && c.composer_focused
        && (key == Key::Enter
            || (c.menu && matches!(key, Key::ArrowUp | Key::ArrowDown))
            || (c.history && matches!(key, Key::ArrowUp | Key::ArrowDown)))
}

/// A hardware key Android handed over.
#[derive(Debug, Clone, PartialEq)]
pub struct HardKey {
    pub key: Option<Key>,
    pub modifiers: Modifiers,
    /// What the key types (empty for chords); the clipboard for Ctrl+Shift+V.
    pub text: String,
}

impl HardKey {
    /// The egui events this key stands for.
    pub fn events(self) -> impl Iterator<Item = egui::Event> {
        let key = self.key.map(|key| egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: self.modifiers,
        });
        let text = (!self.text.is_empty()).then_some(egui::Event::Text(self.text));
        key.into_iter().chain(text)
    }
}

/// `android.view.KeyEvent` codes.
pub fn android_key(code: i32) -> Option<Key> {
    const LETTERS: [Key; 26] = [
        Key::A, Key::B, Key::C, Key::D, Key::E, Key::F, Key::G, Key::H, Key::I, Key::J, Key::K, Key::L, Key::M,
        Key::N, Key::O, Key::P, Key::Q, Key::R, Key::S, Key::T, Key::U, Key::V, Key::W, Key::X, Key::Y, Key::Z,
    ];
    const DIGITS: [Key; 10] = [
        Key::Num0, Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8, Key::Num9,
    ];
    const FUNCTION: [Key; 12] =
        [Key::F1, Key::F2, Key::F3, Key::F4, Key::F5, Key::F6, Key::F7, Key::F8, Key::F9, Key::F10, Key::F11, Key::F12];
    Some(match code {
        7..=16 => DIGITS[(code - 7) as usize],
        29..=54 => LETTERS[(code - 29) as usize],
        131..=142 => FUNCTION[(code - 131) as usize],
        19 => Key::ArrowUp,
        20 => Key::ArrowDown,
        21 => Key::ArrowLeft,
        22 => Key::ArrowRight,
        55 => Key::Comma,
        56 => Key::Period,
        61 => Key::Tab,
        62 => Key::Space,
        66 | 160 => Key::Enter,
        67 => Key::Backspace,
        69 => Key::Minus,
        70 => Key::Equals,
        71 => Key::OpenBracket,
        72 => Key::CloseBracket,
        76 => Key::Slash,
        92 => Key::PageUp,
        93 => Key::PageDown,
        111 => Key::Escape,
        112 => Key::Delete,
        122 => Key::Home,
        123 => Key::End,
        _ => return None,
    })
}

/// `android.view.KeyEvent` meta state. Right Alt is AltGr (it types letters), not Alt.
pub fn android_modifiers(meta: i32) -> Modifiers {
    const SHIFT: i32 = 0x1;
    const ALT_LEFT: i32 = 0x10;
    const CTRL: i32 = 0x1000;
    let ctrl = meta & CTRL != 0;
    Modifiers { alt: meta & ALT_LEFT != 0, ctrl, shift: meta & SHIFT != 0, mac_cmd: false, command: ctrl }
}

static CONTEXT: std::sync::Mutex<Option<FieldContext>> = std::sync::Mutex::new(None);
static QUEUE: std::sync::Mutex<Vec<(HardKey, bool)>> = std::sync::Mutex::new(Vec::new());

fn publish(context: FieldContext) {
    if let Ok(mut c) = CONTEXT.lock() {
        *c = Some(context);
    }
}

/// Android's key press: queues it and returns true if the app takes it.
pub fn offer(code: i32, meta: i32, text: String, in_field: bool) -> bool {
    let (key, modifiers) = (android_key(code), android_modifiers(meta));
    let chord = modifiers.ctrl || modifiers.alt;
    if in_field {
        let context = CONTEXT.lock().ok().and_then(|c| *c).unwrap_or_default();
        if !key.is_some_and(|k| takes_from_field(context, k, modifiers)) {
            return false;
        }
    } else if key.is_none() && text.is_empty() {
        return false;
    }
    let paste = modifiers.ctrl && modifiers.shift && key == Some(Key::V);
    let text = if chord && !paste { String::new() } else { text.chars().filter(|c| !c.is_control() || paste).collect() };
    if let Ok(mut q) = QUEUE.lock() {
        q.push((HardKey { key, modifiers, text }, in_field));
    }
    true
}

fn take_queued() -> Vec<(HardKey, bool)> {
    QUEUE.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: Modifiers = Modifiers { alt: false, ctrl: true, shift: false, mac_cmd: false, command: true };

    #[test]
    fn a_terminal_only_gives_up_the_mode_switches() {
        assert_eq!(shortcut(Mode::Terminal, Key::B, CTRL), Some(Cmd::SidebarMode));
        assert_eq!(shortcut(Mode::Terminal, Key::T, CTRL), None);
        assert_eq!(shortcut(Mode::Terminal, Key::L, CTRL), None);
        assert_eq!(shortcut(Mode::Composer, Key::L, CTRL), Some(Cmd::ComposerMode));
        assert_eq!(shortcut(Mode::Editor, Key::S, CTRL), Some(Cmd::Micro(MicroAction::Save)));
        assert_eq!(shortcut(Mode::Composer, Key::S, CTRL), Some(Cmd::Resume));
    }

    #[test]
    fn text_fields_keep_typing_and_editing_keys() {
        let c = FieldContext { composer_focused: true, ..Default::default() };
        for key in [Key::A, Key::C, Key::V, Key::X, Key::Z] {
            assert!(!takes_from_field(c, key, CTRL), "{key:?}");
        }
        assert!(takes_from_field(c, Key::Enter, Modifiers::NONE));
        assert!(!takes_from_field(c, Key::Enter, Modifiers::SHIFT));
        assert!(!takes_from_field(c, Key::ArrowUp, Modifiers::NONE));
        assert!(!takes_from_field(FieldContext::default(), Key::Enter, Modifiers::NONE));
    }

    #[test]
    fn android_codes_and_altgr() {
        assert_eq!(android_key(29), Some(Key::A));
        assert_eq!(android_key(111), Some(Key::Escape));
        assert!(!android_modifiers(0x20 | 0x02).alt);
        assert!(android_modifiers(0x10 | 0x02).alt);
    }
}
