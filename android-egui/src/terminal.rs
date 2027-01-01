//! Native VT100 PTY surface for the Shell, Agent TUI and Terminal Editor tabs (PLAN Z2, Z4 U6):
//! a port of `web/src/components/TuiView.tsx` + its `styles.css` rules.
//!
//! Layout (`.tui-main`, column, gap 12; the caller insets the tab area by the web's 12 px
//! padding): `.tui-toolbar` (horizontal scroll, gap 8, no scrollbar: mode key, `Kbd`, the
//! `.tui-key key-*` shortcut keys, `Restart` pushed right by `.tui-key-right`), `.tui-window`
//! (radius 8, `#090b14` / light `#101326` / black-hole `#000`, 1 px `--border`, xterm host
//! padding 8, JetBrains Mono 13 px at line-height 1.25 = 21 px rows, `.tui-empty-hint`), and the
//! `.composer-wrap.tui-composer-wrap` input row (`.composer` glass + effects via
//! [`fx::composer`], `.composer-textarea` + round `.btn-send`) while direct keyboard mode is off.
//!
//! Native-only, kept: theme/agent-synced ANSI colours (blue/magenta/cyan slots follow the agent),
//! scrollback by drag/wheel with the "↑ N lines" badge (tap: back to the prompt), the exit/error notice with Restart, the
//! extra touch keys (←/→, Enter, Ctrl+L; editor Ctrl+F/Ctrl+Y/Ctrl+C/Ctrl+K), desktop keyboard
//! forwarding. `Kbd` = the web's direct keyboard mode: it hides the input bar and types straight
//! into the PTY (soft keyboard via egui's IME request on Android).
//!
//! Shared chrome used by `editor.rs` too: [`TuiKey`] (`.tui-key`), [`segmented`] (`.segmented`
//! in the toolbar), [`toolbar`] (`.tui-toolbar`), [`fx_tokens`].

mod complete;
mod highlight;
mod prompt;
pub(crate) mod shell_tabs;

use crate::editor::{EditorMode, mode_switch};
use crate::fx::selected_line::{paint_inactive_line, paint_selected_line};
pub(crate) use complete::Suggestion;
use prompt::*;

use crate::composer::terminal_input_height;
use crate::fonts::{self, Weight};
use crate::fx::{self, BoxShadow, Ease, Frost, Fx};
use crate::style::{Icon, Palette, paint_icon};
use crate::theme::{self, Gradient, Tone, fade, hex, mix};
use egui::text::{LayoutJob, TextWrapping};
use egui::{
    Align, Color32, FontId, Layout, Rect, Response, Sense, Stroke, StrokeKind, TextFormat, Ui,
    UiBuilder, pos2, vec2,
};
use naron_proto::{Backend, PtyClient, PtyEvent, PtyKind, PtySpec, Target};
use std::fmt::Write as _;
use std::sync::Arc;

const SCROLLBACK_LINES: usize = 1500;
/// xterm.js `fontSize: 13`.
const FONT_SIZE: f32 = 13.0;
/// xterm.js `lineHeight: 1.25` over the measured glyph height (17 px for JetBrains Mono 13):
/// `floor(17 * 1.25)` = 21 px rows, as the web renders them.
const LINE_HEIGHT: f32 = 1.25;

/// `.tui-main` gap (and padding, applied by the caller).
pub(crate) const GAP: f32 = 12.0;
/// `.tui-key` min-height.
pub(crate) const KEY_H: f32 = 30.0;
/// `.segmented` in the toolbar: 36 px buttons + 3 px padding + 1 px border.
pub(crate) const SEG_H: f32 = KEY_H;

// ------------------------------------------------------------------------------------------
// Keys
// ------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyGroup {
    Ctrl,
    Nav,
    Cmd,
}

impl KeyGroup {
    /// `.key-ctrl` / `.key-nav` / `.key-cmd` tones.
    fn look(self) -> KeyLook {
        KeyLook::Tone(match self {
            KeyGroup::Ctrl => Tone::Search,
            KeyGroup::Nav => Tone::Web,
            KeyGroup::Cmd => Tone::Read,
        })
    }
}

struct TouchKey {
    label: &'static str,
    seq: &'static str,
    title: &'static str,
    group: KeyGroup,
}

const fn key(
    label: &'static str,
    seq: &'static str,
    title: &'static str,
    group: KeyGroup,
) -> TouchKey {
    TouchKey {
        label,
        seq,
        title,
        group,
    }
}

/// `TOUCH_KEYS` (TuiView.tsx:33) + the native extras (←, →, Enter, Ctrl+L).
const AGENT_KEYS: &[TouchKey] = &[
    key("Ctrl+K", "\x0b", "Approve tool execution", KeyGroup::Ctrl),
    key("Ctrl+C", "\x03", "Interrupt current action", KeyGroup::Ctrl),
    key("Esc", "\x1b", "Escape", KeyGroup::Nav),
    key("Tab", "\t", "Autocomplete / switch focus", KeyGroup::Nav),
    key("↑", "\x1b[A", "Previous line or history", KeyGroup::Nav),
    key("↓", "\x1b[B", "Next line or history", KeyGroup::Nav),
    key("←", "\x1b[D", "Left", KeyGroup::Nav),
    key("→", "\x1b[C", "Right", KeyGroup::Nav),
    key("/model", "/model\r", "Switch model", KeyGroup::Cmd),
    key("/usage", "/usage\r", "Show usage limits", KeyGroup::Cmd),
    key("Enter", "\r", "Enter", KeyGroup::Nav),
    key("Ctrl+L", "\x0c", "Clear screen", KeyGroup::Cmd),
];

/// Essential shortcuts for terminal editors; visual and terminal modes have their own controls.
const EDITOR_KEYS: &[TouchKey] = &[
    key("Save", "\x13", "Save (micro)", KeyGroup::Cmd),
    key("Quit", "\x11", "Quit (micro)", KeyGroup::Ctrl),
    key("Undo", "\x1a", "Undo (micro)", KeyGroup::Cmd),
    key("Redo", "\x19", "Redo (micro)", KeyGroup::Cmd),
    key("Find", "\x06", "Find (micro)", KeyGroup::Cmd),
    key("Esc", "\x1b", "Escape (vim/micro)", KeyGroup::Nav),
    key("↑", "\x1b[A", "Up", KeyGroup::Nav),
    key("↓", "\x1b[B", "Down", KeyGroup::Nav),
    key("←", "\x1b[D", "Left", KeyGroup::Nav),
    key("→", "\x1b[C", "Right", KeyGroup::Nav),
];

/// `SHELL_KEYS` (TuiView.tsx:57) + the native Enter.
const SHELL_KEYS: &[TouchKey] = &[
    key("Ctrl+C", "\x03", "Interrupt", KeyGroup::Ctrl),
    key("Tab", "\t", "Complete", KeyGroup::Nav),
    key("Esc", "\x1b", "Escape", KeyGroup::Nav),
    key("↑", "\x1b[A", "Previous command", KeyGroup::Nav),
    key("↓", "\x1b[B", "Next command", KeyGroup::Nav),
    key("←", "\x1b[D", "Left", KeyGroup::Nav),
    key("→", "\x1b[C", "Right", KeyGroup::Nav),
    key("Enter", "\r", "Enter", KeyGroup::Nav),
];

// ------------------------------------------------------------------------------------------
// Shared chrome: `.tui-key`, `.segmented`, `.tui-toolbar`
// ------------------------------------------------------------------------------------------

/// `filter: brightness(b)` on every stop.
pub(crate) fn brighten(g: &Gradient, b: f32) -> Gradient {
    if (b - 1.0).abs() < 1e-3 {
        return *g;
    }
    let stops: Vec<(f32, Color32)> = g
        .stops()
        .iter()
        .map(|s| (s.pos, fx::filter_colour(s.color, 1.0, b)))
        .collect();
    Gradient::new(g.angle, &stops)
}

/// The `.tui-key` variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyLook {
    /// `.key-agent`: `--fill-grad`, `--on-fill`, glow + inset highlight.
    Agent,
    /// A `--tone` tint (`.key-ctrl` search, `.key-nav` web, `.key-cmd` read, `.key-restart` /
    /// `.tui-editor-badge` edit, plain `.tui-key` other).
    Tone(Tone),
}

/// One `.tui-key` (pill, 30 px, sans 12/600, padding 0 12, icon gap 4).
pub(crate) struct TuiKey<'a> {
    label: &'a str,
    icon: Option<(Icon, f32)>,
    look: KeyLook,
    filename_color: Option<Color32>,
    enabled: bool,
    clickable: bool,
    max_width: f32,
}

impl<'a> TuiKey<'a> {
    pub(crate) fn new(label: &'a str, look: KeyLook) -> Self {
        Self {
            label,
            icon: None,
            look,
            filename_color: None,
            enabled: true,
            clickable: true,
            max_width: f32::INFINITY,
        }
    }
    pub(crate) fn icon(mut self, icon: Icon, size: f32) -> Self {
        self.icon = Some((icon, size));
        self
    }
    /// `disabled`: opacity .42, no hover, no shadow.
    pub(crate) fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    /// A `<span class="tui-key">` (looks like a key, takes no clicks).
    pub(crate) fn static_label(mut self) -> Self {
        self.clickable = false;
        self
    }
    /// `max-width` with `text-overflow: ellipsis` (`.tui-editor-badge`: 190).
    pub(crate) fn max_width(mut self, w: f32) -> Self {
        self.max_width = w;
        self
    }

