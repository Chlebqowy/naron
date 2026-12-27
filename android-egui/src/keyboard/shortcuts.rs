//! Editable hardware-keyboard shortcut definitions, validation and active lookup table.
//!
//! Ported from Acrux (`src/keymap.rs` + `src/ui/shortcuts.rs`). Defaults match Naron's
//! built-in chords; user overrides are stored in `Settings::shortcuts` keyed by the canonical
//! default chord (`Ctrl+B`, `Ctrl+Shift+S`, ...). The active resolved table lives in a global
//! `RwLock` so `keyboard::shortcut` can answer Android's UI thread (`takes_from_field`) as
//! well as egui's frame loop without locking app state.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{OnceLock, RwLock};

use egui::{Key, Modifiers};

use naron_proto::Backend;

use super::{Cmd, Mode};

pub type Overrides = BTreeMap<String, String>;

/// Modifier keys of a [`KeySpec`]. Off macOS, `cmd` and `ctrl` both mean Ctrl.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Mods {
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
    pub cmd: bool,
}

impl Mods {
    pub const NONE: Mods = Mods { ctrl: false, shift: false, alt: false, cmd: false };

    pub fn matches(self, pressed: Modifiers) -> bool {
        let wants_ctrl = self.ctrl || self.cmd;
        let has_ctrl = pressed.ctrl || pressed.command;
        wants_ctrl == has_ctrl && self.shift == pressed.shift && self.alt == pressed.alt
    }
}

/// A parsed key chord such as `"Ctrl+Shift+K"`, `"Alt+1"`, `"F4"` or `"Ctrl+,"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeySpec {
    pub key: Key,
    pub mods: Mods,
}

impl KeySpec {
    pub fn parse(spec: &str) -> Result<Self, String> {
        let invalid = |why: &str| format!("key {spec:?}: {why}");
        let mut mods = Mods::NONE;
        let mut key = None;
        let raw_parts: Vec<&str> = spec.split('+').map(str::trim).collect();
        let parts: Vec<&str> = if spec.trim_end().ends_with("++") {
            raw_parts[..raw_parts.len() - 2].iter().copied().chain(["+"]).collect()
        } else {
            raw_parts
        };
        for (i, part) in parts.iter().enumerate() {
            let last = i + 1 == parts.len();
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" if !last => mods.ctrl = true,
                "shift" if !last => mods.shift = true,
                "alt" | "option" | "opt" if !last => mods.alt = true,
                "cmd" | "command" | "super" | "meta" | "win" if !last => mods.cmd = true,
                "" => return Err(invalid("empty part")),
                "backtab" if last => {
                    mods.shift = true;
                    key = Some(Key::Tab);
                }
                _ if last => key = Some(parse_key(part).ok_or_else(|| invalid("unknown key"))?),
                _ => return Err(invalid("unknown modifier")),
            }
        }
        key.map(|key| KeySpec { key, mods }).ok_or_else(|| invalid("no key"))
    }

    pub fn matches(&self, key: Key, pressed: Modifiers) -> bool {
        let same_key = self.key == key
            || (self.key == Key::Equals && key == Key::Plus)
            || (self.key == Key::Plus && key == Key::Equals);
        same_key && self.mods.matches(pressed)
    }

    /// Whether pressing this can't type ordinary text (Ctrl/Alt/Cmd or a function key).
    pub fn is_shortcut(&self) -> bool {
        let name = self.key.name();
        let function_key = name.len() > 1
            && name.starts_with('F')
            && name[1..].bytes().all(|b| b.is_ascii_digit());
        self.mods.ctrl || self.mods.alt || self.mods.cmd || function_key || self.key == Key::Escape
    }

    fn overlaps(self, other: Self) -> bool {
        let same_key = self.key == other.key
            || (self.key == Key::Equals && other.key == Key::Plus)
            || (self.key == Key::Plus && other.key == Key::Equals);
        same_key
            && (self.mods.ctrl || self.mods.cmd) == (other.mods.ctrl || other.mods.cmd)
            && self.mods.alt == other.mods.alt
            && self.mods.shift == other.mods.shift
    }
}

