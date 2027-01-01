//! Naron's chat composer (PLAN A4, Z4 U4): native multiline text field, send/stop, slash
//! commands, mode / effort / model / slash / usage pills, model menu with effort-variant
//! grouping and a custom model ID, and the usage notice. A 1:1 port of
//! `web/src/components/Composer.tsx` (+ `agents.tsx`, `modelEffort.ts`, `usage.ts`); every size,
//! colour and effect comes from the `styles.css` rules named next to the code (`.composer*`,
//! `.meta-pill`, `.pill-*`, `.effort-bars`, `.usage-*`, `.slash-menu`, `.slash-item`,
//! `.model-custom-row`, `.btn-send`).
//!
//! Layout: the caller's `ui` is the `.composer-wrap` minus its 12 px side padding (`lib.rs`
//! insets the body by 12 px and reserves the bottom safe area); this module adds the wrap's
//! 8 px top padding. The model and slash menus float above the wrap
//! (`bottom: calc(100% - 4px)`) in a foreground layer, so they never cover the composer's native
//! field; the custom model ID field inside the model menu is native too and is mounted once the
//! menu has finished floating in.


use crate::fonts::{Family, TextStyle, Weight};
use crate::fx::{self, Ease, Floating, Fx, Motion};
use crate::style::{Icon, Palette, alpha, paint_icon};
use crate::text_field::{FieldKind, TextFieldOptions, text_field};
use crate::theme::{TEXT_SM, TEXT_XS, Tone, mix};
use crate::voice::panel::{self as voice_panel, PanelAction};
use crate::usage::{UsageLevel, UsageNotice, describe_usage, usage_colour};
use egui::emath::TSTransform;
use egui::{Color32, Id, Rect, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use naron_proto::types::{Limits, ModelInfo, Usage};
use naron_proto::Backend;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy)]
pub struct AgentMode {
    pub id: &'static str,
    pub tone: ModeTone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModeTone {
    Exec,
    Edit,
    Search,
    Read,
}

impl ModeTone {
    /// `.mode-tone-*`: the theme tone the mode pill uses.
    pub fn tone(self) -> Tone {
        match self {
            ModeTone::Exec => Tone::Exec,
            ModeTone::Edit => Tone::Edit,
            ModeTone::Search => Tone::Search,
            ModeTone::Read => Tone::Read,
        }
    }
}

#[derive(Debug, Clone)]
pub struct FallbackModel {
    pub id: &'static str,
    pub label: &'static str,
    pub mode: Option<&'static str>,
    pub via: Option<&'static str>,
}

const STD_MODES: &[AgentMode] = &[
    AgentMode {
        id: "auto",
        tone: ModeTone::Exec,
    },
    AgentMode {
        id: "manual",
        tone: ModeTone::Read,
    },
    AgentMode {
        id: "accept-edits",
        tone: ModeTone::Edit,
    },
    AgentMode {
        id: "plan",
        tone: ModeTone::Search,
    },
];

/// Kimi's own modes, as in Acrux: `yolo` approves routine operations and asks about sensitive ones.
const KIMI_MODES: &[AgentMode] = &[
    AgentMode {
        id: "auto",
        tone: ModeTone::Exec,
    },
    AgentMode {
        id: "manual",
        tone: ModeTone::Read,
    },
    AgentMode {
        id: "yolo",
        tone: ModeTone::Edit,
    },
    AgentMode {
        id: "plan",
        tone: ModeTone::Search,
    },
];

const CODEX_MODES: &[AgentMode] = &[
    AgentMode {
        id: "suggest",
        tone: ModeTone::Search,
    },
    AgentMode {
        id: "approval-only",
        tone: ModeTone::Read,
    },
    AgentMode {
        id: "auto-edit",
        tone: ModeTone::Edit,
    },
    AgentMode {
        id: "full-auto",
        tone: ModeTone::Exec,
    },
];

const LOCAL_MODES: &[AgentMode] = &[
    AgentMode {
        id: "code",
        tone: ModeTone::Exec,
    },
    AgentMode {
        id: "chat",
        tone: ModeTone::Search,
    },
];

mod constellation;

fn outside_menu(ctx: &egui::Context, rect: Rect, wrap_top: f32) -> bool {
    ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|at| at.y < wrap_top && !rect.contains(at)))
}

fn mode_hint(id: &str) -> &'static str {
    match id {
        "auto" => "Approve automatically",
        "manual" => "Ask before acting",
        "accept-edits" => "Allow edits",
        "plan" => "Plan only",
        "suggest" => "Read only",
        "approval-only" => "Ask before edits",
        "auto-edit" => "Write in workspace",
        "full-auto" => "No sandbox",
        "yolo" => "Ask for sensitive actions",
        "code" => "Local coder",
        "chat" => "Chat",
        _ => "",
    }
}

pub fn modes_for(backend: Backend) -> &'static [AgentMode] {
    match backend {
        Backend::Agy | Backend::Claude => STD_MODES,
        Backend::Kimi => KIMI_MODES,
        Backend::Codex => CODEX_MODES,
        Backend::Local => LOCAL_MODES,
    }
}

pub fn agent_mode(backend: Backend, mode: &str) -> AgentMode {
    let list = modes_for(backend);
    let find = |id| list.iter().copied().find(|m| m.id == id);
    // Never widen approvals for a mode carried over from another agent: Kimi's fallback is
    // `manual`, and its `yolo` means `manual` elsewhere.
    find(mode)
        .or_else(|| (backend == Backend::Kimi || mode == "yolo").then(|| find("manual"))?)
        .unwrap_or(list[0])
}

fn codex_efforts(model: &str) -> &'static [&'static str] {
    const LEVELS: &[&str] = &["low", "medium", "high", "xhigh", "max", "ultra", "persistent"];
    let count = match model {
        "gpt-6.3-astra" => 7,
        "gpt-6.2-astra" | "gpt-6.2-sol" | "gpt-6.1-terra" | "gpt-6.1-sol" | "gpt-6-astra" | "gpt-6-sol" => 6,
        "gpt-6-luna" | "gpt-5.6-luna" => 5,
        _ => 3,
    };
    &LEVELS[..count]
}

pub fn default_efforts_for(backend: Backend) -> Option<&'static [&'static str]> {
    match backend {
        Backend::Agy | Backend::Claude => Some(&["low", "medium", "high", "xhigh", "max"]),
        Backend::Kimi => Some(&["low", "high", "max"]),
        Backend::Codex => Some(codex_efforts("")),
        Backend::Local => None,
    }
}

pub fn fallback_models_for(backend: Backend) -> &'static [FallbackModel] {
    match backend {
        Backend::Agy => &[
            FallbackModel {
                id: "gemini-4-neon",
                label: "Gemini Neon",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "gemini-4-carbon",
                label: "Gemini Carbon",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "gemini-helium",
                label: "Gemini Helium",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "gemini-4-hydrogen",
                label: "Gemini Hydrogen",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-opus-5-5",
                label: "Claude Opus 5.5",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-sonnet-5-5",
                label: "Claude Sonnet 5.5",
                mode: None,
                via: None,
            },
        ],
        Backend::Claude => &[
            FallbackModel {
                id: "claude-sonnet-5-6",
                label: "Sonnet (latest)",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-opus-5-6",
                label: "Opus (latest)",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-haiku-5-5",
                label: "Haiku (latest)",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-fable-5-2",
                label: "Fable (latest)",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-mythos-5-2",
                label: "Mythos (latest, verified organizations only)",
                mode: None,
                via: None,
            },
            // Older models that are still available (the bridge's CLAUDE_OLDER_MODELS)
            FallbackModel {
                id: "claude-opus-5-5",
                label: "Opus 5.5",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-sonnet-5-5",
                label: "Sonnet 5.5",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-fable-5-1",
                label: "Fable 5.1",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-fable-5",
                label: "Fable 5",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-opus-5",
                label: "Opus 5",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-sonnet-5",
                label: "Sonnet 5",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-opus-4-8",
                label: "Opus 4.8",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-opus-4-7",
                label: "Opus 4.7",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-opus-4-6",
                label: "Opus 4.6",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-sonnet-4-6",
                label: "Sonnet 4.6",
                mode: None,
                via: None,
            },
            FallbackModel {
                id: "claude-haiku-4-5-20251001",
                label: "Haiku 4.5",
                mode: None,
                via: None,
            },
        ],
        Backend::Codex => &[
            FallbackModel { id: "gpt-6.3-astra", label: "GPT-6.3 Astra", mode: None, via: None },
            FallbackModel { id: "gpt-6.2-astra", label: "GPT-6.2 Astra", mode: None, via: None },
            FallbackModel { id: "gpt-6.2-sol", label: "GPT-6.2 Sol", mode: None, via: None },
            FallbackModel { id: "gpt-6.1-terra", label: "GPT-6.1 Terra", mode: None, via: None },
            FallbackModel { id: "gpt-6.1-sol", label: "GPT-6.1 Sol", mode: None, via: None },
            FallbackModel { id: "gpt-6-astra", label: "GPT-6 Astra", mode: None, via: None },
            FallbackModel { id: "gpt-6-sol", label: "GPT-6 Sol", mode: None, via: None },
            FallbackModel { id: "gpt-6-luna", label: "GPT-6 Luna", mode: None, via: None },
            FallbackModel { id: "gpt-5.6-luna", label: "GPT-5.6 Luna", mode: None, via: None },
            FallbackModel {
                id: "default",
                label: "Codex default",
                mode: None,
                via: None,
            },
        ],
        Backend::Kimi => &[
            FallbackModel { id: "kimi-code/k3.2-flash", label: "K3.2 Flash", mode: None, via: None },
            FallbackModel { id: "kimi-code/k3.1-pro", label: "K3.1 Pro", mode: None, via: None },
            FallbackModel { id: "kimi-code/k3.1-pro-highspeed", label: "K3.1 Pro Highspeed", mode: None, via: None },
            FallbackModel { id: "kimi-code/k3", label: "K3", mode: None, via: None },
            FallbackModel { id: "kimi-code/kimi-for-coding", label: "K2.8 Preview", mode: None, via: None },
        ],
        Backend::Local => &[
            FallbackModel {
                id: "qwen2.5-coder-14b",
                label: "Qwen2.5-Coder 14B",
                mode: Some("code"),
                via: Some("localcoder"),
            },
            FallbackModel {
                id: "gemma-4",
                label: "Gemma 4",
                mode: Some("chat"),
                via: Some("Ollama"),
            },
            FallbackModel {
                id: "zimage",
                label: "Z-Image Turbo (image generation)",
                mode: Some("chat"),
                via: Some("zimg"),
            },
        ],
    }
}

pub fn default_model_for(backend: Backend, mode: Option<&str>) -> &'static str {
    let list = fallback_models_for(backend);
    if let Some(mode) = mode
        && let Some(found) = list.iter().find(|m| m.mode.is_none() || m.mode == Some(mode))
    {
        return found.id;
    }
    list[0].id
}

pub fn agent_full_name(backend: Backend) -> &'static str {
    match backend {
        Backend::Agy => "Antigravity",
        Backend::Claude => "Claude Code",
        Backend::Codex => "Codex",
        Backend::Kimi => "Kimi Code",
        Backend::Local => "Local LLM",
    }
}

#[derive(Debug, Clone, Copy)]
pub struct SlashCommand {
    pub name: &'static str,
    pub description: &'static str,
    pub hint: Option<&'static str>,
}