    pub(crate) fn filename_color(mut self, color: Option<Color32>) -> Self {
        self.filename_color = color;
        self
    }

    fn lead(&self) -> f32 {
        self.icon.map_or(0.0, |(_, s)| s + 4.0)
    }

    fn job(&self, colour: Color32, max_text: f32) -> LayoutJob {
        let mut job = LayoutJob::single_section(
            self.label.to_owned(),
            TextFormat {
                font_id: fonts::sans(Weight::W600, theme::TEXT_XS),
                color: colour,
                ..Default::default()
            },
        );
        job.wrap = TextWrapping::truncate_at_width(max_text);
        job
    }

    /// The key's width (padding 12 + icon + text, capped at `max_width`).
    pub(crate) fn width(&self, ui: &Ui) -> f32 {
        let g = ui.fonts_mut(|f| f.layout_job(self.job(Color32::WHITE, f32::INFINITY)));
        (24.0 + self.lead() + g.size().x).min(self.max_width).ceil()
    }

    pub(crate) fn show(self, ui: &mut Ui, pal: &Palette) -> Response {
        let w = self.width(ui);
        let sense = if self.enabled && self.clickable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, resp) = ui.allocate_exact_size(vec2(w, KEY_H), sense);
        let role = if self.clickable {
            egui::Role::Button
        } else {
            egui::Role::Label
        };
        resp.widget_info(|| egui::WidgetInfo::labeled(role, self.enabled, self.label));
        if !ui.is_rect_visible(rect) {
            return resp;
        }
        let interactive = self.enabled && self.clickable;
        let ctx = ui.ctx().clone();
        let hover = fx::tween(
            &ctx,
            resp.id.with("hover"),
            if interactive && resp.hovered() {
                1.0
            } else {
                0.0
            },
            theme::EASE_SECS,
            Ease::STANDARD,
        );
        let pressed = interactive && resp.is_pointer_button_down_on();
        let press = fx::tween(
            &ctx,
            resp.id.with("press"),
            if pressed { 1.0 } else { 0.0 },
            theme::EASE_SECS,
            Ease::STANDARD,
        );
        // `:active { transform: scale(0.96) }`
        let r = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.04 * press));
        let radius = (theme::RADIUS_PILL).min(r.height() / 2.0);
        let o = if self.enabled { 1.0 } else { 0.42 };
        let painter = ui.painter();
        let fg = match self.look {
            KeyLook::Agent => {
                if self.enabled {
                    fx::box_shadows(
                        painter,
                        r,
                        radius,
                        &[BoxShadow::new(
                            0.0,
                            4.0,
                            14.0,
                            0.0,
                            fade(pal.agent[1], 0.30),
                        )],
                    );
                }
                let fill = brighten(&pal.fill_grad, 1.0 + 0.12 * hover).gamma_multiply(o);
                theme::gradient_rect(painter, r, radius, &fill);
                if self.enabled {
                    let (pr, pc) = fx::padding_box(r, radius, 1.0);
                    fx::inset_highlight(painter, pr, pc, 1.0, Color32::from_white_alpha(51));
                }
                pal.on_fill
            }
            KeyLook::Tone(t) => {
                let (tone, tone2) = match self.filename_color {
                    Some(c) => (c, c),
                    None => (pal.tone(t), pal.tone_2(t)),
                };
                theme::gradient_rect(painter, r, radius, &pal.glass_grad.gamma_multiply(o));
                let tint = Gradient::new(
                    135.0,
                    &[
                        (0.0, fade(tone, 0.16 + 0.10 * hover)),
                        (1.0, fade(tone2, 0.12 + 0.08 * hover)),
                    ],
                );
                theme::gradient_rect(painter, r, radius, &tint.gamma_multiply(o));
                painter.rect_stroke(
                    r,
                    radius,
                    Stroke::new(1.0, mix(tone, 0.34, pal.border).gamma_multiply(o)),
                    StrokeKind::Inside,
                );
                mix(tone, 0.70, pal.text)
            }
        };
        let fg = self.filename_color.unwrap_or(fg).gamma_multiply(o);
        let max_text = (w - 24.0 - self.lead()).max(8.0);
        let g = ui.fonts_mut(|f| f.layout_job(self.job(fg, max_text)));
        let content = self.lead() + g.size().x;
        let mut x = r.center().x - content / 2.0;
        if let Some((icon, size)) = self.icon {
            paint_icon(painter, icon, pos2(x + size / 2.0, r.center().y), size, fg);
            x += size + 4.0;
        }
        painter.galley(pos2(x, r.center().y - g.size().y / 2.0), g, fg);
        resp
    }
}

/// Compact `.segmented` (in `.tui-toolbar`): pill track (120deg `--surface-raised` -> agent-2 10 %
/// over `--surface`, 1 px `--border`, padding 3, gap 2) with content-sized `.seg-btn`s (sans
/// 11/600 `--text-muted`, hover `--text`); `.seg-active` = `--fill-grad`, `--on-fill`,
/// `0 2px 10px` agent-2 35 %. Returns the clicked index (other than `active`).
pub(crate) fn segmented(
    ui: &mut Ui,
    pal: &Palette,
    labels: &[&str],
    active: usize,
) -> Option<usize> {
    let font = fonts::sans(Weight::W600, 11.0);
    let galleys: Vec<Arc<egui::Galley>> = labels
        .iter()
        .map(|l| ui.fonts_mut(|f| f.layout_no_wrap((*l).to_owned(), font.clone(), Color32::PLACEHOLDER)))
        .collect();
    let widths: Vec<f32> = galleys
        .iter()
        .map(|g| (g.size().x.ceil() + 12.0).max(32.0))
        .collect();
    let gap = 2.0;
    let pad = 3.0;
    let total_w =
        2.0 * pad + widths.iter().sum::<f32>() + (labels.len().saturating_sub(1) as f32) * gap;
    let size = vec2(total_w, SEG_H);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let painter = ui.painter().clone();
    let radius = theme::RADIUS_PILL;
    let track = Gradient::new(
        120.0,
        &[
            (0.0, pal.surface_raised),
            (1.0, mix(pal.agent[1], 0.10, pal.surface)),
        ],
    );
    theme::gradient_rect(&painter, rect, radius, &track);
    painter.rect_stroke(
        rect,
        radius,
        Stroke::new(1.0, pal.border),
        StrokeKind::Inside,
    );
    let mut clicked = None;
    let mut x = rect.left() + pad;
    for (i, (g, btn_w)) in galleys.into_iter().zip(widths).enumerate() {
        let b = Rect::from_min_size(pos2(x, rect.top() + pad), vec2(btn_w, SEG_H - 2.0 * pad));
        x += btn_w + gap;
        let resp = ui.interact(b, ui.scope_id().with(("seg", labels[i])), Sense::click());
        resp.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Tab, true, i == active, labels[i])
        });
        let fg = if i == active {
            fx::box_shadows(
                &painter,
                b,
                radius,
                &[BoxShadow::new(
                    0.0,
                    2.0,
                    10.0,
                    0.0,
                    fade(pal.agent[1], 0.35),
                )],
            );
            theme::gradient_rect(&painter, b, radius, &pal.fill_grad);
            pal.on_fill
        } else {
            let h = fx::tween(
                ui.ctx(),
                resp.id.with("hover"),
                if resp.hovered() { 1.0 } else { 0.0 },
                theme::EASE_SECS,
                Ease::STANDARD,
            );
            theme::lerp(pal.text_muted, pal.text, h)
        };
        painter.galley(b.center() - g.size() / 2.0, g, fg);
        if resp.clicked() && i != active {
            clicked = Some(i);
        }
    }
    clicked
}

/// Vertical gap between `.tui-toolbar` and the bordered work surface (tighter when compact).
pub(crate) fn toolbar_gap(ctx: &egui::Context) -> f32 {
    if crate::layout::is_compact(ctx) { 6.0 } else { GAP }
}

/// `.tui-toolbar`: when compact (landscape or a short window), a single `height`-tall row that scrolls sideways (no scrollbar),
/// with `right` (`right_w` wide) pushed to the right when everything fits. Otherwise it wraps
/// quick shortcut pills onto multiple lines so they are all reachable without sideways scrolling.
pub(crate) fn toolbar<R>(
    ui: &mut Ui,
    id: &str,
    height: f32,
    right_w: f32,
    left: impl FnOnce(&mut Ui),
    right: impl FnOnce(&mut Ui) -> R,
) -> R {
    let vw = ui.available_width();
    if crate::layout::is_compact(ui.ctx()) {
        let (outer, _) = ui.allocate_exact_size(vec2(vw, height), Sense::hover());
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(outer)
                .layout(Layout::left_to_right(Align::Center)),
        );
        egui::ScrollArea::horizontal()
            .id_salt((id, "tui-toolbar"))
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut child, |ui| {
                ui.set_min_height(height);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
                    let x0 = ui.cursor().min.x;
                    left(ui);
                    let used = ui.cursor().min.x - x0;
                    let pad = vw - used - right_w;
                    if pad > 0.0 {
                        ui.add_space(pad);
                    }
                    right(ui)
                })
                .inner
            })
            .inner
    } else {
        ui.scope(|ui| {
            ui.set_width(vw);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                left(ui);
                if right_w <= 0.0 {
                    return right(ui);
                }
                // The right-hand group stays whole and flush right: after the last keys when it
                // fits there, else on a line of its own.
                if ui.available_size_before_wrap().x < right_w {
                    ui.end_row();
                }
                let rest = ui.available_size_before_wrap().x;
                ui.allocate_ui_with_layout(vec2(rest, height), Layout::left_to_right(Align::Center), |ui| {
                    ui.add_space((rest - right_w - ui.spacing().item_spacing.x).max(0.0));
                    right(ui)
                })
                .inner
            })
            .inner
        })
        .inner
    }
}