fn parse_key(name: &str) -> Option<Key> {
    let alias = match name.to_ascii_lowercase().as_str() {
        "esc" => "Escape",
        "return" => "Enter",
        "del" => "Delete",
        "ins" => "Insert",
        "pgup" => "PageUp",
        "pgdn" | "pgdown" => "PageDown",
        "up" => "ArrowUp",
        "down" => "ArrowDown",
        "left" => "ArrowLeft",
        "right" => "ArrowRight",
        "+" => "Plus",
        "-" => "Minus",
        "=" => "Equals",
        "," => "Comma",
        "." => "Period",
        "/" => "Slash",
        _ => name,
    };
    let by_name =
        |n: &str| Key::ALL.iter().copied().find(|k| k.name().eq_ignore_ascii_case(n));
    Key::from_name(alias)
        .or_else(|| by_name(alias))
        .or_else(|| Key::from_name(name))
        .or_else(|| by_name(name))
}

impl fmt::Display for KeySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Mods { ctrl, shift, alt, cmd } = self.mods;
        for (on, name) in [(ctrl, "Ctrl+"), (cmd, "Cmd+"), (alt, "Alt+"), (shift, "Shift+")] {
            if on {
                f.write_str(name)?;
            }
        }
        f.write_str(self.key.name())
    }
}

/// Which mode(s) a binding is active in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Active in every mode except `Overlay` (including `Terminal`).
    Always,
    /// Only in `Mode::Terminal`.
    Terminal,
    /// Active everywhere except `Overlay` and `Terminal`.
    Global,
    /// Chat modes: `Composer`, `Conversation`, `Sidebar`.
    Chat,
    /// Reading/typing chat modes: `Composer`, `Conversation`.
    ChatNoSidebar,
    /// Only in `Mode::Settings`.
    Settings,
}

impl Scope {
    fn matches(self, mode: Mode) -> bool {
        match (self, mode) {
            (_, Mode::Overlay) => false,
            (Self::Always, _) => true,
            (Self::Terminal, Mode::Terminal) => true,
            (Self::Terminal, _) => false,
            (Self::Global, Mode::Terminal) => false,
            (Self::Global, _) => true,
            (Self::Chat, Mode::Composer | Mode::Conversation | Mode::Sidebar) => true,
            (Self::Chat, _) => false,
            (Self::ChatNoSidebar, Mode::Composer | Mode::Conversation) => true,
            (Self::ChatNoSidebar, _) => false,
            (Self::Settings, Mode::Settings) => true,
            (Self::Settings, _) => false,
        }
    }

    fn overlaps(self, other: Self) -> bool {
        const MODES: [Mode; 8] = [
            Mode::Composer,
            Mode::Conversation,
            Mode::Sidebar,
            Mode::Files,
            Mode::Editor,
            Mode::Terminal,
            Mode::Git,
            Mode::Settings,
        ];
        MODES.iter().any(|&m| self.matches(m) && other.matches(m))
    }
}

/// Section grouping in Settings → Keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Navigation,
    Appearance,
    Chat,
    Settings,
}

impl Group {
    pub const ALL: [Self; 4] = [Self::Navigation, Self::Appearance, Self::Chat, Self::Settings];

    pub fn label(self) -> &'static str {
        match self {
            Self::Navigation => "Navigation & modes",
            Self::Appearance => "Appearance & layout",
            Self::Chat => "Chat & agents",
            Self::Settings => "Settings",
        }
    }
}

/// One default shortcut entry.
#[derive(Debug, Clone, Copy)]
pub struct BindingDef {
    pub group: Group,
    pub label: &'static str,
    pub slash: &'static str,
    pub default_key: &'static str,
    pub scope: Scope,
    pub cmd: Cmd,
    pub editable: bool,
}