pub const SLASH_COMMANDS: &[SlashCommand] = &[
    // Shell & CLI runners
    SlashCommand { name: "/run", description: "Run a shell command in workspace (or !cmd)", hint: Some("/run ls -la") },
    SlashCommand { name: "/sh", description: "Alias for /run — execute shell command", hint: Some("/sh git status") },
    SlashCommand { name: "/agy", description: "Switch to agy or run agy CLI subcommand", hint: Some("/agy mcp list") },
    SlashCommand { name: "/models", description: "Run `agy models`", hint: None },
    SlashCommand { name: "/agents", description: "Run `agy agents`", hint: None },
    SlashCommand { name: "/mcp", description: "Run `agy mcp list`", hint: None },
    SlashCommand { name: "/plugins", description: "Run `agy plugins list`", hint: None },
    // App & session commands
    SlashCommand { name: "/new", description: "Start a new session", hint: None },
    SlashCommand { name: "/skills", description: "Choose a project or user skill", hint: None },
    SlashCommand { name: "/tasks", description: "Build, run or test in this conversation's folder", hint: None },
    SlashCommand { name: "/task", description: "Run a named task in this conversation's folder", hint: Some("/task test") },
    SlashCommand { name: "/changes", description: "Summarize skills, tools and modified files", hint: None },
    SlashCommand { name: "/usage", description: "Token and cost usage analytics", hint: None },
    SlashCommand { name: "/letter", description: "Open the letter from the Claude Code team", hint: None },
    SlashCommand { name: "/recap", description: "Watch your Codex Recap", hint: None },
    SlashCommand { name: "/rename", description: "Rename the current session", hint: Some("/rename My session title") },
    SlashCommand { name: "/cd", description: "Change working directory", hint: Some("/cd ~/projects") },
    SlashCommand { name: "/clear", description: "Clear chat stream", hint: None },
    SlashCommand { name: "/halt", description: "Stop active agent turn", hint: None },
    SlashCommand { name: "/theme", description: "Switch color theme (name, or cycle)", hint: Some("/theme slate") },
    SlashCommand { name: "/backend", description: "Switch agent (agy, claude, codex, local)", hint: Some("/backend claude") },
    SlashCommand { name: "/claude", description: "Switch to Claude Code (optional prompt)", hint: Some("/claude ") },
    SlashCommand { name: "/codex", description: "Switch to OpenAI Codex (optional prompt)", hint: Some("/codex ") },
    SlashCommand { name: "/local", description: "Switch to Local LLM on PC (optional prompt)", hint: Some("/local ") },
    SlashCommand { name: "/cloud", description: "Cloud conversations (sync|save|list|next|repo|open)", hint: Some("/cloud open <id>") },
    SlashCommand { name: "/dictate", description: "Speak your message", hint: None },
    SlashCommand { name: "/tts", description: "Read replies aloud, or stop (on, off)", hint: None },
    SlashCommand { name: "/speech", description: "Choose the speech language, and what recognises and speaks", hint: None },
    SlashCommand { name: "/speak", description: "Read the last reply aloud", hint: None },
    SlashCommand { name: "/drive", description: "Hands-free: talk and listen, screen off", hint: None },
    SlashCommand { name: "/copy", description: "Copy the last reply", hint: None },
    SlashCommand { name: "/allow", description: "Allow the pending tool approval once", hint: None },
    SlashCommand { name: "/always", description: "Always allow the pending tool approval", hint: None },
    SlashCommand { name: "/deny", description: "Deny the pending tool approval", hint: None },
    SlashCommand { name: "/top", description: "Scroll the conversation to the top", hint: None },
    SlashCommand { name: "/bottom", description: "Scroll the conversation to the latest", hint: None },
    SlashCommand { name: "/image", description: "Attach images (pick, or a path on the bridge)", hint: Some("/image ~/shot.png") },
    SlashCommand { name: "/hex", description: "Open a file in the hex editor", hint: Some("/hex firmware.bin") },
    SlashCommand { name: "/rc", description: "Join a Claude Remote Control session or manage it on PC", hint: Some("/rc <link>") },
    SlashCommand { name: "/model", description: "Switch model", hint: Some("/model opus") },
    SlashCommand { name: "/mode", description: "Switch mode (auto, manual, accept-edits, plan)", hint: Some("/mode plan") },
    SlashCommand { name: "/effort", description: "Set effort for the current model", hint: Some("/effort high") },
    SlashCommand { name: "/sync", description: "Sync .claude & .gemini git setup (pull|push|status)", hint: Some("/sync pull") },
    SlashCommand { name: "/login", description: "Sign in to the active agent", hint: None },
    SlashCommand { name: "/files", description: "Open File Manager", hint: None },
    SlashCommand { name: "/edit", description: "Open a file in the Editor tab", hint: Some("/edit src/main.rs") },
    SlashCommand { name: "/editor", description: "Open the Editor tab (optional file)", hint: Some("/editor src/main.rs") },
    SlashCommand { name: "/terminal", description: "Open the Shell tab", hint: None },
    SlashCommand { name: "/settings", description: "Open Settings (optional tab)", hint: Some("/settings keys") },
    SlashCommand { name: "/resume", description: "Resume a session (opens Sessions)", hint: None },
    SlashCommand { name: "/pause", description: "Pause all work and save where it stopped (Alt+Z)", hint: None },
    SlashCommand { name: "/unpause", description: "Resume the paused work", hint: None },
    SlashCommand { name: "/continue", description: "Resume latest or continue with another agent", hint: None },
    SlashCommand { name: "/resend", description: "Send the messages the agent hasn't seen (Alt+Enter)", hint: None },
    SlashCommand { name: "/rollover", description: "Hand the work over to a fresh session", hint: None },
    SlashCommand { name: "/shell", description: "Open the Shell tab (full terminal)", hint: None },
    SlashCommand { name: "/git", description: "Open the Git commit graph tab", hint: None },
    SlashCommand { name: "/issues", description: "GitHub or GitLab issues (optional number)", hint: Some("/issues 12") },
    SlashCommand { name: "/prs", description: "Pull or merge requests (optional number)", hint: Some("/prs 12") },
    SlashCommand { name: "/reconnect", description: "Restart / reconnect bridge", hint: None },
    SlashCommand { name: "/update-bridge", description: "Re-run termux-setup.sh and restart Termux bridge", hint: None },
    // Agent slash commands (forwarded to active backend)
    SlashCommand { name: "/plan", description: "Step-by-step planning before execution", hint: None },
    SlashCommand { name: "/goal", description: "Thorough long-running goal mode", hint: None },
    SlashCommand { name: "/compact", description: "Compact conversation context", hint: None },
    SlashCommand { name: "/boost", description: "Deep thinking & rigorous verification", hint: None },
    SlashCommand { name: "/grill-me", description: "Interactive interview on a plan", hint: None },
    SlashCommand { name: "/teamwork", description: "Multi-agent team workflow", hint: None },
    SlashCommand { name: "/swarm", description: "Shared-board agent swarm", hint: None },
    SlashCommand { name: "/browser", description: "Web browsing & interaction", hint: None },
    SlashCommand { name: "/schedule", description: "One-shot timer or recurring cron", hint: None },
    SlashCommand { name: "/learn", description: "Persist learned behavior", hint: None },
    SlashCommand { name: "/handoff", description: "Write a handoff for another session", hint: None },
    SlashCommand { name: "/pickup", description: "Pick up a handoff from another session", hint: None },
];

// --- Effort-variant grouping (`web/src/modelEffort.ts`) ---

#[derive(Debug, Clone)]
pub struct ModelOption {
    pub id: String,
    pub label: String,
    pub desc: Option<String>,
    pub efforts: Vec<String>,
    pub restricted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffortVariant {
    pub base: String,
    pub base_label: String,
    pub effort: String,
}

#[derive(Debug, Clone)]
pub struct EffortGroup {
    pub base: String,
    pub label: String,
    pub variants: Vec<(String, String)>, // (effort, full_model_id)
}

const EFFORT_ORDER: &[&str] = &["minimal", "low", "medium", "high", "xhigh", "max"];

fn effort_rank(e: &str) -> usize {
    EFFORT_ORDER.iter().position(|x| *x == e).unwrap_or(EFFORT_ORDER.len())
}

pub fn parse_variant(id: &str, label: &str) -> Option<EffortVariant> {
    let trimmed = label.trim_end();
    let open = trimmed.rfind('(')?;
    if !trimmed.ends_with(')') || open == 0 {
        return None;
    }
    let base_label = trimmed[..open].trim_end();
    if base_label.is_empty() {
        return None;
    }
    let inside = &trimmed[open + 1..trimmed.len() - 1];
    if inside.contains('(') || inside.contains(')') {
        return None;
    }
    let effort: String = inside.trim().to_ascii_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    // Only real effort levels: agy also names "Orchestrator (Neon)" (`...-orchestrator-neon`).
    if !EFFORT_ORDER.contains(&effort.as_str()) {
        return None;
    }
    let suffix = format!("-{effort}");
    if !id.to_ascii_lowercase().ends_with(&suffix) || id.len() <= suffix.len() {
        return None;
    }
    let base = id[..id.len() - suffix.len()].to_owned();
    Some(EffortVariant { base, base_label: base_label.to_owned(), effort })
}

pub struct GroupedModels {
    pub options: Vec<ModelOption>,
    pub groups: HashMap<String, EffortGroup>,
    pub variant_of: HashMap<String, EffortVariant>,
}

pub fn group_by_effort(models: &[ModelOption]) -> GroupedModels {
    let mut groups: HashMap<String, EffortGroup> = HashMap::new();
    let mut variant_of: HashMap<String, EffortVariant> = HashMap::new();
    let mut options: Vec<ModelOption> = Vec::new();
    for m in models {
        let Some(v) = parse_variant(&m.id, &m.label) else {
            options.push(m.clone());
            continue;
        };
        variant_of.insert(m.id.clone(), v.clone());
        let entry = groups.entry(v.base.clone()).or_insert_with(|| {
            options.push(ModelOption { id: v.base.clone(), label: v.base_label.clone(), desc: None, efforts: Vec::new(), restricted: m.restricted });
            EffortGroup { base: v.base.clone(), label: v.base_label.clone(), variants: Vec::new() }
        });
        entry.variants.push((v.effort, m.id.clone()));
    }
    for g in groups.values_mut() {
        g.variants.sort_by_key(|(e, _)| effort_rank(e));
        if let Some(opt) = options.iter_mut().find(|o| o.id == g.base) {
            opt.desc = Some(g.variants.iter().map(|(e, _)| e.as_str()).collect::<Vec<_>>().join(" · "));
        }
    }
    GroupedModels { options, groups, variant_of }
}

pub fn pick_variant<'a>(group: &'a EffortGroup, effort: &str) -> &'a str {
    if let Some((_, id)) = group.variants.iter().find(|(e, _)| e == effort) {
        return id;
    }
    if let Some((_, id)) = group.variants.iter().find(|(e, _)| e == "medium") {
        return id;
    }
    let mid = group.variants.len().saturating_sub(1) / 2;
    &group.variants[mid].1
}

/// The models to choose from, and what is chosen: the composer's and the car's pills and menus.
pub struct ModelChoice {
    /// Live from the bridge, else the registry fallback.
    pub raw: Vec<ModelOption>,
    pub grouped: GroupedModels,
    /// The chosen model's effort group, by its base.
    pub group: Option<String>,
    pub efforts: Vec<String>,
    pub effort: String,
    pub label: String,
    /// The chosen option's id.
    pub selected: String,
}

impl ModelChoice {
    pub fn new(backend: Backend, unavailable: bool, available: &[ModelInfo], model: &str, effort: &str) -> Self {
        let raw = build_raw_models(backend, unavailable, available, model);
        let grouped = group_by_effort(&raw);
        let variant = grouped.variant_of.get(model);
        let group = grouped.groups.get(variant.map_or(model, |v| v.base.as_str()));
        let selected_raw = raw.iter().find(|m| m.id == model);
        let efforts: Vec<String> = if let Some(g) = group {
            g.variants.iter().map(|(e, _)| e.clone()).collect()
        } else if let Some(raw) = selected_raw
            && !raw.efforts.is_empty()
        {
            raw.efforts.clone()
        } else if !grouped.groups.is_empty() {
            Vec::new()
        } else {
            let levels = match backend {
                Backend::Codex => codex_efforts(model),
                _ => default_efforts_for(backend).unwrap_or_default(),
            };
            levels.iter().map(|s| (*s).to_owned()).collect()
        };
        let effort = variant.map_or(effort, |v| v.effort.as_str()).to_owned();
        let label = group
            .map(|g| g.label.as_str())
            .or_else(|| selected_raw.map(|m| m.label.as_str()))
            .filter(|s| !s.is_empty())
            .unwrap_or(model)
            .to_owned();
        let selected = group.map_or_else(|| model.to_owned(), |g| g.base.clone());
        let group = group.map(|g| g.base.clone());
        Self { group, efforts, effort, label, selected, raw, grouped }
    }

    pub fn options(&self) -> &[ModelOption] {
        if self.grouped.groups.is_empty() { &self.raw } else { &self.grouped.options }
    }

    /// The model behind an option, at the chosen effort where it comes in several.
    pub fn model_of(&self, option: &str) -> String {
        self.grouped.groups.get(option).map_or(option, |g| pick_variant(g, &self.effort)).to_owned()
    }
}

// --- Composer state & UI ---

/// `--space-1` / `--space-2` / `--space-3`.
const S1: f32 = 4.0;
const S2: f32 = 8.0;
const S3: f32 = 12.0;
/// `.meta-pill` min-height.
const PILL_H: f32 = 30.0;
/// The model pill still names the model family at this width.
const MODEL_PILL_MIN_W: f32 = 72.0;
/// `--control-h`, `.composer-textarea` max-height.
const CONTROL_H: f32 = 44.0;
const COMPACT_CONTROL_H: f32 = 34.0;
/// The chevron that folds and opens the composer in compact windows.
const TOGGLE_W: f32 = 28.0;
const TEXTAREA_MAX_H: f32 = 140.0;
/// `.slash-menu` max-width / max-height, `.slash-item` min-height.
const MENU_MAX_W: f32 = 480.0;
const MENU_MAX_H: f32 = 300.0;
const ITEM_MIN_H: f32 = 40.0;
/// `.model-custom-row`: margin-top 4 + border 1 + padding 8 + input 32 + padding 4.
const CUSTOM_ROW_H: f32 = S1 + 1.0 + S2 + 32.0 + S1;
/// `button:disabled { opacity: .42 }`.
const DISABLED_OPACITY: f32 = 0.42;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum ComposerMenu {
    Slash,
    Models,
    Modes,
    Effort,
    Skills,
}

pub struct ComposerState {
    pub draft: String,
    pub focus_draft: bool,
    pub attachments: crate::attachments::Attachments,
    /// A pill the keyboard pressed ("mode", "effort").
    pub press: Option<&'static str>,
    pub show_slash: bool,
    pub show_models: bool,
    picker: Option<ComposerMenu>,
    pub show_skills: bool,
    pub skills_loading: bool,
    pub skills: Vec<crate::skills::Skill>,
    pub custom_model: String,
    pub dismissed_notice: String,
    pub mode_pref: String,
    pub effort_pref: String,
    pub model_prefs: HashMap<Backend, String>,
    /// `usePresentValue(notice)`: the last notice, kept while it sinks out.
    last_notice: Option<UsageNotice>,
    /// `lastCommands`: the last non-empty slash list, kept while the menu sinks out.
    last_commands: Vec<&'static SlashCommand>,
    last_skills: Vec<crate::skills::Skill>,
    mounted_menu: Option<ComposerMenu>,
    /// The textarea's height last frame (the composer box is painted before its content).
    input_h: f32,
    /// The composer field had focus last frame (`.composer:focus-within`).
    focused: bool,
    /// The custom model ID field had focus last frame (`.text-input:focus-visible`).
    custom_focused: bool,
    /// Opened to write one message; sending it folds the composer again.
    peek: bool,
    approval_waiting: bool,
}