/// `.tui-empty-hint` text colour.
pub(crate) const HINT: Color32 = Color32::from_rgba_premultiplied(156, 176, 164, 184);

/// `.tui-empty-hint`: centred mono 12 / line-height 1.6, padding 24, `pre-line`.
pub(crate) fn empty_hint(ui: &Ui, rect: Rect, text: &str) {
    let style =
        fonts::TextStyle::new(fonts::Family::Mono, Weight::W400, theme::TEXT_XS).line_height(1.6);
    let mut job = style.job(text, HINT, (rect.width() - 48.0).max(40.0));
    job.halign = Align::Center;
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let pos = pos2(rect.center().x, rect.center().y - g.size().y / 2.0);
    ui.painter().with_clip_rect(rect).galley(pos, g, HINT);
}

// ------------------------------------------------------------------------------------------
// Session
// ------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalStatus {
    Idle,
    Connecting,
    Connected,
    Exited(Option<i32>),
    Error(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BindKey {
    origin: u64,
    kind: PtyKind,
    backend: Backend,
    cwd: String,
    bash: bool,
}

/// A tap on the toolbar's text-size keys.
enum Zoom {
    By(f32),
    Reset,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalAction {
    SwitchShellView,
    /// The editor mode control picked another editor.
    SwitchEditor(EditorMode),
    CloseEditor,
    CloseNews,
    /// The editor badge: "Tap to change preferred terminal editor in Settings".
    OpenEditorSettings,
}

pub struct TerminalSession {
    parser: vt100::Parser<TerminalEvents>,
    client: Option<PtyClient>,
    bound: Option<BindKey>,
    status: TerminalStatus,
    cols: u16,
    rows: u16,
    scroll_pixels: f32,
    meta_editor: String,
    input: String,
    completion: complete::Completion,
    /// A task's command, for when the shell is ready.
    queued: Option<String>,
    last_output: Option<std::time::Instant>,
    /// The composer below the terminal has the keyboard.
    input_focused: bool,
    ctrl_next: bool,
    focus_input: bool,
    /// Shell tabs: ask the host for bash instead of its default shell; set by the caller.
    pub(crate) bash: bool,
    /// The web's `keyboardOn` (direct keyboard mode): input bar hidden, keys go to the PTY.
    pub direct_kbd: bool,
    /// Output arrived since the last (re)connect (`hasOutput`: hides the empty hint).
    has_output: bool,
    /// The editor preference (`settings.editor_pref`) for the badge when the PTY hasn't named
    /// its editor yet.
    pub(crate) editor_pref: String,
    /// Backdrop blur source for the input bar's glass (`Backdrop::frost`); set by the caller.
    pub(crate) frost: Option<Frost>,
    /// Terminal font size in points (default 13.0, zoomable 8.0..=24.0).
    font_size: f32,
    /// demo: fed from `demo.rs`, never connects
    demo: bool,
}

#[derive(Default)]
struct TerminalEvents {
    running: bool,
    /// The shell reports its prompt, so `running` can be trusted.
    prompt_seen: bool,
    reply_colors: Option<(Color32, Color32)>,
    replies: String,
    /// File the shell's `naron-edit` (or `orbit-edit`, `acrux-edit`, `meissa-edit`) asked to open.
    open_file: Option<String>,
    /// Current working directory reported by the shell via OSC 7 (`file://host/path`).
    cwd: Option<String>,
}

fn parse_osc7(bytes: &[u8]) -> Option<String> {
    let rest = bytes.strip_prefix(b"file://").or_else(|| {
        (bytes.len() >= 7 && bytes[..7].eq_ignore_ascii_case(b"file://")).then(|| &bytes[7..])
    })?;
    let slash = rest.iter().position(|&b| b == b'/')?;
    let raw = &rest[slash..];
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%'
            && i + 2 < raw.len()
            && let (Some(hi), Some(lo)) = (hex_val(raw[i + 1]), hex_val(raw[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(raw[i]);
        i += 1;
    }
    let mut path = String::from_utf8(out).ok()?;
    if path.len() >= 3
        && path.as_bytes()[0] == b'/'
        && path.as_bytes()[1].is_ascii_alphabetic()
        && path.as_bytes()[2] == b':'
    {
        path.remove(0);
    }
    if path.is_empty() || path.chars().any(char::is_control) {
        return None;
    }
    Some(path)
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

impl vt100::Callbacks for TerminalEvents {
    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        match params {
            [b"7", uri @ ..] => {
                if let Some(path) = parse_osc7(&uri.join(&b';')) {
                    self.cwd = Some(path);
                }
            }
            [b"133", b"C", ..] => self.running = true,
            [b"133", b"A" | b"D", ..] => (self.running, self.prompt_seen) = (false, true),
            // The parser splits at `;`, which file names may contain.
            [b"7777", b"naron-edit" | b"orbit-edit" | b"acrux-edit" | b"meissa-edit", path @ ..] => {
                self.open_file = String::from_utf8(path.join(&b';')).ok()
            }
            [number @ (b"10" | b"11"), b"?"] => {
                if let Some((bg, fg)) = self.reply_colors {
                    let (number, color) = if *number == b"10" { (10, fg) } else { (11, bg) };
                    let _ = write!(
                        self.replies,
                        "\x1b]{number};rgb:{:04x}/{:04x}/{:04x}\x07",
                        u16::from(color.r()) * 257,
                        u16::from(color.g()) * 257,
                        u16::from(color.b()) * 257
                    );
                }
            }
            _ => {}
        }
    }

    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        first: Option<u8>,
        second: Option<u8>,
        params: &[&[u16]],
        ch: char,
    ) {
        if self.reply_colors.is_some()
            && first.is_none()
            && second.is_none()
            && ch == 'n'
            && params == [&[6][..]]
        {
            let (row, col) = screen.cursor_position();
            let _ = write!(
                self.replies,
                "\x1b[{};{}R",
                row + 1,
                (col + 1).min(screen.size().1)
            );
        }
    }
}

impl Default for TerminalSession {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalSession {
    /// The composer's text, and the command waiting for the shell to start.
    #[cfg(test)]
    pub(crate) fn typed(&self) -> (&str, Option<&str>) {
        (&self.input, self.queued.as_deref())
    }

    pub fn new() -> Self {
        Self {
            parser: vt100::Parser::new_with_callbacks(
                28,
                80,
                SCROLLBACK_LINES,
                TerminalEvents::default(),
            ),
            client: None,
            bound: None,
            status: TerminalStatus::Idle,
            cols: 80,
            rows: 28,
            scroll_pixels: 0.0,
            meta_editor: String::new(),
            input: String::new(),
            completion: complete::Completion::default(),
            input_focused: false,
            queued: None,
            last_output: None,
            ctrl_next: false,
            focus_input: false,
            bash: false,
            direct_kbd: false,
            has_output: false,
            editor_pref: String::new(),
            frost: None, // Activate, make it the same with file man and editor but make the contrast good
            font_size: FONT_SIZE,
            demo: false,
        }
    }

    /// Adjust terminal font size by `delta` points, clamped to `8.0..=24.0`.
    pub fn zoom_by(&mut self, delta: f32) {
        self.font_size = (self.font_size + delta).clamp(8.0, 24.0);
    }

    /// Reset terminal font size to the default `13.0` pt.
    pub fn reset_zoom(&mut self) {
        self.font_size = FONT_SIZE;
    }

    pub fn disconnect(&mut self) {
        self.client = None;
        self.bound = None;
        self.status = TerminalStatus::Idle;
    }

    /// The editor the PTY reported (`pty:meta`), else the preference, else "editor".
    pub(crate) fn editor_name(&self) -> &str {
        if !self.meta_editor.is_empty() {
            &self.meta_editor
        } else if !self.editor_pref.trim().is_empty() && self.editor_pref.trim() != "auto" {
            self.editor_pref.trim()
        } else {
            ""
        }
    }

    /// Ensures a live PTY session for this `(origin, kind, backend, cwd)` when bridge is connected.
    pub fn ensure(
        &mut self,
        origin: u64,
        target: &Target,
        kind: PtyKind,
        backend: Backend,
        cwd: &str,
        ctx: &egui::Context,
    ) {
        if self.demo {
            return; // demo
        }
        let key = bind_key(origin, &kind, backend, cwd, self.bash);
        if self.bound.as_ref() != Some(&key) {
            self.connect_internal(key, target.clone(), kind, backend, cwd, false, ctx);
        }
    }

    pub fn restart(
        &mut self,
        origin: u64,
        target: &Target,
        kind: PtyKind,
        backend: Backend,
        cwd: &str,
        ctx: &egui::Context,
    ) {
        if self.demo {
            return; // demo
        }
        let key = bind_key(origin, &kind, backend, cwd, self.bash);
        self.connect_internal(key, target.clone(), kind, backend, cwd, true, ctx);
    }

    #[allow(clippy::too_many_arguments)]
    fn connect_internal(
        &mut self,
        key: BindKey,
        target: Target,
        kind: PtyKind,
        backend: Backend,
        cwd: &str,
        fresh: bool,
        ctx: &egui::Context,
    ) {
        self.client = None;
        self.parser = vt100::Parser::new_with_callbacks(
            self.rows,
            self.cols,
            SCROLLBACK_LINES,
            TerminalEvents::default(),
        );
        self.scroll_pixels = 0.0;
        self.meta_editor.clear();
        self.has_output = false;
        self.status = TerminalStatus::Connecting;
        let spec = PtySpec {
            target,
            cols: self.cols,
            rows: self.rows,
            backend,
            kind,
            cwd: (!cwd.is_empty()).then(|| cwd.to_owned()),
            fresh,
            bash: self.bash,
        };
        let wake = ctx.clone();
        self.client = Some(PtyClient::connect(spec, move || wake.request_repaint()));
        self.bound = Some(key);
    }

    /// demo: shows `bytes` as the session output, status Connected.
    pub(crate) fn demo_feed(&mut self, bytes: &[u8]) {
        self.demo = true;
        self.status = TerminalStatus::Connected;
        self.has_output |= !bytes.is_empty();
        self.parser.process(bytes);
    }

    /// demo: a command being typed, with completions for its last word.
    pub(crate) fn demo_suggestions(&mut self) {
        let line = "RUST_LOG=debug cargo test --lib 'a b' | tee $HOME/lo";
        self.input = line.into();
        self.focus_input = true;
        self.completion.demo(line, line.len() - 2, &[("logs/", "folder"), ("login.txt", "file"), ("local.toml", "file")]);
    }

    pub(crate) fn poll(&mut self, pal: &Palette) {
        let Some(client) = &self.client else { return };
        let events = client.poll();
        for ev in events {
            match ev {
                PtyEvent::Connected => {
                    self.status = TerminalStatus::Connected;
                }
                PtyEvent::Meta { editor, .. } => {
                    if !editor.is_empty() {
                        self.meta_editor = editor;
                    }
                }
                PtyEvent::Output { bytes, replay } => {
                    self.has_output |= !bytes.is_empty();
                    self.last_output = Some(std::time::Instant::now());
                    self.parser.callbacks_mut().reply_colors =
                        (!replay).then(|| theme::work_area_colors(pal));
                    self.parser.process(&bytes);
                    // Replayed history must not reopen files.
                    if replay {
                        self.parser.callbacks_mut().open_file = None;
                    }
                    let replies = std::mem::take(&mut self.parser.callbacks_mut().replies);
                    client.send_input(&replies);
                }
                PtyEvent::Exit { code } => {
                    self.status = TerminalStatus::Exited(code);
                    let msg = format!("\r\n[Process exited with code {}]\r\n", code.unwrap_or(0));
                    self.parser.process(msg.as_bytes());
                }
                PtyEvent::Closed { error } => {
                    if !matches!(self.status, TerminalStatus::Exited(_)) {
                        self.status = match error {
                            Some(e) if !e.is_empty() => TerminalStatus::Error(e),
                            _ => TerminalStatus::Exited(None),
                        };
                    }
                }
            }
        }
    }

    /// The shell waits for a command.
    fn at_prompt(&self) -> bool {
        matches!(self.status, TerminalStatus::Connected) && self.parser.callbacks().prompt_seen && !self.parser.callbacks().running
    }

    /// Sends the task's command once the shell has started and stopped printing.
    fn start_queued(&mut self, ctx: &egui::Context) {
        const QUIET: std::time::Duration = std::time::Duration::from_millis(250);
        if self.queued.is_none() || !self.has_output || !matches!(self.status, TerminalStatus::Connected) {
            return;
        }
        let quiet = self.last_output.map_or(QUIET, |at| at.elapsed());
        if quiet < QUIET {
            ctx.request_repaint_after(QUIET - quiet);
        } else if let Some(command) = self.queued.take() {
            self.send(&format!("{command}\r"));
        }
    }

    pub(crate) fn close_suggestions(&mut self) {
        self.completion.close();
    }

    pub(crate) fn take_open_file(&mut self) -> Option<String> {
        self.parser.callbacks_mut().open_file.take()
    }

    /// The latest working directory reported by the shell via OSC 7, if any.
    pub(crate) fn reported_cwd(&self) -> Option<&str> {
        self.parser.callbacks().cwd.as_deref()
    }

    pub fn send(&mut self, data: &str) {
        self.parser.screen_mut().set_scrollback(0);
        self.scroll_pixels = 0.0;
        if let Some(c) = &self.client {
            c.send_input(data);
        }
    }

    fn update_size(&mut self, cols: u16, rows: u16) {
        // Keep short windows (such as when the keyboard is visible) in sync with the PTY.
        let cols = cols.clamp(20, 240);
        let rows = rows.clamp(2, 120);
        if cols != self.cols || rows != self.rows {
            let screen = self.parser.screen();
            let (row, col) = screen.cursor_position();
            if row >= rows && !screen.alternate_screen() {
                // Move the excess lines into scrollback before vt100 truncates the grid.
                // Use a separate parser for these controls to leave partial PTY sequences intact.
                let mut resize = vt100::Parser::default();
                std::mem::swap(self.parser.screen_mut(), resize.screen_mut());
                resize.process(
                    format!(
                        "\x1b[r\x1b[{}S\x1b[{rows};{}H",
                        row + 1 - rows,
                        (col + 1).min(self.cols)
                    )
                    .as_bytes(),
                );
                std::mem::swap(self.parser.screen_mut(), resize.screen_mut());
            }
            self.cols = cols;
            self.rows = rows;
            self.parser.screen_mut().set_size(rows, cols);
            if let Some(c) = &self.client {
                c.resize(cols, rows);
            }
        }
    }

    /// The whole tab (toolbar, terminal window, input bar). Returns the toolbar action and
    /// whether Restart (`fresh=1`) was asked for.
    #[allow(clippy::too_many_arguments)]
    pub fn show(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        kind: &PtyKind,
        backend: Backend,
        connected: bool,
        show_native_fields: bool,
        id_prefix: &str,
        extra_tools: impl FnOnce(&mut Ui),
    ) -> (Option<TerminalAction>, bool) {
        self.poll(pal);
        let mut action: Option<TerminalAction> = None;
        let area = ui.available_rect_before_wrap();
        ui.allocate_rect(area, Sense::hover());
        let window_id = ui.scope_id().with((id_prefix, "tui-window"));
        let is_editor = matches!(kind, PtyKind::Editor { .. });
        let is_shell = kind.is_shell();

        // 1. `.tui-toolbar` (single scrolled row when compact, else wrapped)
        let tb_h = if is_editor { SEG_H } else { KEY_H };
        let tb_bounds = Rect::from_min_max(area.min, pos2(area.right(), area.bottom()));
        let mut tb = ui.new_child(
            UiBuilder::new()
                .max_rect(tb_bounds)
                .id_salt((id_prefix, "toolbar")),
        );
        let restart_key = TuiKey::new("Restart", KeyLook::Tone(Tone::Edit));
        let zoom_out = TuiKey::new("A−", KeyLook::Tone(Tone::Read));
        let zoom_in = TuiKey::new("A+", KeyLook::Tone(Tone::Read));
        let pct = format!("{}%", ((self.font_size / FONT_SIZE) * 100.0).round() as i32);
        let zoom_reset = ((self.font_size - FONT_SIZE).abs() > 0.25).then(|| TuiKey::new(&pct, KeyLook::Agent));
        let spacing = if crate::layout::is_compact(tb.ctx()) { 8.0 } else { 6.0 };
        let right_w = [Some(&zoom_out), zoom_reset.as_ref(), Some(&zoom_in), Some(&restart_key)]
            .into_iter()
            .flatten()
            .map(|key| key.width(&tb) + spacing)
            .sum::<f32>()
            - spacing;
        let keys = if is_editor {
            EDITOR_KEYS
        } else if is_shell {
            SHELL_KEYS
        } else {
            AGENT_KEYS
        };
        let (zoomed, restart_clicked) = toolbar(
            &mut tb,
            id_prefix,
            tb_h,
            right_w,
            |ui| {
                match kind {
                    PtyKind::Shell | PtyKind::ExtraShell { .. } => {
                        let supports_tui = backend != Backend::Local;
                        let hint = if supports_tui {
                            "Switch to the selected agent's terminal UI"
                        } else {
                            "Local has no terminal UI"
                        };
                        if TuiKey::new("Shell", KeyLook::Agent)
                            .enabled(supports_tui)
                            .show(ui, pal)
                            .on_hover_text(hint)
                            .clicked()
                        {
                            action = Some(TerminalAction::SwitchShellView);
                        }
                    }
                    PtyKind::Editor { file, .. } => {
                        if TuiKey::new("Close", KeyLook::Agent)
                            .icon(Icon::Close, 13.0)
                            .show(ui, pal)
                            .on_hover_text("Close the file")
                            .clicked()
                        {
                            action = Some(TerminalAction::CloseEditor);
                        }
                        if let Some(mode) = mode_switch(
                            ui,
                            pal,
                            EditorMode::Terminal,
                            crate::editor::is_previewable(file),
                            true,
                        ) {
                            action = Some(TerminalAction::SwitchEditor(mode));
                        }
                        let base = leaf(file);
                        let name = self.editor_name();
                        let badge =
                            format!("{} · {base}", if name.is_empty() { "editor" } else { name });
                        if TuiKey::new(&badge, KeyLook::Tone(Tone::Edit))
                            .max_width(190.0)
                            .show(ui, pal)
                            .on_hover_text("Tap to change preferred terminal editor in Settings")
                            .clicked()
                        {
                            action = Some(TerminalAction::OpenEditorSettings);
                        }
                    }
                    PtyKind::News { .. } => {
                        if TuiKey::new("Close", KeyLook::Agent)
                            .icon(Icon::Close, 13.0)
                            .show(ui, pal)
                            .on_hover_text("Close this tab")
                            .clicked()
                        {
                            action = Some(TerminalAction::CloseNews);
                        }
                    }
                    PtyKind::Agent => {
                        let label = format!("{} TUI", crate::agent_short(backend));
                        if TuiKey::new(&label, KeyLook::Agent)
                            .show(ui, pal)
                            .on_hover_text("Switch to Shell")
                            .clicked()
                        {
                            action = Some(TerminalAction::SwitchShellView);
                        }
                    }
                }
                extra_tools(ui);
                if !crate::platform::hardware_keyboard() {
                let (label, look, tip) = if self.direct_kbd {
                        (
                            "Kbd: ON",
                            KeyLook::Agent,
                            "Direct keyboard mode ON (tap to show bottom text input)",
                        )
                } else {
                        (
                            "Kbd",
                            KeyLook::Tone(Tone::Read),
                            "Direct keyboard mode OFF (tap to type directly & hide bottom text input)",
                        )
                };
                    if TuiKey::new(label, look)
                        .enabled(connected)
                        .show(ui, pal)
                        .on_hover_text(tip)
                        .clicked()
                    {
                    self.direct_kbd = !self.direct_kbd;
                }
                if is_shell {
                        let look = if self.ctrl_next {
                            KeyLook::Agent
                        } else {
                            KeyLook::Tone(Tone::Search)
                        };
                        if TuiKey::new("Ctrl", look)
                            .enabled(connected)
                            .show(ui, pal)
                            .on_hover_text(
                                "Apply Ctrl to the next letter (for example R to search history)",
                            )
                            .clicked()
                    {
                        self.ctrl_next = !self.ctrl_next;
                        if self.direct_kbd {
                            focus_terminal(ui, window_id);
                        } else {
                            self.focus_input = self.ctrl_next;
                        }
                    }
                }
                for k in keys {
                        if TuiKey::new(k.label, k.group.look())
                            .enabled(connected)
                            .show(ui, pal)
                            .on_hover_text(k.title)
                            .clicked()
                        {
                        if is_shell && k.seq == "\t" {
                            let draft = take_shell_completion_draft(&mut self.input);
                            self.send(&draft);
                            self.direct_kbd = true;
                            focus_terminal(ui, window_id);
                        }
                        self.send(k.seq);
                    }
                }
                }
            },
            |ui| {
                let (mut zoom, mut restart) = (None, false);
                for (key, tip, choice) in [
                    (Some(zoom_out), "Zoom out terminal text", Zoom::By(-1.0)),
                    (zoom_reset, "Reset terminal zoom to 100%", Zoom::Reset),
                    (Some(zoom_in), "Zoom in terminal text", Zoom::By(1.0)),
                ] {
                    if let Some(key) = key
                        && key.show(ui, pal).on_hover_text(tip).clicked()
                    {
                        zoom = Some(choice);
                    }
                }
                if restart_key.show(ui, pal).on_hover_text("Restart the process").clicked() {
                    restart = true;
                }
                (zoom, restart)
            },
        );
        match zoomed {
            Some(Zoom::By(delta)) => self.zoom_by(delta),
            Some(Zoom::Reset) => self.reset_zoom(),
            None => {}
        }

        // Reserve space for the input bar while direct keyboard mode is off.
        let compact = crate::layout::is_compact(ui.ctx());
        let gap = toolbar_gap(ui.ctx());
        let input_h = terminal_input_height(ui.ctx());
        let composer = !self.direct_kbd;
        let composer_pad_b = if compact { 2.0 } else { 4.0 };
        let composer_space = if composer {
            input_h + gap + composer_pad_b
        } else {
            0.0
        };
        let bottom = area.bottom() - composer_space;
        let tb_bottom = tb.min_rect().bottom().max(area.min.y + tb_h);
        let top = tb_bottom + gap;
        let win = Rect::from_min_max(pos2(area.left(), top), pos2(area.right(), bottom.max(top)));

        // 3. `.tui-window`
        self.window(ui, pal, win, kind, backend, connected, id_prefix);

        if !composer {
            self.input_focused = false;
        } else {
            let w = (area.width() - 4.0).clamp(120.0, 820.0);
            let crect = Rect::from_min_size(
                pos2(
                    area.center().x - w / 2.0,
                    area.bottom() - input_h - composer_pad_b,
                ),
                vec2(w, input_h),
            );
            let placeholder = if is_editor {
                "Type text for editor (Enter to send, Kbd for direct keys)…"
            } else if is_shell {
                "Command…"
            } else {
                "Type input or slash command…"
            };
            let before_ctrl = self.ctrl_next.then(|| self.input.clone());
            let busy = connected && self.command_running();
            let focus = show_native_fields && std::mem::take(&mut self.focus_input);
            let out = crate::composer::terminal_input(
                ui,
                pal,
                crect,
                placeholder,
                &mut self.input,
                connected,
                show_native_fields,
                id_prefix,
                self.frost,
                busy,
                focus,
                is_shell.then(|| highlight::shell(pal)),
                &self.completion.items,
            );
            self.input_focused = out.focused;
            if let Some(index) = out.picked {
                self.completion.accept(&mut self.input, index);
                self.focus_input = true;
                ui.ctx().request_repaint();
            }
            if let Some(before) = before_ctrl
                && let Some(control) = take_control_edit(&before, &self.input)
            {
                self.input = before;
                self.ctrl_next = false;
                self.send(control.encode_utf8(&mut [0; 4]));
            } else if out.submit {
                let text = std::mem::take(&mut self.input);
                // TuiView.tsx `submit`: empty = Enter; the editor gets the text as typed
                if text.is_empty() {
                    self.send("\r");
                } else {
                    let normalized = text.replace("\r\n", "\r").replace('\n', "\r");
                    let payload = if is_editor {
                        normalized
                    } else {
                        normalized + "\r"
                    };
                    self.send(&payload);
                }
            }
        }
        (action, restart_clicked)
    }

    /// Terminal grid and session feedback.
    #[allow(clippy::too_many_arguments)]
    fn window(
        &mut self,
        ui: &mut Ui,
        pal: &Palette,
        win: Rect,
        kind: &PtyKind,
        backend: Backend,
        connected: bool,
        id_prefix: &str,
    ) {
        let fx = Fx::of(ui.ctx());
        if win.height() <= 18.0 {
            return;
        }
        let (bg, _) = theme::work_area_colors(pal);
        let painter = ui.painter().clone();
        fx::work_surface(ui.painter(), win, pal, self.frost, fx);
        let host = win.shrink(1.0 + 8.0);

        let font = fonts::mono(Weight::W400, self.font_size);
        let bold = fonts::mono(Weight::W700, self.font_size);
        let (cell_w, cell_h) = ui.fonts_mut(|f| {
            let w = f.glyph_width(&font, 'W').max(5.0);
            let h = (f.row_height(&font).ceil() * LINE_HEIGHT).floor().max(11.0);
            (w, h)
        });
        let is_shell = kind.is_shell();
        let prompt_pad_x = if is_shell { PROMPT_PAD_X } else { 0.0 };
        let cols = ((host.width() - prompt_pad_x) / cell_w).floor().max(1.0) as u16;
        let rows = (host.height() / cell_h).floor().max(1.0) as u16;
        self.update_size(cols, rows);

        let resp = ui.interact(
            win,
            ui.scope_id().with((id_prefix, "tui-window")),
            Sense::click_and_drag(),
        );
        // Pinch-to-zoom (Android/touchpad) and Ctrl+scroll zoom on the terminal window
        if resp.hovered() || resp.is_pointer_button_down_on() {
            let z = ui.input(|i| i.zoom_delta());
            if (z - 1.0).abs() > 0.01 {
                self.font_size = (self.font_size * z).clamp(8.0, 24.0);
            }
        }
        if resp.clicked() && self.direct_kbd {
            resp.request_focus();
        }
        if !self.direct_kbd && resp.has_focus() {
            resp.surrender_focus();
        }
        // Scrollback by wheel / touch drag
        let dy = if resp.dragged() {
            resp.drag_delta().y
        } else if resp.hovered() {
            ui.input(|i| i.smooth_scroll_delta.y)
        } else {
            0.0
        };
        if dy != 0.0 {
            self.scroll_pixels += dy;
            let lines = (self.scroll_pixels / cell_h).trunc() as isize;
            self.scroll_pixels -= lines as f32 * cell_h;
            self.adjust_scrollback(lines);
        }
        let focused = self.direct_kbd && resp.has_focus();
        if focused {
            for s in collect_keyboard_input(ui) {
                if connected {
                    if self.ctrl_next
                        && let Some(control) = control_letter(&s)
                    {
                        self.ctrl_next = false;
                        self.send(control.encode_utf8(&mut [0; 4]));
                    } else {
                        self.send(&s);
                    }
                }
            }
        }

        let clip = painter.with_clip_rect(win.shrink(1.0));
        let screen = self.parser.screen();
        let (s_rows, s_cols) = screen.size();
        let (cur_r, cur_c) = screen.cursor_position();
        let shell_prompt = is_shell && !screen.alternate_screen();
        let mut prompt_bands: Vec<(u16, u16)> = Vec::new();
        if self.has_output && !screen.alternate_screen() {
            let active_rows = active_prompt_line(screen, shell_prompt);
            if shell_prompt {
                for rows in past_prompt_lines(screen) {
                    if Some(rows) != active_rows {
                        let rect = prompt_band_rect(host, win, rows, cell_h);
                        paint_inactive_line(&clip, rect, pal);
                        prompt_bands.push(rows);
                    }
                }
            }
            if let Some(rows) = active_rows {
                let prompt_rect = prompt_band_rect(host, win, rows, cell_h);
                let pad = if shell_prompt { PROMPT_PAD_X } else { 0.0 };
                let cursor_x = host.left() + pad + (f32::from(cur_c) + 0.5) * cell_w;
                paint_selected_line(&clip, prompt_rect, pal, fx, Some(cursor_x));
                fx.animate(ui.ctx());
                if shell_prompt {
                    prompt_bands.push(rows);
                }
            }
        }
        let row_pad_x = |r: u16| -> f32 {
            if shell_prompt && prompt_bands.iter().any(|&(s, e)| r >= s && r <= e) {
                PROMPT_PAD_X
            } else {
                0.0
            }
        };
        for r in 0..s_rows {
            let y = host.top() + f32::from(r) * cell_h;
            if y + cell_h > win.bottom() {
                break;
            }
            paint_row(
                ui,
                &clip,
                screen,
                r,
                s_cols,
                pos2(host.left() + row_pad_x(r), y),
                (cell_w, cell_h),
                (&font, &bold),
                pal,
                shell_prompt,
            );
        }
        // xterm's focused cursor: a blinking 1 px bar (cursorStyle 'bar', cursorBlink).
        if focused && !screen.hide_cursor() && screen.scrollback() == 0 {
            let blink_on = !fx.full() || (fx.time % 1.2) < 0.6;
            if fx.full() {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
            let x = host.left() + row_pad_x(cur_r) + f32::from(cur_c) * cell_w;
            let y = host.top() + f32::from(cur_r) * cell_h;
            if blink_on {
                clip.rect_filled(
                    Rect::from_min_size(pos2(x, y), vec2(1.0, cell_h)),
                    0.0,
                    pal.agent[0],
                );
            }
            // Android: ask for the soft keyboard (direct typing into the PTY)
            let cursor = Rect::from_min_size(pos2(x, y), vec2(1.0, cell_h));
            ui.ctx().output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Terminal,
                    rect: win,
                    cursor_rect: cursor,
                    should_interrupt_composition: false,
                });
            });
        }

        if screen.scrollback() > 0 {
            let text = format!("↑ {} lines", screen.scrollback());
            let g = ui.fonts_mut(|f| {
                f.layout_no_wrap(text, fonts::sans(Weight::W600, 11.0), pal.on_fill)
            });
            let br = Rect::from_min_size(
                pos2(win.right() - g.size().x - 20.0 - 8.0, win.top() + 8.0),
                vec2(g.size().x + 20.0, 22.0),
            );
            theme::gradient_rect(&clip, br, 11.0, &pal.fill_grad);
            clip.galley(br.center() - g.size() / 2.0, g, pal.on_fill);
            // Tapping the badge returns to the current prompt (a finger-sized target)
            let tap = ui.interact(
                br.expand2(vec2(8.0, 11.0)),
                ui.scope_id().with((id_prefix, "tui-to-prompt")),
                Sense::click(),
            );
            tap.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, "Jump to current prompt")
            });
            if tap.clicked() {
                self.scroll_pixels = 0.0;
                self.parser.screen_mut().set_scrollback(0);
            }
        }

        if !self.has_output {
            let hint = if !connected {
                "Connect to a bridge to use this tab.".to_owned()
            } else if let PtyKind::Editor { file, .. } = kind {
                let name = self.editor_name();
                format!(
                    "Opening {} in {}…\n(Tap Kbd for direct typing, or use the input bar below.)",
                    leaf(file),
                    if name.is_empty() {
                        "terminal editor"
                    } else {
                        name
                    }
                )
            } else if matches!(kind, PtyKind::News { .. }) {
                "Starting…".to_owned()
            } else if is_shell {
                "Starting shell…".to_owned()
            } else {
                format!("Waiting for {} TUI output…", cli_name(backend))
            };
            empty_hint(ui, win, &hint);
        }

        // Native: the session ended / failed -> a notice with Restart at the window's foot.
        let notice = match &self.status {
            TerminalStatus::Exited(code) if connected => {
                Some(format!("Session ended (exit {}).", code.unwrap_or(0)))
            }
            TerminalStatus::Error(err) if connected => Some(format!("Terminal error: {err}")),
            _ => None,
        };
        if let Some(text) = notice {
            let strip = Rect::from_min_max(
                pos2(win.left() + 1.0, win.bottom() - 1.0 - 46.0),
                pos2(win.right() - 1.0, win.bottom() - 1.0),
            );
            clip.rect_filled(
                strip,
                egui::CornerRadius {
                    nw: 0,
                    ne: 0,
                    sw: 7,
                    se: 7,
                },
                fade(bg, 0.92),
            );
            clip.rect_filled(
                Rect::from_min_size(strip.min, vec2(strip.width(), 1.0)),
                0.0,
                pal.border,
            );
            let avail = strip.shrink2(vec2(8.0, 8.0));
            let g = ui.fonts_mut(|f| {
                let mut job = LayoutJob::single_section(
                    text,
                    TextFormat {
                        font_id: fonts::mono(Weight::W400, theme::TEXT_XS),
                        color: HINT,
                        ..Default::default()
                    },
                );
                job.wrap = TextWrapping::truncate_at_width(avail.width() - 8.0);
                f.layout_job(job)
            });
            clip.galley(
                pos2(avail.left(), avail.center().y - g.size().y / 2.0),
                g,
                HINT,
            );
        }
    }

    pub(crate) fn scroll_page(&mut self, back: bool) {
        let page = isize::from(self.parser.screen().size().0.saturating_sub(1).max(1) as i16);
        self.adjust_scrollback(if back { page } else { -page });
    }

    fn adjust_scrollback(&mut self, delta_lines: isize) {
        let next = self
            .parser
            .screen()
            .scrollback()
            .saturating_add_signed(delta_lines);
        self.parser.screen_mut().set_scrollback(next);
    }

    fn command_running(&self) -> bool {
        matches!(self.status, TerminalStatus::Connected) && self.parser.callbacks().running
    }
}