pub const BINDINGS: &[BindingDef] = &[
    // Navigation & modes (work everywhere, terminal included)
    BindingDef { group: Group::Navigation, label: "Composer", slash: "", default_key: "Ctrl+Shift+Space", scope: Scope::Always, cmd: Cmd::ComposerMode, editable: true },
    BindingDef { group: Group::Navigation, label: "Conversation", slash: "", default_key: "Ctrl+Shift+M", scope: Scope::Always, cmd: Cmd::ConversationMode, editable: true },
    BindingDef { group: Group::Navigation, label: "Sessions", slash: "", default_key: "Ctrl+B", scope: Scope::Always, cmd: Cmd::SidebarMode, editable: true },
    BindingDef { group: Group::Navigation, label: "Files", slash: "/files", default_key: "Ctrl+Shift+F", scope: Scope::Always, cmd: Cmd::FilesMode, editable: true },
    BindingDef { group: Group::Navigation, label: "Editor", slash: "/editor", default_key: "Ctrl+Shift+E", scope: Scope::Always, cmd: Cmd::EditorMode, editable: true },
    BindingDef { group: Group::Navigation, label: "Terminal", slash: "/terminal", default_key: "Ctrl+Shift+J", scope: Scope::Always, cmd: Cmd::TerminalMode, editable: true },
    BindingDef { group: Group::Navigation, label: "Settings", slash: "/settings", default_key: "Ctrl+,", scope: Scope::Always, cmd: Cmd::Settings, editable: true },
    BindingDef { group: Group::Navigation, label: "Workspace", slash: "/cd", default_key: "Ctrl+Shift+O", scope: Scope::Always, cmd: Cmd::Workspace, editable: true },
    BindingDef { group: Group::Navigation, label: "Shell / Agent TUI", slash: "", default_key: "Alt+Shift+J", scope: Scope::Terminal, cmd: Cmd::ShellOrTui, editable: true },
    BindingDef { group: Group::Navigation, label: "Sessions (alt)", slash: "", default_key: "Ctrl+Shift+B", scope: Scope::Global, cmd: Cmd::SidebarMode, editable: true },
    BindingDef { group: Group::Navigation, label: "Usage analytics", slash: "/usage", default_key: "F3", scope: Scope::Global, cmd: Cmd::Usage, editable: true },
    BindingDef { group: Group::Navigation, label: "Editor (alt)", slash: "", default_key: "F4", scope: Scope::Global, cmd: Cmd::EditorMode, editable: true },
    BindingDef { group: Group::Navigation, label: "Terminal (alt)", slash: "", default_key: "F5", scope: Scope::Global, cmd: Cmd::TerminalMode, editable: true },
    BindingDef { group: Group::Navigation, label: "Files (alt)", slash: "", default_key: "Alt+F", scope: Scope::Global, cmd: Cmd::FilesMode, editable: true },
    BindingDef { group: Group::Navigation, label: "Git graph", slash: "/git", default_key: "Alt+G", scope: Scope::Global, cmd: Cmd::GitMode, editable: true },
    BindingDef { group: Group::Navigation, label: "Issues", slash: "/issues", default_key: "Alt+Shift+I", scope: Scope::Global, cmd: Cmd::GitIssues, editable: true },
    BindingDef { group: Group::Navigation, label: "Pull requests", slash: "/prs", default_key: "Alt+Shift+U", scope: Scope::Global, cmd: Cmd::GitPulls, editable: true },
    BindingDef { group: Group::Navigation, label: "Build project", slash: "/task build", default_key: "Alt+Shift+C", scope: Scope::Always, cmd: Cmd::Task("build"), editable: true },
    BindingDef { group: Group::Navigation, label: "Run project", slash: "/task run", default_key: "Alt+Shift+R", scope: Scope::Always, cmd: Cmd::Task("run"), editable: true },
    BindingDef { group: Group::Navigation, label: "Test project", slash: "/task test", default_key: "Alt+Shift+T", scope: Scope::Always, cmd: Cmd::Task("test"), editable: true },
    // Appearance & layout
    BindingDef { group: Group::Appearance, label: "Zoom in", slash: "", default_key: "Alt+Shift+=", scope: Scope::Always, cmd: Cmd::Zoom(1), editable: true },
    BindingDef { group: Group::Appearance, label: "Zoom out", slash: "", default_key: "Alt+Shift+-", scope: Scope::Always, cmd: Cmd::Zoom(-1), editable: true },
    BindingDef { group: Group::Appearance, label: "Reset zoom", slash: "", default_key: "Alt+Shift+0", scope: Scope::Always, cmd: Cmd::Zoom(0), editable: true },
    BindingDef { group: Group::Appearance, label: "Next theme", slash: "/theme", default_key: "Ctrl+T", scope: Scope::Global, cmd: Cmd::Theme(1), editable: true },
    BindingDef { group: Group::Appearance, label: "Previous theme", slash: "", default_key: "Ctrl+Shift+T", scope: Scope::Global, cmd: Cmd::Theme(-1), editable: true },
    BindingDef { group: Group::Appearance, label: "Toggle fold", slash: "", default_key: "Ctrl+.", scope: Scope::Global, cmd: Cmd::Fold, editable: true },
    // Chat & agents
    BindingDef { group: Group::Chat, label: "Focus composer", slash: "", default_key: "Ctrl+L", scope: Scope::ChatNoSidebar, cmd: Cmd::ComposerMode, editable: true },
    BindingDef { group: Group::Chat, label: "Workspace picker", slash: "", default_key: "Ctrl+D", scope: Scope::ChatNoSidebar, cmd: Cmd::Workspace, editable: true },
    BindingDef { group: Group::Chat, label: "Model picker", slash: "/model", default_key: "Ctrl+M", scope: Scope::Chat, cmd: Cmd::Model, editable: true },
    BindingDef { group: Group::Chat, label: "Mode picker", slash: "/mode", default_key: "Ctrl+O", scope: Scope::Chat, cmd: Cmd::Mode, editable: true },
    BindingDef { group: Group::Chat, label: "Effort picker", slash: "/effort", default_key: "Ctrl+E", scope: Scope::Chat, cmd: Cmd::Effort, editable: true },
    BindingDef { group: Group::Chat, label: "Slash commands", slash: "", default_key: "Ctrl+Shift+P", scope: Scope::Chat, cmd: Cmd::Commands, editable: true },
    BindingDef { group: Group::Chat, label: "Skills picker", slash: "/skills", default_key: "Ctrl+Shift+S", scope: Scope::Chat, cmd: Cmd::Skills, editable: true },
    BindingDef { group: Group::Chat, label: "New session", slash: "/new", default_key: "Ctrl+N", scope: Scope::Chat, cmd: Cmd::NewSession, editable: true },
    BindingDef { group: Group::Chat, label: "Resume session", slash: "/resume", default_key: "Ctrl+S", scope: Scope::Chat, cmd: Cmd::Resume, editable: true },
    BindingDef { group: Group::Chat, label: "Save to Cloud", slash: "/cloud", default_key: "Alt+S", scope: Scope::Chat, cmd: Cmd::CloudSave, editable: true },
    BindingDef { group: Group::Chat, label: "Cloud sync", slash: "/sync", default_key: "Ctrl+Shift+G", scope: Scope::Chat, cmd: Cmd::CloudSync, editable: true },
    BindingDef { group: Group::Chat, label: "Next cloud location", slash: "/cloud next", default_key: "Alt+L", scope: Scope::Chat, cmd: Cmd::CloudNext, editable: true },
    BindingDef { group: Group::Chat, label: "Dictate", slash: "/dictate", default_key: "Alt+V", scope: Scope::Chat, cmd: Cmd::Dictate, editable: true },
    BindingDef { group: Group::Chat, label: "Read replies aloud", slash: "/tts", default_key: "Alt+R", scope: Scope::Chat, cmd: Cmd::ReadAloud, editable: true },
    BindingDef { group: Group::Chat, label: "Stop generation", slash: "/halt", default_key: "Alt+X", scope: Scope::Chat, cmd: Cmd::Stop, editable: true },
    BindingDef { group: Group::Chat, label: "Pause or resume all work", slash: "/pause", default_key: "Alt+Z", scope: Scope::Chat, cmd: Cmd::Pause, editable: true },
    BindingDef { group: Group::Chat, label: "Resend unseen messages", slash: "/resend", default_key: "Alt+Enter", scope: Scope::Chat, cmd: Cmd::Resend, editable: true },
    BindingDef { group: Group::Chat, label: "Antigravity", slash: "/backend agy", default_key: "Alt+1", scope: Scope::Chat, cmd: Cmd::Agent(Backend::Agy), editable: true },
    BindingDef { group: Group::Chat, label: "Claude Code", slash: "/claude", default_key: "Alt+2", scope: Scope::Chat, cmd: Cmd::Agent(Backend::Claude), editable: true },
    BindingDef { group: Group::Chat, label: "Codex", slash: "/codex", default_key: "Alt+3", scope: Scope::Chat, cmd: Cmd::Agent(Backend::Codex), editable: true },
    BindingDef { group: Group::Chat, label: "Local LLM", slash: "/local", default_key: "Alt+4", scope: Scope::Chat, cmd: Cmd::Agent(Backend::Local), editable: true },
    BindingDef { group: Group::Chat, label: "Kimi", slash: "/backend kimi", default_key: "Alt+9", scope: Scope::Chat, cmd: Cmd::Agent(Backend::Kimi), editable: true },
    BindingDef { group: Group::Chat, label: "Allow tool", slash: "/allow", default_key: "Alt+Y", scope: Scope::ChatNoSidebar, cmd: Cmd::Allow, editable: true },
    BindingDef { group: Group::Chat, label: "Always allow tool", slash: "/always", default_key: "Alt+A", scope: Scope::ChatNoSidebar, cmd: Cmd::Always, editable: true },
    BindingDef { group: Group::Chat, label: "Deny tool", slash: "/deny", default_key: "Alt+N", scope: Scope::ChatNoSidebar, cmd: Cmd::Deny, editable: true },
    BindingDef { group: Group::Chat, label: "Toggle thinking", slash: "", default_key: "Ctrl+R", scope: Scope::ChatNoSidebar, cmd: Cmd::Thought, editable: true },
    BindingDef { group: Group::Chat, label: "Scroll up", slash: "", default_key: "PageUp", scope: Scope::ChatNoSidebar, cmd: Cmd::Page(-1), editable: false },
    BindingDef { group: Group::Chat, label: "Scroll down", slash: "", default_key: "PageDown", scope: Scope::ChatNoSidebar, cmd: Cmd::Page(1), editable: false },
    BindingDef { group: Group::Chat, label: "Jump to top", slash: "/top", default_key: "Alt+PageUp", scope: Scope::ChatNoSidebar, cmd: Cmd::Page(-1000), editable: true },
    BindingDef { group: Group::Chat, label: "Jump to bottom", slash: "/bottom", default_key: "Alt+PageDown", scope: Scope::ChatNoSidebar, cmd: Cmd::Page(1000), editable: true },
    // Settings
    BindingDef { group: Group::Settings, label: "Next settings tab", slash: "", default_key: "Ctrl+Tab", scope: Scope::Settings, cmd: Cmd::SettingsTab(1), editable: true },
    BindingDef { group: Group::Settings, label: "Previous settings tab", slash: "", default_key: "Ctrl+Shift+Tab", scope: Scope::Settings, cmd: Cmd::SettingsTab(-1), editable: true },
];