impl Default for ComposerState {
    fn default() -> Self {
        let mut model_prefs = HashMap::new();
        for b in Backend::ALL {
            model_prefs.insert(b, default_model_for(b, None).to_owned());
        }
        Self {
            draft: String::new(),
            focus_draft: false,
            attachments: Default::default(),
            press: None,
            show_slash: false,
            show_models: false,
            picker: None,
            show_skills: false,
            skills_loading: false,
            skills: Vec::new(),
            custom_model: String::new(),
            dismissed_notice: String::new(),
            mode_pref: "auto".into(),
            effort_pref: "medium".into(),
            model_prefs,
            last_notice: None,
            last_commands: Vec::new(),
            last_skills: Vec::new(),
            mounted_menu: None,
            input_h: CONTROL_H,
            focused: false,
            custom_focused: false,
            peek: false,
            approval_waiting: false,
        }
    }
}

pub struct ComposerProps<'a> {
    pub disabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub is_streaming: bool,
    /// The bridge accepts messages while a turn runs.
    pub can_queue: bool,
    /// The bridge takes images for this agent.
    pub can_attach: bool,
    pub backend: Backend,
    pub agent_unavailable: bool,
    pub session_mode: Option<&'a str>,
    pub session_effort: Option<&'a str>,
    pub session_model: Option<&'a str>,
    pub available_models: &'a [ModelInfo],
    pub usage: Option<&'a Usage>,
    pub limits: Option<&'a Limits>,
    pub show_native_fields: bool,
    /// `Settings::composer_collapsed`; only compact windows fold the composer.
    pub collapsed: bool,
    /// An approval or question card is open above the composer.
    pub approval_waiting: bool,
    /// The microphone is open: the voice panel takes the composer's place.
    pub dictation: Option<&'a crate::voice::Dictation>,
    /// The device can recognise speech.
    pub can_listen: bool,
    pub read_aloud: bool,
    /// A reply is being read aloud.
    pub speaking: bool,
    /// The backdrop's blur source for the glass (`Backdrop::frost`); `None` = tinted fill only.
    pub frost: Option<fx::Frost>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ComposerAction {
    /// Open the microphone.
    Dictate,
    /// The voice panel's buttons.
    Dictation(PanelAction),
    /// The loudspeaker button: stops the reply being read, else switches reading aloud.
    Speaker,
    Send(String),
    RunCommand(String),
    AttachImage,
    Stop,
    ChangeMode(String),
    ChangeEffort(String),
    ChangeModel(String),
    RefreshUsage,
    SetCollapsed(bool),
}

impl ComposerState {
    /// Whether to draw the one-row composer this frame. The user's choice applies in compact
    /// windows; a waiting approval also folds an unused composer in a short one, so the card gets
    /// the room. Anything that needs the field or the pills opens it until the next message.
    fn fold(&mut self, ctx: &egui::Context, props: &ComposerProps<'_>) -> bool {
        let unused = !self.focused && self.draft.trim().is_empty() && self.attachments.is_empty();
        if props.approval_waiting && !self.approval_waiting && unused {
            self.peek = false;
        }
        self.approval_waiting = props.approval_waiting;
        if self.focus_draft || self.press.is_some() {
            self.peek = true;
        }
        if !crate::layout::is_compact(ctx) {
            self.peek = false;
            return false;
        }
        let for_approval = props.approval_waiting && unused && crate::layout::is_short(ctx);
        !self.peek && (props.collapsed || for_approval)
    }

    pub fn is_focused(&self) -> bool {
        self.focused
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.focused = focused;
    }

    pub fn has_popup(&self) -> bool {
        self.picker.is_some() || self.show_models || self.show_slash || self.show_skills
    }

    pub fn close_popups(&mut self) {
        self.picker = None;
        self.show_models = false;
        self.show_slash = false;
        self.show_skills = false;
    }

    /// The web's `prefill` prop (U4): replaces the draft, closes the slash menu and focuses the
    /// field (home suggestion cards, "edit and resend").
    /// Dictated text, to look over before sending. The keyboard stays away.
    pub(crate) fn insert_heard(&mut self, draft: String) {
        self.draft = draft;
        self.show_slash = false;
        self.peek = true;
    }

    pub fn set_draft(&mut self, text: &str) {
        self.draft = text.to_owned();
        self.show_slash = false;
        self.focus_draft = true;
    }

    pub fn selected_model<'a>(&'a self, backend: Backend, session_model: Option<&'a str>) -> &'a str {
        if let Some(m) = session_model.filter(|s| !s.is_empty()) {
            return m;
        }
        self.model_prefs.get(&backend).map(String::as_str).filter(|s| !s.is_empty()).unwrap_or_else(|| default_model_for(backend, None))
    }

    pub fn model_pref(&self, backend: Backend) -> Option<&str> {
        self.model_prefs.get(&backend).map(String::as_str)
    }

    pub fn set_model_pref(&mut self, backend: Backend, model_id: &str) {
        self.model_prefs.insert(backend, model_id.to_owned());
    }