fn focus_terminal(ui: &Ui, window_id: egui::Id) {
    ui.memory_mut(|memory| memory.request_focus(window_id));
}

fn take_shell_completion_draft(input: &mut String) -> String {
    // Completion edits the live Bash line. Paste the local draft without submitting it.
    std::mem::take(input)
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect()
}

fn control_letter(input: &str) -> Option<char> {
    match input.as_bytes() {
        [letter] if letter.is_ascii_alphabetic() => {
            Some(char::from(letter.to_ascii_uppercase() - b'@'))
        }
        _ => None,
    }
}

fn take_control_edit(before: &str, after: &str) -> Option<char> {
    if after.len() != before.len() + 1 {
        return None;
    }
    let index = before
        .bytes()
        .zip(after.bytes())
        .take_while(|(a, b)| a == b)
        .count();
    let suffix = after.get(index..)?;
    let letter = suffix.get(..1)?;
    (suffix.get(1..)? == before.get(index..)?)
        .then(|| control_letter(letter))
        .flatten()
}

fn bind_key(origin: u64, kind: &PtyKind, backend: Backend, cwd: &str, bash: bool) -> BindKey {
    let agent = matches!(kind, PtyKind::Agent);
    BindKey {
        origin,
        kind: kind.clone(),
        backend: if agent { backend } else { Backend::Agy },
        cwd: if agent { cwd.to_owned() } else { String::new() },
        bash: bash && kind.is_shell(),
    }
}