#[derive(Debug, Clone, Copy)]
pub struct ResolvedBinding {
    pub default_spec: KeySpec,
    pub key: KeySpec,
    pub scope: Scope,
    pub cmd: Cmd,
}

fn defaults() -> Vec<ResolvedBinding> {
    BINDINGS
        .iter()
        .map(|b| {
            let spec = KeySpec::parse(b.default_key).expect("built-in shortcut parses");
            ResolvedBinding { default_spec: spec, key: spec, scope: b.scope, cmd: b.cmd }
        })
        .collect()
}

/// Canonical string key for a built-in binding (used as the map key in `Settings::shortcuts`).
pub fn canonical_key(def: &BindingDef) -> String {
    KeySpec::parse(def.default_key)
        .map(|s| s.to_string())
        .unwrap_or_else(|_| def.default_key.to_owned())
}

/// Validate `overrides` against the built-in shortcut table and return the resolved bindings.
pub fn apply(overrides: &Overrides) -> Result<Vec<ResolvedBinding>, String> {
    let base = defaults();
    let mut resolved = base.clone();
    if overrides.is_empty() {
        return Ok(resolved);
    }
    for (def, entry) in BINDINGS.iter().zip(&mut resolved) {
        if !def.editable {
            continue;
        }
        let orig = entry.default_spec.to_string();
        let Some(raw) = overrides.get(&orig).or_else(|| overrides.get(def.default_key)) else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let key = KeySpec::parse(trimmed)?;
        if key == entry.default_spec {
            continue;
        }
        if key.key == Key::Escape || !key.is_shortcut() {
            return Err(format!(
                "{key} is reserved for navigation or typing. Use a modifier or a function key."
            ));
        }
        entry.key = key;
    }
    for i in 0..resolved.len() {
        for j in (i + 1)..resolved.len() {
            if !resolved[i].scope.overlaps(resolved[j].scope) {
                continue;
            }
            if resolved[i].key.overlaps(resolved[j].key)
                && !base[i].key.overlaps(base[j].key)
            {
                return Err(format!(
                    "{} is assigned to more than one shortcut.",
                    resolved[i].key
                ));
            }
        }
    }
    Ok(resolved)
}