    pub fn filter_commands(&self) -> Vec<&'static SlashCommand> {
        if !self.show_slash && !self.draft.starts_with('/') {
            return Vec::new();
        }
        let raw = if self.draft.starts_with('/') { self.draft.trim().to_ascii_lowercase() } else { "/".into() };
        if raw == "/" {
            return SLASH_COMMANDS.iter().collect();
        }
        let token = raw.split_whitespace().next().unwrap_or("/");
        let needle = token.strip_prefix('/').unwrap_or(token);
        SLASH_COMMANDS
            .iter()
            .filter(|c| c.name.starts_with(token) || c.description.to_ascii_lowercase().contains(needle))
            .collect()
    }

    fn insert_skill(&mut self, skill: &crate::skills::Skill, backend: Backend) {
        self.draft.insert_str(0, &skill.invocation(backend, false));
        self.show_skills = false;
        self.focus_draft = true;
    }

    fn menu_presence(&mut self, ctx: &egui::Context, requested: Option<ComposerMenu>) -> Option<(ComposerMenu, fx::Presence)> {
        let transition = |menu, open| fx::presence(ctx, Id::unique(("composer-popup", menu)), open, Motion::Float);
        let mut visible = self.mounted_menu.or(requested).and_then(|menu| {
            let presence = transition(menu, requested == Some(menu));
            presence.mounted.then_some((menu, presence))
        });
        if visible.is_none() {
            visible = requested.map(|menu| (menu, transition(menu, true)));
        }
        self.mounted_menu = visible.map(|(menu, _)| menu);
        visible
    }

    /// The usage notice, the composer (`.composer-wrap` > `.composer`) and its menus. Returns
    /// the actions the user triggered.
    pub fn show(&mut self, ui: &mut Ui, pal: &Palette, props: &ComposerProps<'_>) -> Vec<ComposerAction> {
        let mut actions = Vec::new();
        let backend = props.backend;
        let ctx = ui.ctx().clone();
        let fxc = Fx::of(&ctx);
        let tokens = fx::Tokens::from_palette(pal);
        let env = fx::Env { t: &tokens, frost: props.frost, busy: props.is_streaming, launching: false, fx: fxc };

        let current_mode = agent_mode(backend, props.session_mode.unwrap_or(&self.mode_pref));
        let current_model_id = self.selected_model(backend, props.session_model).to_owned();
        let current_effort_pref = props.session_effort.unwrap_or(&self.effort_pref).to_owned();

        let ModelChoice { raw: raw_models, grouped, group, efforts, effort: current_effort, label: model_label, selected: selected_option_id } =
            ModelChoice::new(backend, props.agent_unavailable, props.available_models, &current_model_id, &current_effort_pref);
        let group = group.and_then(|base| grouped.groups.get(&base));
        let model_options: &[ModelOption] = if grouped.groups.is_empty() { &raw_models } else { &grouped.options };

        let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() * 1000.0;
        let usage_view = describe_usage(backend, agent_full_name(backend), props.limits, props.usage, now_ms);

        // .composer-wrap: padding-top 8 (less when compact); the menus hang from its top edge
        let compact = crate::layout::is_compact(&ctx);
        let squeezed = crate::layout::is_squeezed(&ctx);
        let folded = self.fold(&ctx, props);
        let pad = if compact { S1 } else { S2 };
        let row_gap = if compact { S1 } else { S2 };
        let pill_h = if compact { 24.0 } else { PILL_H };
        let control_h = if compact { COMPACT_CONTROL_H } else { CONTROL_H };
        let textarea_max_h = if compact { 84.0 } else { TEXTAREA_MAX_H };
        let field_pad_v = if compact { 14.0 } else { 22.0 };
        let wrap_top = ui.cursor().top();
        let full = ui.available_rect_before_wrap();
        ui.add_space(if compact { 2.0 } else { S2 });

        // the usage colour follows the quota smoothly (notice and pill share it)
        let usage_tone = usage_view.fraction.map(|f| {
            let f = fx::tween(&ctx, Id::unique("composer-usage-fraction"), f as f32, 0.6, Ease::STANDARD);
            usage_colour(pal, f)
        });
        let comp_w = (full.width() - if compact { 16.0 } else { 24.0 }).clamp(120.0, 820.0);

        // 1. .usage-notice (in the wrap's flow, above the composer)
        let notice_shown = usage_view
            .notice
            .clone()
            .filter(|n| n.level == UsageLevel::Limit || n.key != self.dismissed_notice);
        if let Some(n) = &notice_shown {
            self.last_notice = Some(n.clone());
        }
        let np = fx::presence(&ctx, Id::unique("composer-usage-notice"), notice_shown.is_some(), Motion::Float);
        if np.mounted {
            if let Some(notice) = self.last_notice.clone()
                && let Some(key) = self.usage_notice(ui, pal, &env, &notice, usage_tone.unwrap_or(pal.warning), comp_w + 2.0, compact, np)
            {
                self.dismissed_notice = key;
            }
        } else {
            self.last_notice = None;
        }

        // 2. .composer (.composer-wrap has 12px horizontal padding)
        let comp_left = full.center().x - comp_w / 2.0;
        let inner_w = comp_w - 2.0 - 2.0 * pad;
        // The fold toggle leads the input row, in the same spot whether open or folded
        let toggle_w = if compact { TOGGLE_W + row_gap } else { 0.0 };
        let disabled_model = props.agent_unavailable;

        // .composer-meta-row pills
        let mut pills: Vec<Pill> = Vec::new();
        let tone = current_mode.tone.tone();
        pills.push(Pill {
            id: "mode",
            label: format!("Mode: {}", current_mode.id),
            tooltip: format!("Mode: {}", modes_for(backend).iter().map(|m| m.id).collect::<Vec<_>>().join(" → ")),
            kind: PillKind::Mode(tone),
            content: PillContent::Text { lead: Lead::Dot, text: current_mode.id.to_owned() },
            enabled: true,
        });
        let selected_effort = efforts.iter().position(|e| e == &current_effort)
            .or_else(|| efforts.len().checked_sub(1).map(|last| last / 2));
        if let Some(on) = selected_effort {
            let shown = efforts[on].clone();
            pills.push(Pill {
                id: "effort",
                label: format!("Effort: {shown}"),
                tooltip: format!("Effort: {}{}", efforts.join(" → "), if group.is_some() { " (part of the model)" } else { "" }),
                kind: PillKind::Neutral,
                content: PillContent::Text { lead: Lead::Bars { n: efforts.len(), on }, text: shown },
                enabled: true,
            });
        }
        let model_text = if disabled_model {
            "Unavailable".to_owned()
        } else if model_label.is_empty() {
            default_model_for(backend, Some(current_mode.id)).to_owned()
        } else {
            model_label.clone()
        };
        pills.push(Pill {
            id: "model",
            label: "Choose model".into(),
            tooltip: if disabled_model { format!("Set up {} first to load models", agent_full_name(backend)) } else { "Choose model".into() },
            kind: PillKind::Model,
            content: PillContent::Text { lead: Lead::Icon(Icon::Bolt, 11.0), text: model_text },
            enabled: !disabled_model,
        });
        pills.push(Pill {
            id: "slash",
            label: "Slash commands".into(),
            tooltip: "Slash commands".into(),
            kind: PillKind::Neutral,
            content: PillContent::Icon(Icon::Slash, 13.0),
            enabled: true,
        });
        if props.can_attach && props.available_models.iter().all(|m| m.id != current_model_id || m.images != Some(false)) {
            pills.push(Pill {
                id: "image",
                label: "Attach images".into(),
                tooltip: "Attach images".into(),
                kind: PillKind::Neutral,
                content: PillContent::Icon(Icon::Image, 13.0),
                enabled: !props.disabled,
            });
        }
        // Beside the image button and lit while on; while a reply is read, it stops that one.
        let read_aloud = if props.speaking { "Stop reading aloud" } else if props.read_aloud { "Replies are read aloud" } else { "Replies stay silent" };
        pills.push(Pill {
            id: "speaker",
            label: read_aloud.into(),
            tooltip: read_aloud.into(),
            kind: if props.read_aloud || props.speaking { PillKind::Model } else { PillKind::Neutral },
            content: PillContent::Icon(if props.read_aloud || props.speaking { Icon::Speaker } else { Icon::SpeakerOff }, 14.0),
            enabled: true,
        });
        if let Some(text) = &usage_view.pill {
            pills.push(Pill {
                id: "usage",
                label: format!("Usage: {text}"),
                tooltip: usage_view.tooltip.clone(),
                kind: PillKind::Usage(usage_tone),
                content: PillContent::Text { lead: Lead::None, text: text.clone() },
                enabled: true,
            });
        }
        let pill_style = TextStyle::web(Family::Sans, Weight::W600, TEXT_XS);
        let mut measured: Vec<(f32, Option<Arc<egui::Galley>>)> = pills
            .iter()
            .map(|p| match &p.content {
                PillContent::Icon(..) => (pill_h, None),
                PillContent::Text { lead, text } => {
                    let g = pill_style.galley(ui, text, Color32::PLACEHOLDER);
                    let w = (2.0 + 2.0 * S2 + lead.width() + g.size().x).min(inner_w);
                    (w, Some(g))
                }
            })
            .collect();
        // Cut the model name rather than start a second row
        if let Some(i) = pills.iter().position(|p| p.id == "model")
            && let PillContent::Text { text, .. } = &pills[i].content
            && let (w, Some(galley)) = &measured[i]
        {
            let over = measured.iter().map(|(w, _)| w + S1).sum::<f32>() - S1 - inner_w;
            let fitted = *w - over;
            if over > 0.0 && fitted >= MODEL_PILL_MIN_W {
                let cut = pill_style.galley_ellipsized(ui, text, Color32::PLACEHOLDER, galley.size().x - over);
                measured[i] = (fitted, Some(cut));
            }
        }
        // flex-wrap with gap 4 (rows and columns)
        let mut slots = Vec::with_capacity(pills.len());
        let (mut x, mut row) = (0.0f32, 0usize);
        for (w, _) in &measured {
            if x > 0.0 && x + w > inner_w + 0.5 {
                x = 0.0;
                row += 1;
            }
            slots.push((x, row));
            x += w + S1;
        }
        let rows = row + 1;
        let meta_h = rows as f32 * pill_h + (rows - 1) as f32 * S1;
        let pills_row_w = if rows == 1 { (x - S1).max(0.0) } else { inner_w };
        // While a turn runs a draft can be queued: Stop moves left to make room for Send
        let has_message = (!self.draft.trim().is_empty() || !self.attachments.is_empty()) && self.attachments.ready();
        let queueing = props.is_streaming && props.can_queue && has_message;
        let buttons_w = if queueing { 2.0 * control_h + row_gap } else { control_h };
        // When compact, place pills + input + send on the same line when the input still gets >= 200 pt.
        let inline_row = compact && rows == 1 && (toggle_w + pills_row_w + row_gap + 200.0 + row_gap + buttons_w <= inner_w);
        // A docked keyboard in a short window leaves room for the text only
        let show_pills = !folded && (inline_row || !squeezed);
        let input_h = if folded { control_h } else { self.input_h.clamp(control_h, textarea_max_h) };
        let one_row = inline_row || !show_pills;
        let images_h = if folded { 0.0 } else { self.attachments.height(row_gap) };
        let comp_h = images_h
            + if one_row {
                2.0 + 2.0 * pad + input_h
            } else {
                2.0 + 2.0 * pad + meta_h + row_gap + input_h
            };
        let top = ui.cursor().top();
        let comp = Rect::from_min_size(pos2(comp_left, top), vec2(comp_w, comp_h));
        // The edge ring is drawn just outside `comp`: the panel must not end at its edge (it clips)
        ui.allocate_rect(Rect::from_min_max(pos2(full.left(), top), pos2(full.right(), comp.bottom() + S1)), Sense::hover());
        let painter = ui.painter();
        let focus_line = (self.focused || self.has_popup()).then_some(pal.agent_line);
        fx::composer(painter, comp, &env, focus_line);
        let mut content = comp.shrink(1.0 + pad);
        if let Some(dictation) = props.dictation {
            self.focused = false;
            self.press = None;
            if let Some(action) = voice_panel::show(ui, pal, content, control_h, dictation) {
                actions.push(ComposerAction::Dictation(action));
            }
            footer(ui, pal, full.width(), comp_w, folded, compact, squeezed);
            return actions;
        }
        if !folded {
            content = self.attachments.show(ui, pal, content, row_gap);
        }

        // meta pills
        let inline_pill_y = content.bottom() - (control_h + pill_h) * 0.5;
        for ((pill, (w, galley)), (px, prow)) in pills.iter().zip(&measured).zip(&slots).filter(|_| show_pills) {
            let (left, py) = if inline_row {
                (content.left() + toggle_w, inline_pill_y)
            } else {
                (content.left(), content.top() + *prow as f32 * (pill_h + S1))
            };
            let rect = Rect::from_min_size(pos2(left + px, py), vec2(*w, pill_h));
            let id = Id::unique(("composer-pill", pill.id));
            let sense = if pill.enabled { Sense::click() } else { Sense::hover() };
            let resp = ui.interact(rect, id, sense);
            let (label, enabled) = (pill.label.clone(), pill.enabled);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, &label));
            let open = match pill.id {
                "mode" => self.picker == Some(ComposerMenu::Modes),
                "effort" => self.picker == Some(ComposerMenu::Effort),
                "model" => self.show_models,
                "slash" => self.show_slash,
                _ => false,
            };
            if pill.id == "speaker" && props.speaking {
                voice_panel::speaking_glow(ui, pal, rect);
            }
            paint_pill(ui, pal, rect, id, pill, galley.clone(), &resp, open);
            let resp = resp.on_hover_text(&pill.tooltip);
            if !(resp.clicked() || (pill.enabled && self.press == Some(pill.id))) {
                continue;
            }
            match pill.id {
                "mode" | "effort" => {
                    self.close_popups();
                    if self.press.is_some() {
                        let index = if pill.id == "mode" {
                            modes_for(backend).iter().position(|m| m.id == current_mode.id)
                        } else {
                            selected_effort
                        };
                        crate::keyboard::focus_menu(&ctx, index.unwrap_or(0));
                    } else {
                        crate::keyboard::reset_menu(&ctx);
                    }
                    if !open {
                        self.picker = Some(if pill.id == "mode" { ComposerMenu::Modes } else { ComposerMenu::Effort });
                    }
                }
                "model" => {
                    self.show_models = !self.show_models;
                    self.show_slash = false;
                    self.show_skills = false;
                }
                "slash" => {
                    self.show_slash = !self.show_slash;
                    self.show_models = false;
                    self.show_skills = false;
                }
                "image" => actions.push(ComposerAction::AttachImage),
                "speaker" => actions.push(ComposerAction::Speaker),
                _ => actions.push(ComposerAction::RefreshUsage),
            }
        }

        self.press = None;

        // .composer-input-row: textarea + round send / stop
        let row_top = if one_row { content.top() } else { content.top() + meta_h + row_gap };
        let area_left = content.left() + toggle_w + if inline_row && show_pills { pills_row_w + row_gap } else { 0.0 };
        if compact {
            let rect = Rect::from_min_size(pos2(content.left(), row_top + input_h - control_h), vec2(TOGGLE_W, control_h));
            let resp = ui.interact(rect, Id::unique("composer-fold"), Sense::click());
            let (label, icon) = if folded { ("Expand composer", Icon::ChevronUp) } else { ("Collapse composer", Icon::ChevronDown) };
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
            ghost_icon_button(ui, pal, rect, icon, 16.0, &resp);
            if resp.on_hover_text(label).clicked() {
                self.peek = folded;
                self.close_popups();
                if props.collapsed == folded {
                    actions.push(ComposerAction::SetCollapsed(!folded));
                }
                ctx.request_repaint();
            }
        }
        let send = Rect::from_min_size(pos2(content.right() - control_h, row_top + input_h - control_h), Vec2::splat(control_h));
        let stop = if queueing { send.translate(vec2(-(control_h + row_gap), 0.0)) } else { send };
        let area = Rect::from_min_max(pos2(area_left, row_top), pos2(stop.left() - row_gap, row_top + input_h));
        let placeholder = if props.disabled {
            props.disabled_reason.unwrap_or("Connect to send a prompt…").to_owned()
        } else {
            format!("Message {}", crate::agent_short(backend))
        };
        // textarea:disabled while disconnected (but typing stays allowed while streaming)
        let field_enabled = !(props.disabled && !props.is_streaming);
        let mounted = props.show_native_fields && field_enabled && !folded;
        let mut submit_now = false;
        let mut inner = input_surface(ui, pal, area, self.focused && mounted);
        let empty = self.draft.is_empty() && self.attachments.is_empty() && !folded;
        if props.speaking && empty {
            voice_panel::speaking_wave(ui, pal, area);
        }
        // While the round button stops the turn, the microphone sits in the field's empty end.
        let mic_rect = (empty && props.is_streaming && props.can_listen && field_enabled).then(|| {
            let w = if compact { 28.0 } else { 32.0 };
            inner.max.x -= w;
            Rect::from_min_size(pos2(inner.max.x + S2, area.top()), vec2(w, area.height()))
        });
        if let Some(rect) = mic_rect {
            let resp = ui.interact(rect, Id::unique("composer-mic"), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Dictate a message"));
            ghost_icon_button(ui, pal, rect, Icon::Mic, 18.0, &resp);
            if resp.on_hover_text("Dictate a message").clicked() {
                actions.push(ComposerAction::Dictate);
            }
        }
        let field_h_guess = (input_h - field_pad_v).max(0.0);
        let field_rect = Rect::from_min_size(pos2(inner.left(), area.center().y - field_h_guess / 2.0), vec2(inner.width(), field_h_guess));
        let opts = TextFieldOptions {
            hint: &placeholder,
            kind: FieldKind::Text,
            multiline: true,
            request_focus: mounted && std::mem::take(&mut self.focus_draft),
            min_rows: 1,
            max_rows: if compact { 4 } else { 6 },
            font_size: crate::fonts::web_size(TEXT_SM),
            text_colour: pal.text,
            hint_colour: pal.text_muted,
            accent: pal.agent[1],
            ..Default::default()
        };
        if mounted {
            // Desktop: Enter without Shift submits
            let desktop_enter = !cfg!(target_os = "android") && ui.input(|i| i.key_pressed(egui::Key::Enter) && !i.modifiers.shift && !i.modifiers.alt);
            // The field is centred in the textarea (11 px padding at its tallest, 7 px when compact)
            let mut field_ui = ui.new_child(egui::UiBuilder::new().max_rect(field_rect.with_max_y(area.top() + textarea_max_h)));
            field_ui.set_clip_rect(ui.clip_rect().intersect(area));
            let out = text_field(&mut field_ui, "composer-input", &mut self.draft, &opts);
            let want = (out.response.rect.height() + field_pad_v).clamp(control_h, textarea_max_h);
            if (want - self.input_h).abs() > 0.5 {
                self.input_h = want;
                ctx.request_repaint();
            }
            self.focused = out.focused || out.response.has_focus();
            if out.changed && !self.draft.starts_with('/') {
                self.show_slash = false;
            }
            if desktop_enter && self.focused {
                if self.draft.ends_with('\n') {
                    self.draft.pop();
                }
                submit_now = true;
            }
        } else {
            // Folded, overlay open or disabled: no native field, the text is painted in its place
            self.focused = false;
            if folded {
                // The image count and first line only; tapping it opens the composer to write
                let line = self.attachments.summary(self.draft.trim().lines().next().unwrap_or_default());
                crate::text_field::paint_hidden_field(ui, field_rect, &line, &TextFieldOptions { max_rows: 1, ..opts }, field_enabled);
                let resp = ui.interact(area, Id::unique("composer-open"), if field_enabled { Sense::click() } else { Sense::hover() });
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, field_enabled, "Write a message"));
                if resp.clicked() {
                    self.focus_draft = true;
                    ctx.request_repaint();
                }
            } else {
                crate::text_field::paint_hidden_field(ui, field_rect, &self.draft, &opts, field_enabled);
            }
        }

        // .btn-send: round primary (send) or danger (stop)
        if props.is_streaming {
            if send_button(ui, pal, stop, Id::unique("composer-stop"), "Stop generation", true, true).on_hover_text("Cancel current turn").clicked() {
                actions.push(ComposerAction::Stop);
            }
            if queueing && send_button(ui, pal, send, Id::unique("composer-send"), "Queue message", false, !props.disabled).on_hover_text("Send when the agent can take it").clicked() {
                submit_now = true;
            }
        } else if !has_message && self.draft.is_empty() && self.attachments.is_empty() && props.can_listen && !props.disabled {
            // Nothing to send yet: the same circle takes the message by voice
            if round_button(ui, pal, send, Id::unique("composer-send"), "Dictate a message", Icon::Mic, true).on_hover_text("Dictate a message").clicked() {
                actions.push(ComposerAction::Dictate);
            }
        } else {
            let can_send = !props.disabled && has_message;
            let tip = if props.disabled { props.disabled_reason.unwrap_or("Not connected") } else { "Send prompt (Enter)" };
            if send_button(ui, pal, send, Id::unique("composer-send"), "Send prompt", false, can_send).on_hover_text(tip).clicked() {
                submit_now = true;
            }
        }

        if submit_now && !props.disabled && (!props.is_streaming || props.can_queue) {
            let trimmed = self.draft.trim().to_owned();
            let command = trimmed.starts_with(['/', '!']);
            if command || has_message {
                self.peek = false;
                self.draft.clear();
                self.show_slash = false;
                self.show_models = false;
                self.show_skills = false;
                if command {
                    actions.push(ComposerAction::RunCommand(trimmed));
                } else {
                    actions.push(ComposerAction::Send(self.attachments.attach_to(&trimmed)));
                }
            }
        }
        // 3. Menus (`.slash-menu`), floating cleanly above the composer wrap
        let menu_w = comp_w.min(MENU_MAX_W);
        let menu_left = comp_left + (comp_w - menu_w) / 2.0;
        let menu_bottom = (wrap_top - S1).max(ctx.content_rect().top() + 104.0);
        if self.show_models || self.show_slash || self.show_skills || (self.picker == Some(ComposerMenu::Effort) && efforts.is_empty()) {
            self.picker = None;
        }
        let filtered = if self.picker.is_some() || self.show_models || self.show_skills || (folded && !self.show_slash) { Vec::new() } else { self.filter_commands() };
        let requested = if self.picker.is_some() {
            self.picker
        } else if self.show_skills {
            Some(ComposerMenu::Skills)
        } else if self.show_models && !model_options.is_empty() {
            Some(ComposerMenu::Models)
        } else if !filtered.is_empty() {
            self.last_commands = filtered;
            Some(ComposerMenu::Slash)
        } else {
            None
        };
        let visible = self.menu_presence(&ctx, requested);
        let place = (menu_left, menu_w, menu_bottom);
        if let Some((ComposerMenu::Modes, p)) = visible {
            let modes = modes_for(backend);
            let items: Vec<_> = modes.iter().map(|m| MenuItem {
                key: m.id.into(), name: m.id.into(), desc: mode_hint(m.id).into(),
                restricted: false, selected: m.id == current_mode.id,
            }).collect();
            let (clicked, rect) = menu(ui, pal, &env, p, place, "mode-menu", &items, None, |_, _| {});
            if let Some(i) = clicked {
                let next = modes[i].id;
                if next != current_mode.id {
                    actions.push(ComposerAction::ChangeMode(next.to_owned()));
                    if let Some(cur) = fallback_models_for(backend).iter().find(|m| m.id == current_model_id)
                        && cur.mode.is_some_and(|m| m != next)
                    {
                        actions.push(ComposerAction::ChangeModel(default_model_for(backend, Some(next)).to_owned()));
                    }
                }
                self.picker = None;
            } else if !p.exiting && outside_menu(&ctx, rect, wrap_top) {
                self.picker = None;
            }
        }
        if let Some((ComposerMenu::Effort, p)) = visible {
            let (focus, enter) = crate::keyboard::menu_row(&ctx, efforts.len());
            let mut picked = focus.filter(|_| enter);
            let height = constellation::height(menu_w - 2.0 - 2.0*S1, efforts.len());
            let (_, rect) = menu(ui, pal, &env, p, place, "effort-menu", &[], Some(height), |ui, r| {
                if !fxc.still { fxc.animate(ui.ctx()); }
                let map = constellation::Map {
                    model: &current_model_id, levels: &efforts,
                    selected: selected_effort,
                    focus, accent: pal.agent[0], text: pal.text,
                    time: if fxc.still { 0.0 } else { fxc.deco() as f32 },
                };
                picked = map.show(ui, r).or(picked);
            });
            if !p.exiting && let Some(next) = picked.and_then(|i| efforts.get(i)) {
                if next != &current_effort {
                    if let Some(g) = group {
                        actions.push(ComposerAction::ChangeModel(pick_variant(g, next).to_owned()));
                    } else {
                        actions.push(ComposerAction::ChangeEffort(next.clone()));
                    }
                }
                self.picker = None;
            } else if !p.exiting && outside_menu(&ctx, rect, wrap_top) {
                self.picker = None;
            }
        }
        if let Some((ComposerMenu::Skills, sp)) = visible {
            if self.show_skills && !self.skills.is_empty() {
                self.last_skills = self.skills.clone();
            }
            let loading = self.show_skills && self.skills_loading;
            let skills = if self.show_skills { &self.skills } else { &self.last_skills };
            let items: Vec<MenuItem> = if loading {
                vec![MenuItem { key: String::new(), name: "Scanning skills…".into(), desc: String::new(), restricted: false, selected: false }]
            } else {
                skills
                    .iter()
                    .map(|skill| {
                        let description = skill.description.split(". ").next().unwrap_or(&skill.description);
                        let description: String = description.chars().take(64).collect();
                        MenuItem {
                            key: skill.name.clone(),
                            name: skill.name.clone(),
                            desc: if skill.project { format!("project · {description}") } else { description },
                            restricted: false,
                            selected: false,
                        }
                    })
                    .collect()
            };
            let (clicked, _) = menu(ui, pal, &env, sp, (menu_left, menu_w, menu_bottom), "skills-menu", &items, None, |_, _| {});
            if let Some(skill) = (!loading).then(|| clicked.and_then(|i| skills.get(i))).flatten().cloned() {
                self.insert_skill(&skill, backend);
            }
        }
        if let Some((ComposerMenu::Models, mp)) = visible {
            let picked = self.model_menu(ui, pal, &env, mp, (menu_left, menu_w, menu_bottom), model_options, &selected_option_id, props.show_native_fields);
            match picked {
                Some(MenuPick::Option(id)) => {
                    let chosen = if let Some(g) = grouped.groups.get(&id) { pick_variant(g, &current_effort).to_owned() } else { id };
                    actions.push(ComposerAction::ChangeModel(chosen));
                    self.show_models = false;
                }
                Some(MenuPick::Custom(id)) => {
                    actions.push(ComposerAction::ChangeModel(id));
                    self.custom_model.clear();
                    self.show_models = false;
                }
                None => {}
            }
        }
        if let Some((ComposerMenu::Slash, sp)) = visible {
            let list = self.last_commands.clone();
            if let Some(cmd) = slash_menu(ui, pal, &env, sp, (menu_left, menu_w, menu_bottom), &list) {
                if cmd.hint.is_some() {
                    self.set_draft(&format!("{} ", cmd.name));
                } else {
                    self.peek = false;
                    self.show_slash = false;
                    self.draft.clear();
                    actions.push(ComposerAction::RunCommand(cmd.name.to_owned()));
                }
            }
        }

        footer(ui, pal, full.width(), comp_w, folded, compact, squeezed);
        actions
    }

    /// `.usage-notice` (+ `.is-limit`): alert icon, bold tone title, body, dismiss (warn only).
    /// `one_line` puts the body beside the title and cuts it to fit (hover shows all of it).
    /// Returns the notice key when dismissed.
    #[allow(clippy::too_many_arguments)]
    fn usage_notice(&mut self, ui: &mut Ui, pal: &Palette, env: &fx::Env<'_>, n: &UsageNotice, tone: Color32, w: f32, one_line: bool, p: fx::Presence) -> Option<String> {
        let limit = n.level == UsageLevel::Limit;
        let full = ui.available_rect_before_wrap();
        let left = full.center().x - w / 2.0;
        let close_w = if limit { 0.0 } else { 26.0 + S2 };
        let body_w = w - 2.0 - 2.0 * S3 - 15.0 - S2 - close_w;
        let lh = crate::fonts::web_size(TEXT_XS) * 1.45;
        let title_style = TextStyle::web(Family::Sans, Weight::W700, TEXT_XS).line_height(1.45);
        let body_style = TextStyle::web(Family::Sans, Weight::W400, TEXT_XS).line_height(1.45);
        let pad_v = if one_line { S1 } else { S2 };
        let (title, body, body_at, text_h) = if one_line {
            let title = title_style.galley_ellipsized(ui, &n.title, tone, body_w);
            let x = title.size().x + S2;
            let body = body_style.galley_ellipsized(ui, &n.body, pal.text, body_w - x);
            (title, body, vec2(x, 0.0), lh.max(18.0))
        } else {
            let title = title_style.galley_wrapped(ui, &n.title, tone, body_w);
            let body = body_style.galley_wrapped(ui, &n.body, pal.text, body_w);
            let title_h = title.size().y.max(lh);
            let text_h = title_h + body.size().y.max(lh);
            (title, body, vec2(0.0, title_h), text_h)
        };
        let h = 2.0 + 2.0 * pad_v + text_h;
        let rect = Rect::from_min_size(pos2(left, ui.cursor().top()), vec2(w, h));
        let hover = ui.allocate_rect(Rect::from_min_max(pos2(full.left(), rect.top()), pos2(full.right(), rect.bottom())), Sense::hover());
        if one_line {
            hover.on_hover_text(format!("{}\n{}", n.title, n.body));
        }
        ui.add_space(pad_v); // margin-bottom
        let mut dismissed = None;
        let t = p.transform(rect);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
        child.multiply_opacity(p.opacity);
        child.with_visual_transform(t, |ui| {
            let painter = ui.painter().clone();
            fx::floating(&painter, rect, Floating::UsageNotice { tone }, env);
            let inner = rect.shrink2(vec2(1.0 + S3, 1.0 + pad_v));
            paint_icon(&painter, Icon::Alert, pos2(inner.left() + 7.5, inner.top() + 1.0 + 7.5 + (lh - 15.0).max(0.0) / 2.0 - 1.0), 15.0, tone);
            let tx = inner.left() + 15.0 + S2;
            painter.galley(pos2(tx, inner.top()), title.clone(), tone);
            painter.galley(pos2(tx, inner.top()) + body_at, body.clone(), pal.text);
            if !limit {
                let close_y = if one_line { rect.center().y - 13.0 } else { inner.top() };
                let close = Rect::from_min_size(pos2(inner.right() - 26.0, close_y), Vec2::splat(26.0));
                let resp = ui.interact(close, Id::unique("usage-notice-close"), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Dismiss usage warning"));
                ghost_icon_button(ui, pal, close, Icon::Close, 13.0, &resp);
                if resp.clicked() && !p.exiting {
                    dismissed = Some(n.key.clone());
                }
            }
        });
        dismissed
    }

    /// The model menu (`.slash-menu` role=listbox "Select model") with the custom ID row.
    #[allow(clippy::too_many_arguments)]
    fn model_menu(
        &mut self,
        ui: &Ui,
        pal: &Palette,
        env: &fx::Env<'_>,
        p: fx::Presence,
        (left, w, bottom): (f32, f32, f32),
        options: &[ModelOption],
        selected: &str,
        native_fields: bool,
    ) -> Option<MenuPick> {
        let items: Vec<MenuItem> = options
            .iter()
            .map(|m| MenuItem { key: m.id.clone(), name: m.label.clone(), desc: m.desc.clone().unwrap_or_else(|| m.id.clone()), restricted: m.restricted, selected: m.id == selected })
            .collect();
        let mut pick = None;
        let custom_focused = self.custom_focused;
        let mut custom_out = (false, false, false);
        let (clicked, _) = menu(ui, pal, env, p, (left, w, bottom), "model-menu", &items, Some(CUSTOM_ROW_H), |ui, row| {
            custom_out = custom_row(ui, pal, row, &mut self.custom_model, native_fields && !p.animating && !p.exiting, custom_focused);
        });
        let (use_clicked, submitted, focused) = custom_out;
        self.custom_focused = focused;
        if let Some(i) = clicked {
            pick = Some(MenuPick::Option(items[i].key.clone()));
        }
        let id = self.custom_model.trim().to_owned();
        if (use_clicked || submitted) && !id.is_empty() {
            pick = Some(MenuPick::Custom(id));
        }
        pick
    }
}