fn leaf(p: &str) -> &str {
    p.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(p)
}

/// `cliLabel` in the empty hint.
fn cli_name(b: Backend) -> &'static str {
    match b {
        Backend::Claude => "Claude Code",
        Backend::Codex => "OpenAI Codex",
        Backend::Kimi => "Kimi Code",
        Backend::Agy | Backend::Local => "Antigravity",
    }
}

// ------------------------------------------------------------------------------------------
// Z4 custom egui terminal prompt effect
// ------------------------------------------------------------------------------------------

// ------------------------------------------------------------------------------------------
// Grid painting
// ------------------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
struct CellStyle {
    fg: Color32,
    bg: Color32,
    bold: bool,
    italic: bool,
    underline: bool,
}

/// One screen row: background runs as cell-aligned rects, text runs as galleys placed on the
/// cell grid (ASCII runs share a galley; any other glyph sits in its own cell so fallback fonts
/// can't shift the columns).
#[allow(clippy::too_many_arguments)]
fn paint_row(
    ui: &Ui,
    painter: &egui::Painter,
    screen: &vt100::Screen,
    row: u16,
    cols: u16,
    origin: egui::Pos2,
    cell: (f32, f32),
    fonts: (&FontId, &FontId),
    pal: &Palette,
    shell_prompt: bool,
) {
    let (cell_w, cell_h) = cell;
    let (default_bg, default_fg) = theme::work_area_colors(pal);
    let mut run = String::new();
    let mut run_start = 0u16;
    let mut run_style: Option<CellStyle> = None;
    let flush = |run: &mut String, start: u16, style: Option<CellStyle>| {
        let Some(st) = style else { return };
        if run.is_empty() {
            return;
        }
        let x = origin.x + f32::from(start) * cell_w;
        let n = run.chars().count() as f32;
        if st.bg != Color32::TRANSPARENT {
            painter.rect_filled(
                Rect::from_min_size(pos2(x, origin.y), vec2(n * cell_w, cell_h)),
                0.0,
                st.bg,
            );
        }
        if run.trim().is_empty() {
            run.clear();
            return;
        }
        let fmt = TextFormat {
            font_id: if st.bold {
                fonts.1.clone()
            } else {
                fonts.0.clone()
            },
            color: st.fg,
            italics: st.italic,
            underline: if st.underline {
                Stroke::new(1.0, st.fg)
            } else {
                Stroke::NONE
            },
            ..Default::default()
        };
        let g = ui.fonts_mut(|f| f.layout_job(LayoutJob::single_section(std::mem::take(run), fmt)));
        painter.galley(pos2(x, origin.y + (cell_h - g.size().y) / 2.0), g, st.fg);
    };
    for c in 0..cols {
        let Some(cell_ref) = screen.cell(row, c) else {
            continue;
        };
        if cell_ref.is_wide_continuation() {
            continue;
        }
        let mut fg_c = cell_ref.fgcolor();
        // xterm drawBoldTextInBrightColors: bold + ANSI 0-7 -> 8-15
        if cell_ref.bold()
            && let vt100::Color::Idx(i) = fg_c
            && i < 8
        {
            fg_c = vt100::Color::Idx(i + 8);
        }
        let mut fg = if shell_prompt {
            match fg_c {
                PROMPT_BODY => default_fg,
                PROMPT_CONTEXT => theme::lerp(default_fg, default_bg, 0.22),
                PROMPT_CHEVRON => theme::lerp(pal.agent[0], default_fg, 0.28),
                _ => ansi_color(fg_c, default_fg, pal),
            }
        } else {
            ansi_color(fg_c, default_fg, pal)
        };
        let mut bg = ansi_color(cell_ref.bgcolor(), Color32::TRANSPARENT, pal);
        if cell_ref.inverse() {
            let real_bg = if bg == Color32::TRANSPARENT {
                default_bg
            } else {
                bg
            };
            (fg, bg) = (real_bg, fg);
        }
        let style = CellStyle {
            fg,
            bg,
            bold: cell_ref.bold(),
            italic: cell_ref.italic(),
            underline: cell_ref.underline(),
        };
        let contents = cell_ref.contents();
        if is_prompt_separator(shell_prompt, fg_c, contents) {
            flush(&mut run, run_start, run_style);
            run_style = None;
            let cell_rect = Rect::from_min_size(
                pos2(origin.x + f32::from(c) * cell_w, origin.y),
                vec2(cell_w, cell_h),
            );
            if style.bg != Color32::TRANSPARENT {
                painter.rect_filled(cell_rect, 0.0, style.bg);
            }
            paint_prompt_separator(
                painter,
                cell_rect,
                style.fg,
                theme::lerp(pal.agent[0], default_fg, 0.15),
            );
            run_start = c + 1;
            continue;
        }
        if is_powerline_glyph(contents) {
            flush(&mut run, run_start, run_style);
            run_style = None;
            let cell_rect = Rect::from_min_size(
                pos2(origin.x + f32::from(c) * cell_w, origin.y),
                vec2(cell_w, cell_h),
            );
            if style.bg != Color32::TRANSPARENT {
                painter.rect_filled(cell_rect, 0.0, style.bg);
            }
            paint_powerline_glyph(painter, cell_rect, contents, style.fg);
            run_start = c + 1;
            continue;
        }
        let ascii = contents.is_empty() || contents.is_ascii();
        if run_style != Some(style) || !ascii {
            flush(&mut run, run_start, run_style);
            run_start = c;
            run_style = Some(style);
        }
        if contents.is_empty() {
            run.push(' ');
        } else {
            run.push_str(contents);
        }
        if !ascii {
            flush(&mut run, run_start, run_style);
            run_start = c + if cell_ref.is_wide() { 2 } else { 1 };
        }
    }
    flush(&mut run, run_start, run_style);
}