/// Clean overrides before persisting: drop blank entries and ones equal to their default.
pub fn clean(overrides: &Overrides) -> Overrides {
    let mut out = Overrides::new();
    for def in BINDINGS.iter().filter(|b| b.editable) {
        let orig = canonical_key(def);
        let Some(raw) = overrides.get(&orig).or_else(|| overrides.get(def.default_key)) else {
            continue;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(parsed) = KeySpec::parse(trimmed) {
            let formatted = parsed.to_string();
            if formatted != orig {
                out.insert(orig, formatted);
            }
        } else {
            out.insert(orig, trimmed.to_owned());
        }
    }
    out
}

fn active_lock() -> &'static RwLock<Vec<ResolvedBinding>> {
    static ACTIVE: OnceLock<RwLock<Vec<ResolvedBinding>>> = OnceLock::new();
    ACTIVE.get_or_init(|| RwLock::new(defaults()))
}

/// Replace the active shortcut table. Invalid override maps fall back to defaults.
pub fn set_active(overrides: &Overrides) {
    let table = apply(overrides).unwrap_or_else(|_| defaults());
    if let Ok(mut guard) = active_lock().write() {
        *guard = table;
    }
}

/// Look up a command for `(mode, key, m)` in the active shortcut table.
pub fn lookup(mode: Mode, key: Key, m: Modifiers) -> Option<Cmd> {
    let guard = active_lock().read().ok()?;
    guard
        .iter()
        .find(|b| b.scope.matches(mode) && b.key.matches(key, m))
        .map(|b| b.cmd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_keys_match_the_pc_and_old_overrides_still_load() {
        let key = |spec: &str, backend| {
            let table = apply(&Overrides::new()).unwrap();
            let want = KeySpec::parse(spec).unwrap();
            assert!(table.iter().any(|b| b.key == want && b.cmd == Cmd::Agent(backend)), "{spec}");
        };
        key("Alt+4", Backend::Local);
        key("Alt+9", Backend::Kimi);
        let mut ov = Overrides::new();
        ov.insert("Alt+1".into(), "F8".into());
        ov.insert("Alt+4".into(), "F9".into());
        let table = apply(&ov).expect("saved overrides load");
        assert!(table.iter().any(|b| b.key == KeySpec::parse("F9").unwrap() && b.cmd == Cmd::Agent(Backend::Local)));
    }

    #[test]
    fn all_default_bindings_parse_without_conflicts() {
        let resolved = apply(&Overrides::new()).expect("defaults valid");
        assert_eq!(resolved.len(), BINDINGS.len());
    }

    #[test]
    fn override_remaps_command_and_keeps_scope() {
        let mut ov = Overrides::new();
        ov.insert("Ctrl+B".into(), "F8".into());
        let resolved = apply(&ov).expect("F8 override valid");
        let entry = resolved.iter().find(|b| b.cmd == Cmd::SidebarMode && b.scope == Scope::Always).unwrap();
        assert_eq!(entry.key, KeySpec::parse("F8").unwrap());
    }

    #[test]
    fn rejects_invalid_reserved_and_conflicting_keys() {
        for bad in ["Escape", "k", "Ctrl+MadeUp", "Ctrl+T"] {
            let mut ov = Overrides::new();
            ov.insert("Ctrl+B".into(), bad.into());
            assert!(apply(&ov).is_err(), "expected error for {bad}");
        }
    }

    #[test]
    fn non_overlapping_scopes_may_reuse_key() {
        let mut ov = Overrides::new();
        // Terminal-only shortcut remapped to a Chat-only key: scopes do not overlap.
        ov.insert("Alt+Shift+J".into(), "Ctrl+M".into());
        assert!(apply(&ov).is_ok());
    }
}