enum MenuPick {
    Option(String),
    Custom(String),
}

/// One `.slash-item`: `.slash-name` (mono 12/700, agent-ink) and `.slash-desc` (12, muted,
/// right-aligned, at most 48 % wide; `.is-restricted` = warning + alert icon).
struct MenuItem {
    key: String,
    name: String,
    desc: String,
    restricted: bool,
    selected: bool,
}

/// The slash command menu (`.slash-menu` role=listbox "Slash commands").
fn slash_menu(ui: &Ui, pal: &Palette, env: &fx::Env<'_>, p: fx::Presence, place: (f32, f32, f32), list: &[&'static SlashCommand]) -> Option<&'static SlashCommand> {
    let items: Vec<MenuItem> = list
        .iter()
        .map(|c| MenuItem { key: c.name.to_owned(), name: c.name.to_owned(), desc: c.description.to_owned(), restricted: false, selected: false })
        .collect();
    let (clicked, _) = menu(ui, pal, env, p, place, "slash-menu", &items, None, |_, _| {});
    clicked.map(|i| list[i])
}

/// A `.slash-menu`: floating glass (`fx::floating`), scrolling items and an
/// optional footer row of `footer_h` (drawn by `footer`). `bottom` is its bottom edge. Returns
/// the clicked item.
#[allow(clippy::too_many_arguments)]
fn menu(
    ui: &Ui,
    pal: &Palette,
    env: &fx::Env<'_>,
    p: fx::Presence,
    (left, w, bottom): (f32, f32, f32),
    salt: &str,
    items: &[MenuItem],
    footer_h: Option<f32>,
    footer: impl FnOnce(&mut Ui, Rect),
) -> (Option<usize>, Rect) {
    let ctx = ui.ctx().clone();
    // item width = menu - border - padding 4 x 2; text box = item - padding 12 x 2
    let item_w = w - 2.0 - 2.0 * S1;
    let text_w = item_w - 2.0 * S3;
    let name_style = TextStyle::web(Family::Mono, Weight::W700, TEXT_XS);
    let desc_style = TextStyle::web(Family::Sans, Weight::W400, TEXT_XS);
    let laid: Vec<(Arc<egui::Galley>, Arc<egui::Galley>, f32)> = items
        .iter()
        .map(|it| {
            let icon_w = if it.restricted { 11.0 + 4.0 } else { 0.0 };
            let max_desc = text_w * 0.48;
            let desc = ui.fonts_mut(|f| {
                let mut job = desc_style.job(&it.desc, Color32::PLACEHOLDER, (max_desc - icon_w).max(10.0));
                job.halign = egui::Align::RIGHT;
                f.layout_job(job)
            });
            let desc_w = (desc.size().x + icon_w).min(max_desc);
            let name_w = (text_w - desc_w - S3).max(10.0);
            let name = name_style.galley_wrapped(ui, &it.name, Color32::PLACEHOLDER, name_w);
            let h = (2.0 * S2 + name.size().y.max(desc.size().y)).max(ITEM_MIN_H);
            (name, desc, h)
        })
        .collect();
    let (kb_row, kb_pick) = if items.is_empty() { (None, false) } else { crate::keyboard::menu_row(&ctx, items.len()) };
    let items_h: f32 = laid.iter().map(|l| l.2).sum();
    let content_h = S1 + items_h + footer_h.unwrap_or(0.0) + S1;
    let avail_above = (bottom - (ctx.content_rect().top() + 8.0)).max(96.0);
    let h = (content_h + 2.0).min(MENU_MAX_H).min(avail_above);
    let rect = Rect::from_min_max(pos2(left, bottom - h), pos2(left + w, bottom));
    let mut clicked = None;
    egui::Area::new(Id::unique(("composer-menu", salt)))
        .order(egui::Order::Foreground)
        .fade_in(false)
        .fixed_pos(rect.min)
        .constrain(false)
        .show(&ctx, |ui| {
            ctx.set_transform_layer(ui.layer_id(), p.transform(rect));
            ui.set_opacity(p.opacity);
            if p.exiting {
                ui.disable();
            }
            ui.set_clip_rect(rect.expand(60.0));
            ui.set_min_size(rect.size());
            fx::floating(ui.painter(), rect, Floating::SlashMenu, env);
            let (pr, _) = fx::padding_box(rect, 14.0, 1.0);
            let mut scroll_ui = ui.new_child(egui::UiBuilder::new().max_rect(pr));
            scroll_ui.set_clip_rect(pr);
            egui::ScrollArea::vertical()
                .id_salt(("composer-menu-scroll", salt))
                .max_height(pr.height())
                .auto_shrink([false, false])
                .show(&mut scroll_ui, |ui| {
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    ui.add_space(S1);
                    for (i, (it, (name, desc, ih))) in items.iter().zip(&laid).enumerate() {
                        let (r, _) = ui.allocate_exact_size(vec2(pr.width(), *ih), Sense::hover());
                        let item = Rect::from_min_max(pos2(r.left() + S1, r.top()), pos2(r.right() - S1, r.bottom()));
                        let resp = ui.interact(item, Id::unique(("composer-menu-item", salt, &it.key)), Sense::click());
                        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::ListItem, true, it.selected, &it.name));
                        let kb = kb_row == Some(i);
                        if kb {
                            resp.scroll_to_me(None);
                        }
                        if menu_item(ui, pal, item, it, name.clone(), desc.clone(), &resp, kb) || (kb && kb_pick) {
                            clicked = Some(i);
                        }
                    }
                    if let Some(fh) = footer_h {
                        let (r, _) = ui.allocate_exact_size(vec2(pr.width(), fh), Sense::hover());
                        footer(ui, Rect::from_min_max(pos2(r.left() + S1, r.top()), pos2(r.right() - S1, r.bottom())));
                    }
                    ui.add_space(S1);
                });
        });
    if !p.animating {
        ctx.set_transform_layer(egui::LayerId::new(egui::Order::Foreground, Id::unique(("composer-menu", salt))), TSTransform::IDENTITY);
    }
    (clicked.filter(|_| !p.exiting), rect)
}