fn ansi_color(c: vt100::Color, fallback: Color32, pal: &Palette) -> Color32 {
    match c {
        vt100::Color::Default => fallback,
        vt100::Color::Rgb(r, g, b) => Color32::from_rgb(r, g, b),
        vt100::Color::Idx(idx) => xterm_256(idx, pal),
    }
}

/// The Termux appearance palette for ANSI 0–15; preserve the xterm extended palette.
pub(crate) fn xterm_256(idx: u8, pal: &Palette) -> Color32 {
    const DARK: [u32; 16] = [
        0x16192c, 0xef7b6b, 0x5ad08a, 0xf0b54a, 0, 0, 0, 0xbcc4e4, 0x5a6282, 0xf6a98f, 0x6ee7b7,
        0xf8c684, 0, 0, 0, 0xffffff,
    ];
    const LIGHT: [u32; 16] = [
        0x161a33, 0xbd382b, 0x1c7a45, 0x8f6000, 0, 0, 0, 0xd9e0f5, 0x5a6185, 0xef7b6b, 0x5ad08a,
        0xf0b54a, 0, 0, 0, 0xffffff,
    ];
    match idx {
        4 | 12 => return pal.agent[0],
        5 | 13 => return pal.agent[1],
        6 | 14 => return pal.agent[2],
        _ => {}
    }
    if idx < 16 {
        let colors = if pal.mode.is_light() { LIGHT } else { DARK };
        return hex(colors[usize::from(idx)]);
    }
    if idx < 232 {
        let n = idx - 16;
        let to_c = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
        return Color32::from_rgb(to_c(n / 36), to_c((n / 6) % 6), to_c(n % 6));
    }
    let gray = 8 + (idx - 232) * 10;
    Color32::from_rgb(gray, gray, gray)
}

fn collect_keyboard_input(ui: &Ui) -> Vec<String> {
    let mut out = Vec::new();
    ui.input(|i| {
        for ev in &i.events {
            match ev {
                egui::Event::Text(t) if !t.is_empty() => out.push(t.clone()),
                egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } => {
                    out.extend(key_bytes(*key, *modifiers));
                }
                _ => {}
            }
        }
    });
    out
}

/// What a key sends to the program in the terminal (typed characters arrive as text).
pub(crate) fn key_bytes(key: egui::Key, modifiers: egui::Modifiers) -> Option<String> {
    if modifiers.ctrl
        && let Some(byte) = ctrl_key_byte(key)
    {
        return Some(String::from(byte as char));
    }
    match key {
                        egui::Key::Tab if modifiers.shift => Some("\x1b[Z"),
                        egui::Key::PageUp => Some("\x1b[5~"),
                        egui::Key::PageDown => Some("\x1b[6~"),
                        egui::Key::Enter => Some("\r"),
                        egui::Key::Backspace => Some("\x7f"),
                        egui::Key::Tab => Some("\t"),
                        egui::Key::Escape => Some("\x1b"),
                        egui::Key::ArrowUp => Some("\x1b[A"),
                        egui::Key::ArrowDown => Some("\x1b[B"),
                        egui::Key::ArrowRight => Some("\x1b[C"),
                        egui::Key::ArrowLeft => Some("\x1b[D"),
                        egui::Key::Home => Some("\x1b[H"),
                        egui::Key::End => Some("\x1b[F"),
        egui::Key::Delete => Some("\x1b[3~"),
        _ => None,
    }
    .map(str::to_owned)
}