/// One `.slash-item`. Returns whether it was clicked.
#[allow(clippy::too_many_arguments)]
fn menu_item(ui: &Ui, pal: &Palette, item: Rect, it: &MenuItem, name: Arc<egui::Galley>, desc: Arc<egui::Galley>, resp: &egui::Response, keyboard: bool) -> bool {
    let painter = ui.painter();
    let active = keyboard || it.selected || resp.hovered() || resp.is_pointer_button_down_on();
    // transition: background var(--ease), padding-left 140ms ease
    let k = fx::tween(ui.ctx(), resp.id.with("active"), if active { 1.0 } else { 0.0 }, 0.14, Ease::EASE);
    if k > 0.0 {
        fx::fill_rrect(painter, item, pal.corners.control, fx::Fill::Solid(pal.agent_soft.gamma_multiply(k)));
        // box-shadow: inset 3px 0 0 agent-1 (clipped by the 8 px radius)
        let bar = fx::clip_to_rect(&fx::rrect_path(item, pal.corners.control), Rect::from_min_max(item.min, pos2(item.left() + 3.0, item.bottom())));
        if bar.len() >= 3 {
            painter.add(Shape::convex_polygon(bar, pal.agent[0].gamma_multiply(k), Stroke::NONE));
        }
    }
    let pad_l = S3 + 6.0 * k;
    let text = Rect::from_min_max(pos2(item.left() + pad_l, item.top() + S2), pos2(item.right() - S3, item.bottom() - S2));
    let cy = item.center().y;
    painter.galley(pos2(text.left(), cy - name.size().y / 2.0), name, pal.ink);
    let desc_col = if it.restricted { pal.warning } else { pal.text_muted };
    let dx = text.right() - desc.size().x;
    // the right-aligned galley's own rect starts left of 0 when lines are shorter than the wrap
    let dx = dx - desc.rect.left();
    painter.galley(pos2(dx, cy - desc.size().y / 2.0), desc.clone(), desc_col);
    if it.restricted {
        let first_line_left = desc.rows.first().map_or(0.0, |r| r.rect().left()) + dx;
        let first_line_y = cy - desc.size().y / 2.0 + desc.rows.first().map_or(desc.size().y, |r| r.rect().height()) / 2.0;
        paint_icon(painter, Icon::Alert, pos2(first_line_left - 4.0 - 5.5, first_line_y), 11.0, desc_col);
    }
    resp.clicked()
}

/// `.model-custom-row`: border-top, a mono `.text-input` (native field) and a `.btn-secondary
/// .btn-xs` "Use". Returns (Use clicked, field submitted, field focused).
fn custom_row(ui: &mut Ui, pal: &Palette, row: Rect, value: &mut String, mount: bool, focused: bool) -> (bool, bool, bool) {
    let painter = ui.painter().clone();
    let border_y = row.top() + S1;
    painter.rect_filled(Rect::from_min_max(pos2(row.left(), border_y), pos2(row.right(), border_y + 1.0)), 0.0, pal.border);
    let inner = Rect::from_min_max(pos2(row.left() + S2, border_y + 1.0 + S2), pos2(row.right() - S2, row.bottom() - S1));
    let use_label = TextStyle::web(Family::Sans, Weight::W600, TEXT_XS).galley(ui, "Use", Color32::PLACEHOLDER);
    let use_w = 2.0 + 2.0 * S3 + use_label.size().x;
    let cy = inner.center().y;
    let use_rect = Rect::from_center_size(pos2(inner.right() - use_w / 2.0, cy), vec2(use_w, 28.0));
    let input = Rect::from_min_max(pos2(inner.left(), cy - 16.0), pos2(use_rect.left() - S2, cy + 16.0));
    // .text-input (min-height 32 here): surface, 1 px border, radius 8; focus: agent-2 + 3 px soft ring
    if focused && mount {
        fx::box_shadows(&painter, input, pal.corners.control, &[fx::BoxShadow::new(0.0, 0.0, 0.0, 3.0, pal.agent_soft)]);
    }
    fx::fill_rrect(&painter, input, pal.corners.control, fx::Fill::Solid(pal.surface));
    let bc = if focused && mount { pal.agent[1] } else { pal.border };
    fx::ring(&painter, input, pal.corners.control, 1.0, |_| bc);
    let field = input.shrink2(vec2(1.0 + S3, 1.0));
    let (mut submitted, mut now_focused) = (false, false);
    if mount {
        let opts = TextFieldOptions {
            hint: "Other model ID…",
            kind: FieldKind::Code,
            font_size: crate::fonts::web_size(TEXT_XS),
            text_colour: pal.text,
            hint_colour: pal.text_muted,
            accent: pal.agent[1],
            ..Default::default()
        };
        let out = ui.scope_builder(egui::UiBuilder::new().max_rect(field), |ui| {
            // centre the one-line field vertically
            let h = crate::fonts::web_size(TEXT_XS) * 1.35;
            ui.add_space(((field.height() - h) / 2.0).max(0.0));
            text_field(ui, "custom-model-id", value, &opts)
        });
        submitted = out.inner.submitted;
        now_focused = out.inner.focused || out.inner.response.has_focus();
    } else {
        let (text, colour) = if value.is_empty() { ("Other model ID…", pal.text_muted) } else { (value.as_str(), pal.text) };
        let g = TextStyle::web(Family::Mono, Weight::W400, TEXT_XS).galley(ui, text, colour);
        painter.with_clip_rect(field).galley(pos2(field.left(), cy - g.size().y / 2.0), g, colour);
    }
    let enabled = !value.trim().is_empty();
    let resp = ui.interact(use_rect, Id::unique("model-custom-use"), if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, "Use"));
    // .btn-secondary (agent-tinted sweep) .btn-xs (pill)
    let h = fx::tween(ui.ctx(), resp.id.with("hover"), if enabled && resp.hovered() { 1.0 } else { 0.0 }, 0.18, Ease::STANDARD);
    let mut p = painter.clone();
    if !enabled {
        p.multiply_opacity(DISABLED_OPACITY);
    }
    let (a, b) = neutral_sweep(pal, h);
    fx::fill_rrect(&p, use_rect, 14.0, fx::Fill::Linear(120.0, &[(0.0, a), (1.0, b)]));
    let border = crate::theme::lerp(pal.border, pal.border_strong, h);
    fx::ring(&p, use_rect, 14.0, 1.0, |_| border);
    p.galley(pos2(use_rect.center().x - use_label.size().x / 2.0, cy - use_label.size().y / 2.0), use_label, pal.text);
    (resp.clicked(), submitted, now_focused)
}

/// The neutral `.meta-pill` / `.btn-secondary` background: `linear-gradient(120deg,
/// surface-raised, color-mix(agent-2 10%, surface))`, on hover `(surface-hover,
/// color-mix(agent-2 16%, surface-raised))`; `h` = hover progress.
fn neutral_sweep(pal: &Palette, h: f32) -> (Color32, Color32) {
    let lerp = crate::theme::lerp;
    (
        lerp(pal.surface_raised, pal.surface_hover, h),
        lerp(mix(pal.agent[1], 0.10, pal.surface), mix(pal.agent[1], 0.16, pal.surface_raised), h),
    )
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum PillKind {
    /// `.pill-mode .mode-tone-*`
    Mode(Tone),
    /// `.meta-pill` (effort, slash)
    Neutral,
    /// `.pill-model`
    Model,
    /// `.usage-meta`, in the usage colour when a quota is known.
    Usage(Option<Color32>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Lead {
    None,
    /// `.pill-dot` (7 px, tone, glow 6 px)
    Dot,
    /// `.effort-bars`: `n` bars, the first `on + 1` lit
    Bars { n: usize, on: usize },
    Icon(Icon, f32),
}

impl Lead {
    /// Width including the 4 px gap after it.
    fn width(self) -> f32 {
        match self {
            Lead::None => 0.0,
            Lead::Dot => 7.0 + S1,
            Lead::Bars { n, .. } => n as f32 * 3.0 + n.saturating_sub(1) as f32 * 2.0 + S1,
            Lead::Icon(_, size) => size + S1,
        }
    }
}

enum PillContent {
    Text { lead: Lead, text: String },
    /// `.pill-icon` (30 x 30)
    Icon(Icon, f32),
}

struct Pill {
    id: &'static str,
    label: String,
    tooltip: String,
    kind: PillKind,
    content: PillContent,
    enabled: bool,
}

/// One `.meta-pill`: background + border per kind (hover tweened 180 ms), the inset top
/// highlight, the hover/active glint sweep, `:active { scale(.95) }`, and its content.
#[allow(clippy::too_many_arguments)]
fn paint_pill(ui: &mut Ui, pal: &Palette, rect: Rect, id: Id, pill: &Pill, galley: Option<Arc<egui::Galley>>, resp: &egui::Response, open: bool) {
    let hovered = pill.enabled && (resp.hovered() || resp.is_pointer_button_down_on());
    let pressed = pill.enabled && resp.is_pointer_button_down_on();
    let h = fx::tween(ui.ctx(), id.with("hover"), if hovered { 1.0 } else { 0.0 }, 0.18, Ease::STANDARD);
    let lerp = crate::theme::lerp;
    let (bg, border, fg) = match pill.kind {
        PillKind::Mode(t) => {
            let (c, c2) = (pal.tone(t), pal.tone_2(t));
            ((lerp(alpha(c, 0.14), alpha(c, 0.22), h), lerp(alpha(c2, 0.12), alpha(c2, 0.18), h)), alpha(c, 0.35), c)
        }
        PillKind::Model => ((alpha(pal.agent[0], 0.24), alpha(pal.agent[2], 0.24)), pal.agent_line, pal.ink),
        PillKind::Neutral => (neutral_sweep(pal, h), pal.border, lerp(pal.text_secondary, pal.text, h)),
        PillKind::Usage(Some(c)) => ((lerp(alpha(c, 0.14), alpha(c, 0.22), h), lerp(alpha(c, 0.08), alpha(c, 0.14), h)), alpha(c, 0.55), c),
        // no quota known: the inner `.tabular-meta` keeps `--text-muted`
        PillKind::Usage(None) => (neutral_sweep(pal, h), pal.border, pal.text_muted),
    };
    let _ = open;
    let scale = if pressed { 0.95 } else { 1.0 };
    let t = TSTransform::new(rect.center().to_vec2() * (1.0 - scale), scale);
    ui.with_visual_transform(t, |ui| {
        let mut painter = ui.painter().clone();
        if !pill.enabled {
            painter.multiply_opacity(DISABLED_OPACITY);
        }
        let pill_r = pal.corners.pill(rect.height());
        fx::fill_rrect(&painter, rect, pill_r, fx::Fill::Linear(120.0, &[(0.0, bg.0), (1.0, bg.1)]));
        fx::ring(&painter, rect, pill_r, 1.0, |_| border);
        if pill.enabled {
            let (pr, pc) = fx::padding_box(rect, pill_r, 1.0);
            fx::inset_highlight(&painter, pr, pc, 1.0, Color32::from_white_alpha(36));
        }
        fx::pill_glint(&painter, id.with("glint"), rect, pill_r, hovered);
        let cy = rect.center().y;
        match &pill.content {
            PillContent::Icon(icon, size) => paint_icon(&painter, *icon, rect.center(), *size, fg),
            PillContent::Text { lead, text: _ } => {
                let mut x = rect.left() + 1.0 + S2;
                match *lead {
                    Lead::None => {}
                    Lead::Dot => {
                        let c = pos2(x + 3.5, cy);
                        fx::glow_circle(&painter, c, 3.5, 6.0, fg);
                        painter.circle_filled(c, 3.5, fg);
                    }
                    Lead::Bars { n, on } => {
                        let edit = pal.tone(Tone::Edit);
                        for i in 0..n {
                            let bh = 4.0 + 8.0 * i as f32 / n.saturating_sub(1).max(1) as f32;
                            let bar = Rect::from_min_max(pos2(x + i as f32 * 5.0, cy + 6.0 - bh), pos2(x + i as f32 * 5.0 + 3.0, cy + 6.0));
                            let lit = i <= on;
                            if lit {
                                fx::box_shadows(&painter, bar, 1.0, &[fx::BoxShadow::new(0.0, 0.0, 6.0, 0.0, alpha(edit, 0.75))]);
                            }
                            painter.rect_filled(bar, 1.0, if lit { edit } else { pal.border_strong });
                        }
                    }
                    Lead::Icon(icon, size) => paint_icon(&painter, icon, pos2(x + size / 2.0, cy), size, fg),
                }
                x += lead.width();
                if let Some(g) = galley {
                    let clip = Rect::from_min_max(pos2(x, rect.top()), pos2(rect.right() - 1.0 - S2, rect.bottom()));
                    painter.with_clip_rect(clip.intersect(painter.clip_rect())).galley(pos2(x, cy - g.size().y / 2.0), g, fg);
                }
            }
        }
    });
}

/// Subtle notice below the composer bar: in landscape with a docked soft keyboard, inform the
/// user that a floating keyboard is preferred so the chat stays readable.
fn footer(ui: &mut Ui, pal: &Palette, full_w: f32, comp_w: f32, folded: bool, compact: bool, squeezed: bool) {
    ui.add_space(if compact { 2.0 } else { 3.0 });
    let landscape_docked_kb = crate::layout::is_landscape(ui.ctx()) && crate::platform::ime_bottom_px() > 0.0;
    if folded || (squeezed && !landscape_docked_kb) {
        return;
    }
    let footer_style = TextStyle::web(Family::Sans, Weight::W400, 10.5);
    let (footer_text, footer_col) = if landscape_docked_kb {
        ("Tip: a floating keyboard is preferred in landscape mode.", pal.info)
    } else if compact && footer_style.galley(ui, crate::tos::AI_CHAT_DISCLAIMER, pal.text_muted).size().x > comp_w {
        (crate::tos::AI_CHAT_DISCLAIMER_SHORT, pal.text_muted)
    } else {
        (crate::tos::AI_CHAT_DISCLAIMER, pal.text_muted)
    };
    let disc_g = footer_style.galley_wrapped(ui, footer_text, footer_col, comp_w);
    let (disc_r, _) = ui.allocate_exact_size(vec2(full_w, disc_g.size().y + 2.0), Sense::hover());
    ui.painter().galley(pos2(disc_r.center().x - disc_g.size().x / 2.0, disc_r.top()), disc_g, footer_col);
}

fn input_surface(ui: &Ui, pal: &Palette, area: Rect, focused: bool) -> Rect {
    // Nested in the composer's own corners.
    let r = if pal.corners.composer <= 8.0 { pal.corners.control } else { pal.corners.composer - 6.0 };
    fx::fill_rrect(ui.painter(), area, r, fx::Fill::Solid(pal.surface));
    if focused {
        fx::ring(ui.painter(), area, r, 1.0, |_| pal.agent_line);
    }
    area.shrink2(vec2(1.0 + S3, 1.0))
}

pub(crate) const TERMINAL_INPUT_HEIGHT: f32 = CONTROL_H + 2.0 * S2;

pub(crate) fn terminal_input_height(ctx: &egui::Context) -> f32 {
    if crate::layout::is_compact(ctx) {
        COMPACT_CONTROL_H + 2.0 * S1
    } else {
        TERMINAL_INPUT_HEIGHT
    }
}

/// The PTY text input uses the chat composer's glass, field and send affordance.
#[allow(clippy::too_many_arguments)]
pub(crate) fn terminal_input(
    ui: &mut Ui, pal: &Palette, rect: Rect, placeholder: &str, input: &mut String,
    connected: bool, show_native_fields: bool, id_prefix: &str, frost: Option<fx::Frost>,
    busy: bool, request_focus: bool, highlight: Option<crate::text_field::Highlight>,
    suggestions: &[crate::terminal::Suggestion],
) -> TerminalInput {
    let fx = Fx::of(ui.ctx());
    let tokens = fx::Tokens::from_palette(pal);
    let focused_id = ui.scope_id().with((id_prefix, "pty-input-focused"));
    let was_focused = ui.ctx().data(|d| d.get_temp::<bool>(focused_id).unwrap_or(false));
    let env = fx::Env { t: &tokens, frost, busy, launching: false, fx };
    fx::composer(ui.painter(), rect, &env, (was_focused && show_native_fields && connected).then_some(pal.agent_line));

    let pad = if rect.height() < 50.0 { S1 } else { S2 };
    let inner = rect.shrink(pad);
    let btn_h = inner.height().clamp(24.0, CONTROL_H);
    let send_rect = Rect::from_min_size(pos2(inner.right() - btn_h, inner.top()), Vec2::splat(btn_h));
    let text_rect = Rect::from_min_max(inner.min, pos2(send_rect.left() - pad, inner.bottom()));
    let mounted = show_native_fields && connected;
    let field_rect = input_surface(ui, pal, text_rect, was_focused && mounted);
    let mut submit = false;
    let mut focused = false;
    let opts = TextFieldOptions {
        hint: placeholder,
        request_focus,
        kind: FieldKind::Url,
        fixed_height: Some(field_rect.height()),
        font_size: crate::fonts::web_size(TEXT_SM),
        text_colour: pal.text,
        hint_colour: pal.text_muted,
        accent: pal.agent[1],
        highlight,
        ..Default::default()
    };
    if mounted {
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field_rect).layout(egui::Layout::left_to_right(egui::Align::Center)));
        let out = text_field(&mut child, (id_prefix, "pty-input"), input, &opts);
        submit = out.submitted;
        focused = out.focused;
    } else {
        crate::text_field::paint_hidden_field(ui, field_rect, input, &opts, connected);
    }
    // A press on a suggestion takes egui's focus before the click counts.
    focused |= was_focused && mounted && !suggestions.is_empty() && ui.input(|i| i.pointer.any_down() || i.pointer.any_released());
    ui.ctx().data_mut(|d| d.insert_temp(focused_id, focused));
    let send = send_button(ui, pal, send_rect, ui.scope_id().with((id_prefix, "pty-send")),
        "Send terminal input", false, connected);
    // The slash menu's place and look, over this composer.
    let open = mounted && focused && !suggestions.is_empty();
    let presence = fx::presence(ui.ctx(), ui.scope_id().with((id_prefix, "pty-suggestions")), open, Motion::Float);
    let mut picked = None;
    if open && presence.mounted {
        let items: Vec<MenuItem> = suggestions
            .iter()
            .map(|s| MenuItem { key: s.label.clone(), name: s.label.clone(), desc: s.kind.clone(), restricted: false, selected: false })
            .collect();
        let w = rect.width().min(MENU_MAX_W);
        let place = (rect.center().x - w / 2.0, w, rect.top() - S1);
        picked = menu(ui, pal, &env, presence, place, "pty-suggestions", &items, None, |_, _| {}).0;
    }
    TerminalInput { submit: (send.clicked() || submit) && connected, focused, picked }
}

pub(crate) struct TerminalInput {
    pub submit: bool,
    pub focused: bool,
    /// The suggestion that was chosen.
    pub picked: Option<usize>,
}

/// `.btn-primary.btn-icon.btn-send` (send, SendIcon 18) or `.btn-danger…` (stop, StopIcon 16):
/// a 44 px circle; `:active` scale(.96) over 180 ms, hover brightness(1.12), disabled .42.
pub(crate) fn send_button(ui: &mut Ui, pal: &Palette, rect: Rect, id: Id, label: &str, stop: bool, enabled: bool) -> egui::Response {
    round_button(ui, pal, rect, id, label, if stop { Icon::Stop } else { Icon::Send }, enabled)
}

/// [`send_button`] with another icon; `Icon::Stop` has the danger look.
fn round_button(ui: &mut Ui, pal: &Palette, rect: Rect, id: Id, label: &str, icon: Icon, enabled: bool) -> egui::Response {
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    let pressed = enabled && resp.is_pointer_button_down_on();
    let hovered = enabled && resp.hovered();
    let s = fx::tween(ui.ctx(), id.with("scale"), if pressed { 0.96 } else { 1.0 }, 0.18, Ease::STANDARD);
    let h = fx::tween(ui.ctx(), id.with("hover"), if hovered { 1.0 } else { 0.0 }, 0.18, Ease::STANDARD);
    let t = TSTransform::new(rect.center().to_vec2() * (1.0 - s), s);
    let r = pal.corners.pill(rect.height());
    ui.with_visual_transform(t, |ui| {
        let mut painter = ui.painter().clone();
        if !enabled {
            painter.multiply_opacity(DISABLED_OPACITY);
        }
        let compact = rect.height() < 38.0;
        if icon == Icon::Stop {
            let (d, e2) = (pal.danger, pal.tone_2(Tone::Edit));
            let lerp = crate::theme::lerp;
            let stops = [(0.0, lerp(alpha(d, 0.16), alpha(d, 0.26), h)), (1.0, lerp(alpha(e2, 0.12), alpha(e2, 0.20), h))];
            fx::fill_rrect(&painter, rect, r, fx::Fill::Linear(120.0, &stops));
            fx::ring(&painter, rect, r, 1.0, |_| alpha(d, 0.4));
            paint_icon(&painter, Icon::Stop, rect.center(), if compact { 14.0 } else { 16.0 }, d);
        } else {
            if enabled {
                fx::box_shadows(&painter, rect, r, &[fx::BoxShadow::new(0.0, 4.0, 16.0, 0.0, alpha(pal.agent[1], 0.35))]);
            }
            let bright = 1.0 + 0.12 * h;
            let (a, b) = (fx::filter_colour(pal.fill[0], 1.0, bright), fx::filter_colour(pal.fill[1], 1.0, bright));
            fx::fill_rrect(&painter, rect, r, fx::Fill::Linear(120.0, &[(0.0, a), (1.0, b)]));
            if enabled {
                fx::inset_highlight(&painter, rect, r, 1.0, Color32::from_white_alpha(51));
            }
            paint_icon(&painter, icon, rect.center(), if compact { 15.0 } else { 18.0 }, pal.on_fill);
        }
    });
    resp
}

/// `.btn-ghost.btn-icon` (the notice's 26 px close): transparent, hover `--surface-raised`.
pub(crate) fn ghost_icon_button(ui: &Ui, pal: &Palette, rect: Rect, icon: Icon, size: f32, resp: &egui::Response) {
    let h = fx::tween(ui.ctx(), resp.id.with("hover"), if resp.hovered() { 1.0 } else { 0.0 }, 0.18, Ease::STANDARD);
    if h > 0.0 {
        fx::fill_rrect(ui.painter(), rect, pal.corners.control, fx::Fill::Solid(pal.surface_raised.gamma_multiply(h)));
    }
    paint_icon(ui.painter(), icon, rect.center(), size, crate::theme::lerp(pal.text_secondary, pal.text, h));
}

fn build_raw_models(backend: Backend, unavailable: bool, available: &[ModelInfo], current_model: &str) -> Vec<ModelOption> {
    if unavailable {
        return Vec::new();
    }
    if !available.is_empty() {
        let mut list: Vec<ModelOption> = available
            .iter()
            .map(|m| {
                let id = if !m.id.is_empty() {
                    m.id.clone()
                } else if !m.name.is_empty() {
                    m.name.clone()
                } else {
                    "default".into()
                };
                let label = if m.name.is_empty() { id.clone() } else { m.name.clone() };
                let restricted = m.restricted || label.to_ascii_lowercase().contains("verified organizations only");
                ModelOption { id, label, desc: m.description.clone(), efforts: m.efforts.clone(), restricted }
            })
            .collect();
        let prefix = format!("{current_model}-");
        if !current_model.is_empty() && !list.iter().any(|m| m.id == current_model || m.id.starts_with(&prefix)) {
            list.push(ModelOption {
                id: current_model.to_owned(),
                label: current_model.to_owned(),
                desc: Some("custom".into()),
                efforts: Vec::new(),
                restricted: false,
            });
        }
        return list;
    }
    fallback_models_for(backend)
        .iter()
        .map(|m| {
            let desc = match (m.mode, m.via) {
                (Some(mode), Some(via)) => Some(format!("{mode} · {via}")),
                (Some(mode), None) => Some(mode.to_owned()),
                _ => Some(m.id.to_owned()),
            };
            let restricted = m.label.to_ascii_lowercase().contains("verified organizations only");
            ModelOption { id: m.id.to_owned(), label: m.label.to_owned(), desc, efforts: Vec::new(), restricted }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selecting_a_skill_inserts_its_invocation_and_restores_focus() {
        let mut composer = ComposerState { draft: "continue".into(), show_skills: true, ..Default::default() };
        composer.insert_skill(
            &crate::skills::Skill { name: "ship".into(), path: "/tmp/ship/SKILL.md".into(), ..Default::default() },
            Backend::Codex,
        );
        assert_eq!(composer.draft, "$ship continue");
        assert!(!composer.show_skills);
        assert!(composer.focus_draft);
    }

    #[test]
    fn switching_menus_finishes_the_exit_before_entering() {
        let ctx = egui::Context::default();
        let mut composer = ComposerState::default();
        let mut frame = |time, target| {
            let mut state = None;
            let input = egui::RawInput { time: Some(time), ..Default::default() };
            let mut output = ctx.run_pass(input, |ctx| state = composer.menu_presence(ctx, Some(target)));
            output.textures_delta.clear();
            state.unwrap()
        };
        let (menu, _) = frame(0.0, ComposerMenu::Slash);
        assert_eq!(menu, ComposerMenu::Slash);
        let (menu, presence) = frame(0.3, ComposerMenu::Models);
        assert_eq!(menu, ComposerMenu::Slash);
        assert!(presence.exiting);
        let (menu, presence) = frame(0.55, ComposerMenu::Models);
        assert_eq!(menu, ComposerMenu::Models);
        assert!(presence.animating && !presence.exiting);
    }

    #[test]
    fn carried_over_modes_never_widen_approvals() {
        assert_eq!(agent_mode(Backend::Kimi, "yolo").id, "yolo");
        assert_eq!(agent_mode(Backend::Kimi, "accept-edits").id, "manual");
        assert_eq!(agent_mode(Backend::Claude, "yolo").id, "manual");
    }

    #[test]
    fn default_models_are_up_to_date() {
        assert_eq!(default_model_for(Backend::Agy, None), "gemini-4-neon");
        assert_eq!(default_model_for(Backend::Kimi, None), "kimi-code/k3.2-flash");
        assert_eq!(default_model_for(Backend::Codex, None), "gpt-6.3-astra");
        assert_eq!(default_model_for(Backend::Claude, None), "claude-sonnet-5-6");
        let claude = fallback_models_for(Backend::Claude);
        for expected in [
            "claude-sonnet-5-6",
            "claude-opus-5-6",
            "claude-sonnet-5-5",
            "claude-opus-5-5",
            "claude-haiku-5-5",
            "claude-fable-5-2",
            "claude-mythos-5-2",
            "claude-fable-5-1",
            "claude-fable-5",
            "claude-opus-5",
            "claude-sonnet-5",
            "claude-opus-4-8",
            "claude-opus-4-7",
            "claude-opus-4-6",
            "claude-sonnet-4-6",
            "claude-haiku-4-5-20251001",
        ] {
            assert!(claude.iter().any(|m| m.id == expected), "missing Claude model {expected}");
        }
        for (model, count) in [("gpt-6.3-astra", 7), ("gpt-6.2-sol", 6), ("gpt-6-luna", 5), ("custom", 3)] {
            assert_eq!(ModelChoice::new(Backend::Codex, false, &[], model, "medium").efforts.len(), count);
        }
        let codex = fallback_models_for(Backend::Codex);
        for legacy in ["o4-mini", "o3", "gpt-5-codex"] {
            assert!(!codex.iter().any(|m| m.id == legacy), "legacy {legacy} should be removed");
        }
    }

    #[test]
    fn groups_effort_variants_and_picks_closest() {
        let raw = vec![
            ModelOption { id: "gemini-4-neon-high".into(), label: "Gemini Neon (High)".into(), desc: None, efforts: vec![], restricted: false },
            ModelOption { id: "gemini-4-neon-low".into(), label: "Gemini Neon (Low)".into(), desc: None, efforts: vec![], restricted: false },
            ModelOption { id: "gemini-4-neon-medium".into(), label: "Gemini Neon (Medium)".into(), desc: None, efforts: vec![], restricted: false },
            ModelOption { id: "claude-sonnet-5-5".into(), label: "Sonnet (latest)".into(), desc: None, efforts: vec![], restricted: false },
        ];
        let grouped = group_by_effort(&raw);
        assert_eq!(grouped.options.len(), 2);
        let g = grouped.groups.get("gemini-4-neon").expect("grouped");
        let order: Vec<_> = g.variants.iter().map(|(e, _)| e.as_str()).collect();
        assert_eq!(order, ["low", "medium", "high"]);
        assert_eq!(pick_variant(g, "high"), "gemini-4-neon-high");
        assert_eq!(pick_variant(g, "max"), "gemini-4-neon-medium", "falls back to medium");
    }

    #[test]
    fn agys_current_list_groups_like_its_own_picker() {
        let list = [
            ("gemini-4-neon-high", "Gemini Neon (High)"),
            ("gemini-4-neon-xhigh", "Gemini Neon (XHigh)"),
            ("gemini-helium-low", "Gemini Helium (Low)"),
            ("gemini-helium-medium", "Gemini Helium (Medium)"),
            ("gemini-helium-high", "Gemini Helium (High)"),
            ("gemini-helium-xhigh", "Gemini Helium (XHigh)"),
            ("gemini-pro-orchestrator-neon", "Orchestrator (Neon)"),
            ("gemini-pro-orchestrator", "Orchestrator (Carbon)"),
        ];
        let raw: Vec<_> = list
            .iter()
            .map(|(id, label)| ModelOption { id: (*id).into(), label: (*label).into(), desc: None, efforts: vec![], restricted: false })
            .collect();
        let grouped = group_by_effort(&raw);
        let rows: Vec<_> = grouped.options.iter().map(|o| (o.id.as_str(), o.label.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("gemini-4-neon", "Gemini Neon"),
                ("gemini-helium", "Gemini Helium"),
                ("gemini-pro-orchestrator-neon", "Orchestrator (Neon)"),
                ("gemini-pro-orchestrator", "Orchestrator (Carbon)"),
            ]
        );
        assert_eq!(pick_variant(&grouped.groups["gemini-helium"], "xhigh"), "gemini-helium-xhigh");
        assert_eq!(grouped.groups["gemini-helium"].variants.len(), 4);
    }

    #[test]
    fn slash_command_filtering_matches_name_and_description() {
        let mut c = ComposerState::default();
        assert!(c.filter_commands().is_empty());
        c.draft = "/re".into();
        let names: Vec<_> = c.filter_commands().into_iter().map(|x| x.name).collect();
        assert!(names.contains(&"/rename"));
        assert!(names.contains(&"/reconnect"));
        c.draft = "/shell".into();
        let names: Vec<_> = c.filter_commands().into_iter().map(|x| x.name).collect();
        assert!(names.contains(&"/shell"));
        assert!(names.contains(&"/run"), "matches description containing 'shell'");
    }

    #[cfg(not(target_os = "android"))]
    fn short_app(hash: &str, height: f32) -> egui_kittest::Harness<'static, crate::NaronApp> {
        let hash = format!("{hash}&effects=fast");
        let mut harness = egui_kittest::Harness::builder()
            .with_size(vec2(412.0, height))
            .with_accessibility_check(false)
            .allow_missing_glyphs()
            .build_eframe(move |cc| crate::NaronApp::with_demo(cc, crate::DemoOptions::from_hash(&hash).unwrap()));
        harness.run_steps(10);
        harness
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn codex_pickers_wait_for_a_choice() {
        use egui_kittest::kittest::Queryable;

        let mut app = short_app("state=empty&agent=codex", 915.0);
        let mode = app.state().composer.mode_pref.clone();
        app.get_by_label("Mode: suggest").click();
        app.run_steps(6);
        app.get_by_label("full-auto");
        assert_eq!(app.state().composer.mode_pref, mode);
        app.get_by_label("Effort: medium").click();
        app.run_steps(12);
        assert_eq!(app.state().composer.effort_pref, "medium");
        app.get_by_label("Persistent").click();
        app.run_steps(6);
        assert_eq!(app.state().composer.effort_pref, "persistent");
        assert!(!app.state().composer.has_popup());
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn scroll_to_luna_and_open_its_five_efforts() {
        use egui_kittest::kittest::Queryable;
        let mut app = short_app("state=empty&agent=codex", 915.0);
        app.get_by_label("Choose model").click();
        app.run_steps(8);
        app.event(egui::Event::PointerMoved(pos2(190.0, 610.0)));
        app.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -320.0),
            phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        app.run_steps(12);
        app.get_by_label("GPT-6 Luna").click();
        app.run_steps(8);
        assert_eq!(app.state().composer.model_pref(Backend::Codex), Some("gpt-6-luna"));
        app.get_by_label("Effort: medium").click();
        app.run_steps(8);
        for name in ["Low", "Medium", "High", "XHigh", "Max"] {
            app.get_by_label(name);
        }
        assert!(app.query_by_label("Ultra").is_none());
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn composer_folds_in_short_windows_and_opens_for_one_message() {
        use egui_kittest::kittest::Queryable;

        let mut app = short_app("state=populated", 400.0);
        let open_h = app.state().composer_only_height;
        app.get_by_label("Collapse composer").click();
        app.run_steps(5);
        assert!(app.state().settings.composer_collapsed);
        assert!(app.state().composer_only_height + 40.0 < open_h, "{} vs {open_h}", app.state().composer_only_height);
        assert!(app.query_by_label("Choose model").is_none());

        // Tapping the text opens it to write; sending folds it again
        app.get_by_label("Write a message").click();
        app.run_steps(5);
        assert!(app.state().composer.focused);
        app.event(egui::Event::Text("hi".into()));
        app.run_steps(3);
        assert_eq!(app.state().composer.draft, "hi");
        app.get_by_label("Choose model");
        app.get_by_label("Send prompt").click();
        app.run_steps(5);
        assert!(app.state().composer.draft.is_empty());
        app.get_by_label("Expand composer").click();
        app.run_steps(5);
        assert!(!app.state().settings.composer_collapsed);
        app.get_by_label("Choose model");
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn composer_ignores_the_fold_in_tall_windows() {
        use egui_kittest::kittest::Queryable;

        let mut app = short_app("state=populated", 915.0);
        app.state_mut().settings.composer_collapsed = true;
        app.run_steps(5);
        app.get_by_label("Choose model");
        assert!(app.query_by_label("Expand composer").is_none());
    }

    #[cfg(not(target_os = "android"))]
    #[test]
    fn approval_folds_an_unused_composer_in_a_short_window() {
        use egui_kittest::kittest::Queryable;

        let mut app = short_app("state=permission", 400.0);
        assert!(!app.state().settings.composer_collapsed, "the saved choice is untouched");
        app.get_by_label("Stop generation");
        app.get_by_label("Expand composer").click();
        app.run_steps(5);
        app.get_by_label("Choose model");
    }

    #[test]
    fn composer_uses_compact_inline_layout_in_landscape() {
        let pal = Palette::of(
            crate::settings::ThemeMode::Dark,
            crate::backdrop::Agent::Claude,
            &crate::settings::CustomPalette::default(),
        );
        let measure = |screen: Rect| {
            let ctx = egui::Context::default();
            crate::fonts::install(&ctx, crate::settings::FontMode::Default);
            let mut composer = ComposerState::default();
            let props = ComposerProps {
                disabled: false,
                disabled_reason: None,
                is_streaming: false,
                can_queue: false,
                can_attach: true,
                backend: Backend::Claude,
                agent_unavailable: false,
                session_mode: Some("auto"),
                session_effort: Some("medium"),
                session_model: Some("claude-sonnet-5-5"),
                available_models: &[],
                usage: None,
                limits: None,
                show_native_fields: false,
                collapsed: false,
                approval_waiting: false,
                dictation: None,
                can_listen: false,
                read_aloud: false,
                speaking: false,
                frost: None,
            };
            let mut height = 0.0;
            let mut term_h = 0.0;
            let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            let mut output = ctx.run_ui(input, |ui| {
                term_h = terminal_input_height(ui.ctx());
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                    let top = ui.cursor().top();
                    composer.show(ui, &pal, &props);
                    height = ui.cursor().top() - top;
                });
            });
            output.textures_delta.clear();
            (height, term_h)
        };

        let (portrait_h, portrait_term_h) = measure(Rect::from_min_size(pos2(0.0, 0.0), vec2(390.0, 844.0)));
        let (landscape_h, landscape_term_h) = measure(Rect::from_min_size(pos2(0.0, 0.0), vec2(844.0, 390.0)));
        assert!(
            landscape_h + 30.0 < portrait_h,
            "landscape composer ({landscape_h}pt) should save substantial vertical space over portrait ({portrait_h}pt)"
        );
        assert!(
            landscape_term_h < portrait_term_h,
            "landscape terminal input ({landscape_term_h}pt) should be shorter than portrait ({portrait_term_h}pt)"
        );
    }
}