fn ctrl_key_byte(key: egui::Key) -> Option<u8> {
    Some(match key {
        egui::Key::A => 1,
        egui::Key::B => 2,
        egui::Key::C => 3,
        egui::Key::D => 4,
        egui::Key::E => 5,
        egui::Key::F => 6,
        egui::Key::K => 11,
        egui::Key::L => 12,
        egui::Key::N => 14,
        egui::Key::O => 15,
        egui::Key::P => 16,
        egui::Key::Q => 17,
        egui::Key::R => 18,
        egui::Key::S => 19,
        egui::Key::U => 21,
        egui::Key::W => 23,
        egui::Key::X => 24,
        egui::Key::Y => 25,
        egui::Key::Z => 26,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vt100_parses_ansi_text_and_colors() {
        let mut sess = TerminalSession::new();
        sess.parser.process(b"\x1b[32mhello\x1b[0m world");
        let screen = sess.parser.screen();
        assert_eq!(screen.cell(0, 0).unwrap().contents(), "h");
        assert_eq!(screen.cell(0, 0).unwrap().fgcolor(), vt100::Color::Idx(2));
        assert_eq!(screen.cell(0, 6).unwrap().contents(), "w");
        assert_eq!(screen.cell(0, 6).unwrap().fgcolor(), vt100::Color::Default);
    }

    #[test]
    fn web_key_sets_come_first() {
        let labels = |keys: &[TouchKey]| keys.iter().map(|k| k.label).collect::<Vec<_>>();
        assert_eq!(
            &labels(AGENT_KEYS)[..6],
            ["Ctrl+K", "Ctrl+C", "Esc", "Tab", "↑", "↓"]
        );
        assert_eq!(&labels(SHELL_KEYS)[..3], ["Ctrl+C", "Tab", "Esc"]);
        assert_eq!(
            &labels(EDITOR_KEYS)[..6],
            ["Save", "Quit", "Undo", "Redo", "Find", "Esc"]
        );
    }

    #[test]
    fn editor_name_prefers_pty_meta_then_preference() {
        let mut s = TerminalSession::new();
        assert_eq!(s.editor_name(), "");
        s.editor_pref = "auto".into();
        assert_eq!(s.editor_name(), "");
        s.editor_pref = "nano".into();
        assert_eq!(s.editor_name(), "nano");
        s.meta_editor = "micro".into();
        assert_eq!(s.editor_name(), "micro");
    }

    #[test]
    fn prompt_band_spans_wrapped_editable_lines() {
        let mut parser = vt100::Parser::new(6, 10, 0);
        // 15 chars on a 10-col terminal wraps row 0 -> row 1.
        parser.process(b"abcdefghijklmno");
        let screen = parser.screen();
        assert_eq!(screen.cursor_position(), (1, 5));
        let host = Rect::from_min_size(pos2(10.0, 10.0), vec2(100.0, 120.0));
        let win = host.expand(8.0);
        let band = prompt_band_rect(host, win, get_prompt_line(screen, 1, true), 20.0);
        // Should cover both row 0 and row 1 (40 px + 4 px vertical padding = 44 px).
        assert!(
            (band.height() - 44.0).abs() < 0.5,
            "got height {}",
            band.height()
        );

        // 2-line Starship prompt (`╭─` header above `╰─❯` input) unifies into one band.
        let mut p2 = vt100::Parser::new(6, 30, 0);
        p2.process("╭─ agy ~/app\r\n╰─❯ ".as_bytes());
        let s2 = p2.screen();
        assert_eq!(s2.cursor_position().0, 1);
        let b2 = prompt_band_rect(host, win, get_prompt_line(s2, 1, true), 20.0);
        assert!(
            (b2.height() - 44.0).abs() < 0.5,
            "2-line prompt height {}",
            b2.height()
        );
    }

    #[test]
    fn current_prompt_stays_active_while_scrolled_back() {
        let mut parser = vt100::Parser::new(6, 30, 32);
        parser.process(&b"output\r\n".repeat(12));
        // Clear the view, leaving the current two-line prompt near the top with room below.
        parser.process("\x1b[H\x1b[2J╭─ agy ~/app\r\n╰─❯ ".as_bytes());
        assert_eq!(active_prompt_line(parser.screen(), true), Some((0, 1)));
        parser.screen_mut().set_scrollback(3);
        assert_eq!(active_prompt_line(parser.screen(), true), Some((3, 4)));
        parser.screen_mut().set_scrollback(6);
        assert_eq!(active_prompt_line(parser.screen(), true), None);
    }

    #[test]
    fn tagged_shell_prompt_survives_scrollback_and_split_output() {
        let mut parser = vt100::Parser::new(4, 12, 32);
        parser.process(b"\x1b[38;2;222;231;");
        parser.process(
            "248m~/app\x1b[38;2;180;198;235m · Rust \x1b[38;2;111;214;244m❯\x1b[0m echo\r\n"
                .as_bytes(),
        );
        for _ in 0..12 {
            parser.process(b"output\r\n");
        }
        parser.screen_mut().set_scrollback(32);
        let screen = parser.screen();
        assert!(screen.scrollback() > usize::from(screen.size().0));
        assert_eq!(screen.cell(0, 0).unwrap().fgcolor(), PROMPT_BODY);
        assert_eq!(screen.cell(1, 0).unwrap().fgcolor(), PROMPT_CONTEXT);
        assert_eq!(past_prompt_lines(screen).collect::<Vec<_>>(), vec![(0, 1)]);
    }

    #[test]
    fn terminal_activity_tracks_split_shell_markers() {
        let mut parser = TerminalSession::new().parser;
        for (chunk, running) in [
            (b"\x1b]133;".as_slice(), false),
            (b"C\x07", true),
            (b"command output\r\n", true),
            (b"\x1b]133;A\x07", false),
        ] {
            parser.process(chunk);
            assert_eq!(parser.callbacks().running, running);
        }
    }

    #[test]
    fn tracks_shell_cwd_from_osc7() {
        let mut parser = TerminalSession::new().parser;
        parser.process(b"\x1b]7;file:///home/user/my%20proj\x07");
        assert_eq!(parser.callbacks().cwd.as_deref(), Some("/home/user/my proj"));
        parser.process(b"\x1b]7;file://localhost/tmp/a;b\x1b\\");
        assert_eq!(parser.callbacks().cwd.as_deref(), Some("/tmp/a;b"));
        parser.process(b"\x1b]7;file:///C:/Users/me/repo\x07");
        assert_eq!(parser.callbacks().cwd.as_deref(), Some("C:/Users/me/repo"));
    }

    #[test]
    fn cursor_queries_capture_the_position_at_the_query_and_skip_replay() {
        let mut parser = TerminalSession::new().parser;
        parser.process(b"\x1b[12;8H\x1b[6n");
        assert!(parser.callbacks().replies.is_empty());
        parser.callbacks_mut().reply_colors = Some((Color32::BLACK, Color32::WHITE));
        parser.process(b"\x1b[6");
        parser.process(b"n\x1b[20;4H\x1b]11;?\x07");
        assert_eq!(
            parser.callbacks().replies,
            "\x1b[12;8R\x1b]11;rgb:0000/0000/0000\x07"
        );
    }

    #[test]
    fn shrinking_keeps_the_current_prompt_and_moves_old_rows_into_scrollback() {
        let mut session = TerminalSession::new();
        session.update_size(32, 8);
        session.parser.process(
            b"first\r\nsecond\r\nthird\r\nfourth\r\nfifth\r\nsixth\r\nseventh\r\nprompt\x1b]133;",
        );
        session.update_size(32, 3);
        session.parser.process(b"A\x07");
        let screen = session.parser.screen_mut();
        assert_eq!(screen.cursor_position(), (2, 6));
        assert_eq!(screen.contents(), "sixth\nseventh\nprompt");
        screen.set_scrollback(5);
        assert_eq!(screen.contents(), "first\nsecond\nthird");
    }

    #[test]
    fn only_tagged_shell_separators_get_the_orbit_glyph() {
        assert!(is_prompt_separator(true, PROMPT_CONTEXT, "·"));
        assert!(!is_prompt_separator(false, PROMPT_CONTEXT, "·"));
        assert!(!is_prompt_separator(true, vt100::Color::Default, "·"));
        assert!(!is_prompt_separator(true, PROMPT_CONTEXT, "Git"));
    }

    #[test]
    fn terminal_fonts_cover_shell_prompt_characters() {
        for mode in [
            crate::settings::FontMode::Default,
            crate::settings::FontMode::System,
        ] {
            let ctx = egui::Context::default();
            fonts::install(&ctx, mode);
            let mut output = ctx.run_pass(egui::RawInput::default(), |ctx| {
                ctx.fonts_mut(|fonts| {
                    let mono = crate::fonts::mono(Weight::W400, FONT_SIZE);
                    for character in ['·', '❯', '↑', '↓'] {
                        assert!(
                            fonts.has_glyph(&mono, character),
                            "{mode:?} is missing {character}"
                        );
                    }
                });
            });
            output.textures_delta.clear();
        }
    }

    #[test]
    fn terminal_zoom_clamps_and_resets() {
        let mut s = TerminalSession::new();
        assert_eq!(s.font_size, FONT_SIZE);
        s.zoom_by(20.0);
        assert_eq!(s.font_size, 24.0);
        s.zoom_by(-50.0);
        assert_eq!(s.font_size, 8.0);
        s.reset_zoom();
        assert_eq!(s.font_size, FONT_SIZE);
    }

    #[test]
    fn toolbar_wraps_in_portrait_and_scrolls_in_landscape() {
        let pal = Palette::of(
            crate::settings::ThemeMode::Dark,
            crate::backdrop::Agent::Claude,
            &crate::settings::CustomPalette::default(),
        );
        let measure_height = |screen: egui::Rect| -> f32 {
            let ctx = egui::Context::default();
            fonts::install(&ctx, crate::settings::FontMode::Default);
            let mut h = 0.0;
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut output = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let top = ui.cursor().top();
                    let restart = TuiKey::new("Restart", KeyLook::Tone(Tone::Edit));
                    let rw = restart.width(ui);
                    toolbar(
                        ui,
                        "test-tb",
                        KEY_H,
                        rw,
                        |ui| {
                            for k in SHELL_KEYS {
                                TuiKey::new(k.label, k.group.look()).show(ui, &pal);
                            }
                        },
                        |ui| {
                            restart.show(ui, &pal);
                        },
                    );
                    h = ui.cursor().top() - top;
                });
            });
            output.textures_delta.clear();
            h
        };

        let portrait_h = measure_height(egui::Rect::from_min_size(
            pos2(0.0, 0.0),
            vec2(360.0, 780.0),
        ));
        let landscape_h = measure_height(egui::Rect::from_min_size(
            pos2(0.0, 0.0),
            vec2(780.0, 360.0),
        ));
        let short_h = measure_height(egui::Rect::from_min_size(pos2(0.0, 0.0), vec2(360.0, 400.0)));
        assert!(short_h <= KEY_H + 8.0, "a short window also keeps one scrolled row, got {short_h}");
        assert!(
            portrait_h > KEY_H * 1.5,
            "portrait toolbar should wrap to multiple rows, got {portrait_h}"
        );
        assert!(
            landscape_h <= KEY_H + 8.0,
            "landscape toolbar should stay a single scrolled row, got {landscape_h}"
        );
    }
}
