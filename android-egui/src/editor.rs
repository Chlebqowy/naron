//! Native visual, preview, diff, hex and terminal editors, with file browsing in the Files tab.
//!
//! The Files tab renders its own browser view in `file_manager.rs`.
//! - Visual mode: Close, `Vis | View | Diff | Hex | Term` toggle, dirty dot, Find bar (prev/next + match count),
//!   Undo/Redo history, Wrap, syntax colours in the text field itself, Reload, Save (`file:write`), status bar.
//! - Preview mode: rendered preview for supported files (currently Markdown via [`crate::markdown`]).
//! - Diff mode: vertically tiled two-pane diff viewer (old on top, new on bottom) with synced scrolling,
//!   word-level emphasis and foldable unchanged runs (`editor/diff/`).
//! - Terminal mode: opens the same file in [`crate::terminal::TerminalSession`] (`cmd=editor`), and
//!   reloads content when switching back to Visual mode.
//! - Hex mode: the visual editor over the file's bytes written as hex text; Save parses it back.

use crate::NaronApp;
use crate::chat_select::{ChatSelection, MessageKey};
use crate::connection::{Connection, FileHost, Status};
use crate::fonts::{Family, TextStyle, Weight};
use crate::fx::{self, Fx};
#[path = "file_manager.rs"]
pub(crate) mod file_manager;
#[path = "hex_editor.rs"]
mod hex_editor;
mod bars;
mod brackets;
mod buffer;
pub use brackets::matching_bracket_line;
mod endings;
mod history;
use history::History;
mod commands;
mod comments;
pub(crate) mod diff;
mod read;
mod search;
#[cfg(test)]
use search::{find_matches, parse_goto_line};
mod save;
mod lines;
pub(crate) mod micro;
mod tools;
use crate::markdown;
use crate::settings_ui::SettingsTab;
use crate::style::{self, ButtonKind, Icon, Palette, button, field_box};
use crate::terminal::{self, KeyLook, TerminalAction, TerminalSession, TuiKey};
use crate::text_field::{CodeExtras, FieldKind, TextFieldOptions, text_field};
use crate::theme::{self, TEXT_SM, TEXT_XS, Tone, fade};
use file_manager::ls_colors::{self, EntryKind};
pub(crate) use file_manager::ls_colors::filename;
use hex_editor::HexEditorState;
use egui::{Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, vec2};
#[cfg(not(target_os = "android"))]
use egui::{Shape, TextFormat, pos2};
use naron_proto::{ClientEvent, PtyKind, ServerEvent, request};
use serde_json::Value;
use std::sync::OnceLock;
use syntect::parsing::SyntaxSet;

#[cfg(not(target_os = "android"))]
const MAX_HIGHLIGHT_LINES: usize = 4000;
pub const DEFAULT_FONT_SIZE: f32 = 13.0;
const MIN_FONT_SIZE: f32 = 8.0;
const MAX_FONT_SIZE: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EditorMode {
    #[default]
    Visual,
    Preview,
    Diff,
    Terminal,
    Hex,
}

/// Supported rich-preview formats (currently Markdown; extensible for `.svg`, etc.).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreviewKind {
    Markdown,
}

/// Returns the preview kind if the editor can render a rich preview for `path`.
pub(crate) fn preview_kind(path: &str) -> Option<PreviewKind> {
    let clean = path.split('#').next().unwrap_or(path);
    let ext = clean.rsplit_once('.')?.1.to_ascii_lowercase();
    match ext.as_str() {
        "md" | "markdown" | "mdx" | "mkd" => Some(PreviewKind::Markdown),
        _ => None,
    }
}

/// Whether `path` supports the editor's Preview mode.
pub(crate) fn is_previewable(path: &str) -> bool {
    preview_kind(path).is_some()
}

/// The compact `Vis | [View |] Diff | Hex [| Term]` control of every editor toolbar; returns a newly picked mode.
pub(crate) fn mode_switch(
    ui: &mut egui::Ui,
    pal: &Palette,
    active: EditorMode,
    can_preview: bool,
    allow_terminal: bool,
) -> Option<EditorMode> {
    match (can_preview, allow_terminal) {
        (true, true) => {
            const MODES: [EditorMode; 5] = [
                EditorMode::Visual,
                EditorMode::Preview,
                EditorMode::Diff,
                EditorMode::Hex,
                EditorMode::Terminal,
            ];
            let index = MODES.iter().position(|m| *m == active).unwrap_or(0);
            terminal::segmented(ui, pal, &["Vis", "View", "Diff", "Hex", "Term"], index)
                .map(|i| MODES[i])
        }
        (false, true) => {
            const MODES: [EditorMode; 4] = [
                EditorMode::Visual,
                EditorMode::Diff,
                EditorMode::Hex,
                EditorMode::Terminal,
            ];
            let index = MODES.iter().position(|m| *m == active).unwrap_or(0);
            terminal::segmented(ui, pal, &["Vis", "Diff", "Hex", "Term"], index).map(|i| MODES[i])
        }
        (true, false) => {
            const MODES: [EditorMode; 4] = [
                EditorMode::Visual,
                EditorMode::Preview,
                EditorMode::Diff,
                EditorMode::Hex,
            ];
            let index = MODES.iter().position(|m| *m == active).unwrap_or(0);
            terminal::segmented(ui, pal, &["Vis", "View", "Diff", "Hex"], index).map(|i| MODES[i])
        }
        (false, false) => {
            const MODES: [EditorMode; 3] = [EditorMode::Visual, EditorMode::Diff, EditorMode::Hex];
            let index = MODES.iter().position(|m| *m == active).unwrap_or(0);
            terminal::segmented(ui, pal, &["Vis", "Diff", "Hex"], index).map(|i| MODES[i])
        }
    }
}

/// Hex mode's file type label: the extension as written, or "Binary" without one.
fn hex_filetype(path: &str) -> String {
    std::path::Path::new(leaf_name(path)).extension().map_or_else(|| "Binary".into(), |e| e.to_string_lossy().into_owned())
}

/// Whether a read failed because the file is not text, so hex mode can open it.
fn is_not_text_error(message: &str) -> bool {
    message.contains("UTF-8") || message.starts_with("Not a text file")
}

/// Whether a read failed because the file exceeds the editor's size limit.
fn is_too_large_error(message: &str) -> bool {
    message.to_ascii_lowercase().contains("too large")
}

/// Naron `.banner` error/warning card matching the bridge connection-lost banner (`offline_banner`).
fn error_banner(ui: &mut egui::Ui, pal: &Palette, err: &str, connected: bool, extra: impl FnOnce(&mut egui::Ui)) -> bool {
    let mut retry = false;
    let is_notice = is_not_text_error(err) || is_too_large_error(err);
    let (accent, tint, title) = if is_notice {
        (pal.warning, pal.warning_tint, "Cannot open in this mode")
    } else {
        (pal.danger, pal.danger_tint, "Could not load/save file")
    };
    let banner_bg = theme::mix(accent, 0.14, pal.glass);
    let banner_border = theme::mix(accent, 0.40, pal.border);
    let inner_w = (ui.available_width() - 32.0).max(140.0);
    egui::Frame::new()
        .fill(banner_bg)
        .stroke(Stroke::new(1.0, banner_border))
        .corner_radius(CornerRadius::same(pal.corners.card as u8))
        .inner_margin(egui::Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.spacing_mut().item_spacing.y = 10.0;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (ir, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                ui.painter().rect_filled(ir, pal.corners.control, tint);
                style::paint_icon(ui.painter(), Icon::Alert, ir.center(), 16.0, accent);

                let copy_w = (inner_w - 44.0).max(100.0);
                ui.vertical(|ui| {
                    ui.set_width(copy_w);
                    ui.set_max_width(copy_w);
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(
                        TextStyle::web(Family::Display, Weight::W700, TEXT_SM)
                            .rich(title)
                            .color(pal.text),
                    );
                    ui.add(
                        egui::Label::new(
                            TextStyle::web(Family::Sans, Weight::W400, TEXT_XS)
                                .line_height(1.45)
                                .rich(err)
                                .color(pal.text_secondary),
                        )
                        .wrap(),
                    );
                });
            });
            ui.horizontal_wrapped(|ui| {
                retry = button(ui, ButtonKind::Secondary, None, "Retry", pal, connected).clicked();
                extra(ui);
            });
        });
    retry
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CreateKind {
    File,
    Dir,
}

#[derive(Debug, Clone)]
pub struct FsEntry {
    pub name: String,
    pub path: String,
    /// `LS_COLORS` attributes, when the host sends the string.
    style: Option<file_manager::ls_colors::EntryStyle>,
}

/// An Android document opened from another app (Files, Share) directly through ContentResolver.
#[derive(Debug, Clone)]
pub(crate) struct DeviceDocument {
    pub uri: String,
    pub writable: bool,
    /// Kept for synthetic URIs (`naron:shared-text`) that cannot be re-read from storage.
    pub inline_bytes: Option<Vec<u8>>,
}

pub struct EditorState {
    // File Manager
    pub cwd: String,
    pub path_input: String,
    pub parent: Option<String>,
    pub home: Option<String>,
    pub dirs: Vec<FsEntry>,
    pub files: Vec<FsEntry>,
    pub loading_dir: bool,
    pub dir_error: String,
    pub creating: Option<CreateKind>,
    pub new_name: String,
    /// The new item's name field takes the keyboard when it next shows.
    focus_new_name: bool,
    browse_req: Option<u64>,
    create_req: Option<u64>,
    pub(crate) confirm_trash: Option<String>,
    trash_req: Option<(u64, String)>,
    initialized_browser: bool,

    // Open file
    host: Option<FileHost>,
    seen_origin: u64,
    pub(crate) device_file: Option<DeviceDocument>,
    pub open_path: Option<String>,
    selected_file: Option<String>,
    pub mode: EditorMode,
    pub saved_content: String,
    pub draft: String,
    pub loading_file: bool,
    pub file_error: Option<String>,
    /// The last read failed: there is no text to show or edit.
    unreadable: bool,
    read_req: Option<u64>,
    write_req: Option<save::PendingWrite>,

    // Visual editor helpers
    endings: endings::LineEndings,
    history: History<String>,
    pub find_open: bool,
    /// The keyboard asks for the text, or the find field, to take the focus.
    pub(crate) focus_text: bool,
    pub(crate) focus_find: bool,
    pub find_query: String,
    search: search::Search,
    pub active_line: usize,
    /// First and last line of the text field's selection, as it last reported them.
    selection: (usize, usize),
    pub wrap: bool,
    /// Visual editor font size in points (default 13.0, zoomable 8.0..=24.0).
    pub font_size: f32,

    // Rich preview (Markdown, etc.)
    md_cache: Option<PreviewCache>,
    preview_selection: ChatSelection,

    /// Command and shell bars, micro config and the diff gutter.
    pub tools: tools::Tools,

    /// Vertically tiled diff viewer state.
    pub diff: diff::DiffState,

    // Virtualized hex + ASCII editor
    hex: HexEditorState,

    // Terminal editor PTY
    pub term: TerminalSession,
}

struct PreviewCache {
    text: String,
    theme_key: (bool, Color32, Color32, Color32),
    blocks: Vec<markdown::Block>,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            cwd: String::new(),
            path_input: String::new(),
            parent: None,
            home: None,
            dirs: Vec::new(),
            files: Vec::new(),
            loading_dir: false,
            dir_error: String::new(),
            creating: None,
            new_name: String::new(),
            focus_new_name: false,
            browse_req: None,
            create_req: None,
            confirm_trash: None,
            trash_req: None,
            initialized_browser: false,
            host: None,
            seen_origin: 0,
            device_file: None,
            open_path: None,
            selected_file: None,
            mode: EditorMode::default(),
            saved_content: String::new(),
            draft: String::new(),
            loading_file: false,
            file_error: None,
            unreadable: false,
            read_req: None,
            write_req: None,
            tools: tools::Tools::default(),
            diff: diff::DiffState::default(),
            endings: Default::default(),
            history: History::default(),
            find_open: false,
            focus_text: false,
            focus_find: false,
            find_query: String::new(),
            search: Default::default(),
            active_line: 1,
            selection: (1, 1),
            wrap: true,
            font_size: DEFAULT_FONT_SIZE,
            md_cache: None,
            preview_selection: ChatSelection::default(),
            hex: HexEditorState::default(),
            term: TerminalSession::default(),
        }
    }
}

pub enum EditorEvent {
    /// The open file's content arrived.
    Loaded,
    /// The `$` command finished; it may have committed or changed something.
    ShellDone,
    CreatedFile(String),
    CreatedDir(String),
    Trashed(String),
    Saved { path: String, renamed: bool, close: bool },
}

impl EditorState {
    /// Adjust visual editor font size by `delta` points, clamped to `8.0..=24.0`.
    pub fn zoom_by(&mut self, delta: f32) {
        self.font_size = (self.font_size + delta).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    }

    /// Scale visual editor font size multiplicatively (pinch / Ctrl+scroll).
    pub fn zoom_scale(&mut self, factor: f32) {
        self.font_size = (self.font_size * factor).clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    }

    /// Reset visual editor font size to the default `13.0` pt.
    pub fn reset_zoom(&mut self) {
        self.font_size = DEFAULT_FONT_SIZE;
    }

    pub fn is_dirty(&self) -> bool {
        self.open_path.is_some()
            && if self.mode == EditorMode::Hex {
                self.hex.is_dirty()
            } else {
                self.draft != self.saved_content
            }
    }

    pub(crate) fn is_device_file(&self) -> bool {
        self.device_file.is_some()
    }

    pub(crate) fn device_writable(&self) -> bool {
        self.device_file.as_ref().is_none_or(|d| d.writable)
    }

    pub(crate) fn bind_host(&mut self, conn: &Connection) {
        self.host = conn.file_host();
        self.seen_origin = conn.origin;
    }

    pub(crate) fn on_host(&self, conn: &Connection) -> bool {
        self.open_path.is_none() || self.device_file.is_some() || self.host == conn.file_host()
    }

    /// Replies belong to one connection. A new bridge may reuse the same request IDs.
    pub(crate) fn sync_host(&mut self, conn: &Connection) {
        if self.seen_origin == conn.origin {
            return;
        }
        self.seen_origin = conn.origin;
        self.reset_for_connection();
        if self.device_file.is_some() {
            return;
        }
        if self.saving() {
            self.write_failed();
        }
        if self.loading_file {
            self.read_failed("Connection changed while loading the file".into());
        }
        if !self.on_host(conn) && !self.is_dirty() {
            self.close_file();
        }
    }

    pub fn close_file(&mut self) {
        self.host = None;
        self.device_file = None;
        self.open_path = None;
        self.clear_document();
        self.term.disconnect();
    }

    /// Drop the loaded content and any request in flight, keeping the open path.
    fn clear_document(&mut self) {
        self.read_req = None;
        self.write_req = None;
        self.endings = Default::default();
        self.saved_content.clear();
        self.draft.clear();
        self.history = Default::default();
        self.file_error = None;
        self.unreadable = false;
        self.loading_file = false;
        self.find_open = false;
        self.md_cache = None;
        self.preview_selection.clear();
        self.hex.clear();
        self.tools.clear_document();
        self.diff.clear();
        self.search = Default::default();
    }

    pub(crate) fn clear_preview_selection(&mut self) {
        self.preview_selection.clear();
    }

    /// demo: an open file without asking a bridge.
    pub(crate) fn demo_open(&mut self, path: &str, mode: EditorMode, content: &str) {
        self.initialized_browser = true;
        self.open_path = Some(path.to_owned());
        self.selected_file = Some(path.to_owned());
        self.mode = mode;
        self.load_text(content);
        self.hex.load(content.as_bytes().to_vec());
        self.loading_file = false;
    }

    /// demo: the Open-a-file card with realistic sample bridge entries.
    pub(crate) fn initialized_browser_demo(&mut self) {
        self.initialized_browser = true;
        if self.cwd.is_empty() {
            self.cwd = "~/projects/metrics-collector".into();
            self.path_input = self.cwd.clone();
            self.parent = Some("~/projects".into());
            self.home = Some("~".into());
        }
        if self.dirs.is_empty() && self.files.is_empty() {
            let entry = |name: &str, path: &str, kind| FsEntry {
                name: name.into(),
                path: format!("~/projects/metrics-collector/{path}"),
                style: ls_colors::entry(name, kind),
            };
            self.dirs = ["src", "tests", "docs"].into_iter().map(|d| entry(d, d, EntryKind::Dir)).collect();
            self.files = vec![
                entry("Cargo.toml", "Cargo.toml", EntryKind::File),
                entry("README.md", "README.md", EntryKind::File),
                entry("bench.sh", "bench.sh", EntryKind::Executable),
                entry("writer.rs", "src/db/writer.rs", EntryKind::File),
                entry("schema.sql", "src/db/schema.sql", EntryKind::File),
            ];
        }
    }

    /// Opens the name field for a new file or folder, or closes it.
    pub(crate) fn start_creating(&mut self, kind: Option<CreateKind>) {
        self.creating = kind;
        self.focus_new_name = kind.is_some();
        self.new_name.clear();
    }

    pub(crate) fn cancel_trash_confirmation(&mut self) {
        self.confirm_trash = None;
    }

    pub fn reset_for_connection(&mut self) {
        ls_colors::set_host(&Value::Null);
        self.initialized_browser = false;
        self.confirm_trash = None;
        self.trash_req = None;
        self.cwd.clear();
        self.path_input.clear();
        self.parent = None;
        self.home = None;
        self.dirs.clear();
        self.files.clear();
        self.loading_dir = false;
        self.dir_error.clear();
        self.creating = None;
        self.new_name.clear();
        self.browse_req = None;
        self.create_req = None;
        self.tools.reset_for_connection();
        self.diff.clear();
        self.term.disconnect();
    }

    fn reset_history(&mut self, text: &str) {
        self.history = History::new(text.to_owned());
    }

    fn record_edit(&mut self) {
        self.history.record(&self.draft);
    }

    pub fn can_undo(&self) -> bool {
        if self.mode == EditorMode::Hex { self.hex.can_undo() } else { self.history.can_undo() }
    }

    pub fn can_redo(&self) -> bool {
        if self.mode == EditorMode::Hex { self.hex.can_redo() } else { self.history.can_redo() }
    }

    pub fn undo(&mut self) {
        if self.mode == EditorMode::Hex {
            self.hex.undo();
        } else if let Some(text) = self.history.undo() {
            self.draft = text;
        }
    }

    pub fn redo(&mut self) {
        if self.mode == EditorMode::Hex {
            self.hex.redo();
        } else if let Some(text) = self.history.redo() {
            self.draft = text;
        }
    }

    pub fn ingest(&mut self, events: &[ClientEvent]) -> Vec<EditorEvent> {
        let mut out = Vec::new();
        for ev in events {
            self.diff.ingest(ev);
            let running = self.tools.shell_running();
            if let Some(wrap) = self.tools.ingest(ev) {
                self.wrap = wrap;
            }
            if running && !self.tools.shell_running() {
                out.push(EditorEvent::ShellDone);
            }
            match ev {
                ClientEvent::Event { event, req_id } => {
                    if let ServerEvent::Hello(h) = event {
                        ls_colors::set_host(&h.filename_colors);
                    }
                    if self.trash_req.as_ref().is_some_and(|(id, _)| Some(*id) == *req_id)
                        && let Some((_, path)) = self.trash_req.take()
                    {
                        match event {
                            ServerEvent::Other { kind, .. } if kind == "file:trashed" => out.push(EditorEvent::Trashed(path)),
                            ServerEvent::Error { message } => self.dir_error = message.clone(),
                            _ => self.dir_error = "Could not move file to Trash".into(),
                        }
                    }
                    if self.browse_req.is_some() && *req_id == self.browse_req {
                        self.browse_req = None;
                        self.loading_dir = false;
                        match event {
                            ServerEvent::Other { value, .. } => {
                                let cwd = value.get("cwd").or_else(|| value.get("path")).and_then(Value::as_str).unwrap_or("").to_owned();
                                if !cwd.is_empty() {
                                    self.cwd = cwd.clone();
                                    self.path_input = cwd;
                                }
                                self.parent = value.get("parent").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
                                self.home = value.get("home").and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
                                let err = value.get("error").and_then(Value::as_str).unwrap_or("").to_owned();
                                let has_colors = ["ezaColors", "ezaTheme", "lsColors"].iter().any(|k| value.get(*k).is_some());
                                if err.is_empty() && has_colors {
                                    ls_colors::set_host(value);
                                }
                                self.dirs = parse_entries(value.get("dirs"), true);
                                self.files = parse_entries(value.get("files"), false);
                                self.dir_error = err;
                            }
                            ServerEvent::Error { message } => {
                                self.dir_error = if message.is_empty() { "Could not list files".into() } else { message.clone() };
                            }
                            _ => {}
                        }
                    }
                    if self.create_req.is_some() && *req_id == self.create_req {
                        self.create_req = None;
                        let kind = self.creating.take();
                        match event {
                            ServerEvent::Other { value, .. } => {
                                self.new_name.clear();
                                self.dir_error.clear();
                                if let Some(p) = value.get("path").and_then(Value::as_str) {
                                    match kind {
                                        Some(CreateKind::File) => out.push(EditorEvent::CreatedFile(p.to_owned())),
                                        _ => out.push(EditorEvent::CreatedDir(p.to_owned())),
                                    }
                                }
                            }
                            ServerEvent::Error { message } => {
                                self.dir_error = if message.is_empty() { "Could not create item".into() } else { message.clone() };
                            }
                            _ => {}
                        }
                    }
                    if self.read_req.is_some() && *req_id == self.read_req {
                        match self.finish_read(event) {
                            Ok(()) => out.push(EditorEvent::Loaded),
                            Err(error) => self.read_failed(error),
                        }
                    }
                    if self.write_req.as_ref().is_some_and(|w| Some(w.id) == *req_id) {
                        out.extend(self.finish_write(event));
                    }
                }
                ClientEvent::SendFailed { req_id } => {
                    if self.trash_req.as_ref().is_some_and(|(id, _)| id == req_id) {
                        self.trash_req = None;
                        self.dir_error = "Could not reach the bridge".into();
                    }
                    if self.browse_req == Some(*req_id) {
                        self.browse_req = None;
                        self.loading_dir = false;
                        self.dir_error = "Could not reach bridge".into();
                    }
                    if self.create_req == Some(*req_id) {
                        self.create_req = None;
                        self.dir_error = "Could not reach bridge".into();
                    }
                    if self.read_req == Some(*req_id) {
                        self.read_failed("Could not reach bridge".into());
                    }
                    if self.write_req.as_ref().is_some_and(|w| w.id == *req_id) {
                        self.write_failed();
                    }
                }
                ClientEvent::State(naron_proto::ConnState::Disconnected { .. }) => {
                    if self.saving() {
                        self.write_failed();
                    } else if self.loading_file {
                        self.read_failed("Could not read file: bridge disconnected".into());
                    }
                }
                _ => {}
            }
        }
        out
    }
}

fn parse_entries(v: Option<&Value>, dirs: bool) -> Vec<FsEntry> {
    v.and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let path = item.get("path").and_then(Value::as_str)?.to_owned();
                    let name = item.get("name").and_then(Value::as_str).unwrap_or(&path).to_owned();
                    let flag = |key| item.get(key).and_then(Value::as_bool) == Some(true);
                    let kind = match () {
                        () if flag("link") => EntryKind::Link,
                        () if dirs => EntryKind::Dir,
                        () if flag("exec") => EntryKind::Executable,
                        () => EntryKind::File,
                    };
                    let style = ls_colors::entry(&name, kind);
                    Some(FsEntry { name, path, style })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn leaf_name(p: &str) -> &str {
    p.rsplit(['/', '\\']).find(|s| !s.is_empty()).unwrap_or(p)
}

fn syntax_set() -> &'static SyntaxSet {
    static SS: OnceLock<SyntaxSet> = OnceLock::new();
    SS.get_or_init(SyntaxSet::load_defaults_newlines)
}

/// Whether the editor has syntax highlighting for this file (plain text doesn't count).
pub(crate) fn has_syntax_highlighting(path: &str) -> bool {
    detect_filetype(path) != "Plain Text"
}

pub fn detect_filetype(path: &str) -> String {
    let ss = syntax_set();
    let ext = path.rsplit('.').next().unwrap_or("");
    ss.find_syntax_by_extension(ext)
        .or_else(|| ss.find_syntax_by_token(leaf_name(path)))
        .map(|s| s.name.clone())
        .unwrap_or_else(|| "Plain Text".into())
}

impl NaronApp {
    fn require_editor_host(&mut self) -> bool {
        if self.editor.on_host(&self.conn) {
            return true;
        }
        self.toast("Switch back to this file’s bridge first");
        false
    }

    pub(crate) fn open_editor_tab(&mut self, file_path: &str, mode: EditorMode) {
        self.active_tab = crate::ViewTab::Editor;
        let clean = file_path.trim();
        if !clean.is_empty() {
            self.open_editor_file(clean, mode);
        }
    }

    /// Opens a commit's `(old, new)` snapshot directly in the Editor's Diff viewer.
    pub(crate) fn open_commit_diff(
        &mut self,
        full_path: &str,
        old_label: &str,
        new_label: &str,
        old_content: &str,
        new_content: &str,
    ) {
        if self.editor.protected() {
            self.toast("Save the current file before opening another diff");
            return;
        }
        self.editor.close_file();
        crate::platform::hide_keyboard();
        self.editor.bind_host(&self.conn);
        self.editor.open_path = Some(full_path.to_owned());
        self.editor.selected_file = Some(full_path.to_owned());
        self.editor.load_text(new_content);
        self.editor.unreadable = false;
        self.editor.file_error = None;
        self.editor.mode = EditorMode::Diff;
        self.editor.diff.set_commit_diff(
            old_label.to_owned(),
            new_label.to_owned(),
            old_content.to_owned(),
            new_content.to_owned(),
        );
        self.active_tab = crate::ViewTab::Editor;
    }

    pub(crate) fn open_editor_file(&mut self, path: &str, mode: EditorMode) {
        let clean = path.trim();
        if clean.is_empty() {
            return;
        }
        if self.editor.trash_req.as_ref().is_some_and(|(_, path)| path == clean) {
            self.toast("This file is being moved to Trash");
            return;
        }
        if self.editor.open_path.as_deref() == Some(clean) && self.editor.mode == mode && self.editor.on_host(&self.conn) {
            return;
        }
        if self.editor.protected() {
            self.toast("Save the current file before opening another one");
            return;
        }
        self.editor.close_file();
        crate::platform::hide_keyboard();
        self.editor.bind_host(&self.conn);
        self.editor.open_path = Some(clean.to_owned());
        self.editor.selected_file = Some(clean.to_owned());
        self.editor.mode = mode;
        self.editor.file_error = None;
        self.record_recent_file(clean);
        self.set_editor_mode(mode);
    }

    /// Opens a document sent by another Android app (Files, Share) directly in the Editor.
    pub(crate) fn open_device_file(&mut self, file: crate::platform::DeviceFile) {
        if self.editor.protected() {
            self.toast("Save the current file before opening another one");
            return;
        }
        self.editor.close_file();
        crate::platform::hide_keyboard();
        self.active_tab = crate::ViewTab::Editor;
        let name = if file.name.trim().is_empty() { "file.txt".to_owned() } else { file.name };
        let inline = file.uri.starts_with("naron:").then(|| file.bytes.clone());
        self.editor.device_file = Some(DeviceDocument {
            uri: file.uri,
            writable: file.writable,
            inline_bytes: inline,
        });
        self.editor.open_path = Some(name.clone());
        self.editor.selected_file = None;
        if !file.error.is_empty() {
            self.editor.mode = EditorMode::Visual;
            self.editor.read_failed(file.error);
            return;
        }
        if let Ok(text) = std::str::from_utf8(&file.bytes)
            && !text.contains('\0')
        {
            self.editor.mode = if is_previewable(&name) { EditorMode::Preview } else { EditorMode::Visual };
            self.editor.load_text(text);
            self.editor.unreadable = false;
            self.editor.file_error = None;
        } else if file.bytes.len() <= hex_editor::MAX_HEX_BYTES {
            self.editor.mode = EditorMode::Hex;
            self.editor.hex.load(file.bytes);
            self.editor.unreadable = false;
            self.editor.file_error = None;
        } else {
            self.editor.mode = EditorMode::Hex;
            self.editor.read_failed(format!(
                "Binary file is too large for the hex editor (max {} MB).",
                hex_editor::MAX_HEX_BYTES / (1024 * 1024)
            ));
        }
    }

    /// Switch how the open file is edited, loading it afresh. Callers check for unsaved changes.
    fn set_editor_mode(&mut self, mode: EditorMode) {
        if self.editor.is_device_file() && mode == EditorMode::Terminal {
            self.toast("Terminal editor is only available for bridge files");
            return;
        }
        self.editor.clear_document();
        self.editor.mode = mode;
        if mode != EditorMode::Terminal {
            // Nothing to edit (or save over the file) until the read succeeds.
            self.editor.unreadable = true;
            self.reload_editor_file();
        }
    }

    /// A pick in the mode control: switching between Visual, Preview and Diff preserves the live
    /// draft; switching to/from Hex or Terminal is refused while there are unsaved changes.
    pub(crate) fn request_editor_mode(&mut self, mode: EditorMode) {
        if !self.require_editor_host() {
            return;
        }
        let is_text = |m| matches!(m, EditorMode::Visual | EditorMode::Preview | EditorMode::Diff);
        let live_toggle = is_text(self.editor.mode) && is_text(mode);
        if live_toggle && !self.editor.unreadable && !self.editor.loading_file {
            self.editor.mode = mode;
            if mode != EditorMode::Preview {
                self.editor.preview_selection.clear();
            }
            if mode == EditorMode::Diff && self.editor.tools.baseline.is_none() && !self.editor.is_device_file() {
                self.load_baseline();
            }
            return;
        }
        if self.editor.protected() {
            self.toast("Save the current file before switching editors");
        } else {
            self.set_editor_mode(mode);
        }
    }

    pub(crate) fn reload_editor_file(&mut self) {
        if !self.require_editor_host() {
            return;
        }
        if self.editor.protected() {
            self.toast("Save the current file before reloading");
            return;
        }
        if let Some(doc) = self.editor.device_file.clone() {
            let bytes = match doc.inline_bytes {
                Some(bytes) => Ok(bytes),
                None => crate::platform::read_device_file(&doc.uri),
            };
            match bytes {
                Err(err) => self.editor.read_failed(err),
                Ok(bytes) if self.editor.mode == EditorMode::Hex => {
                    if bytes.len() > hex_editor::MAX_HEX_BYTES {
                        self.editor.read_failed(format!(
                            "Too large for hex editor (max {} MB).",
                            hex_editor::MAX_HEX_BYTES / (1024 * 1024)
                        ));
                    } else {
                        self.editor.hex.load(bytes);
                        self.editor.unreadable = false;
                        self.editor.file_error = None;
                    }
                }
                Ok(bytes) => match String::from_utf8(bytes) {
                    Ok(text) if !text.contains('\0') => {
                        self.editor.load_text(&text);
                        self.editor.unreadable = false;
                        self.editor.file_error = None;
                    }
                    _ => self.editor.read_failed("Not a text file, so the visual editor cannot open it. Switch to Hex mode.".into()),
                },
            }
            return;
        }
        let Some(path) = self.editor.open_path.clone() else { return };
        if self.conn.status() != Status::Connected {
            self.editor.file_error = Some("Connect to a bridge to load this file.".into());
            return;
        }
        if self.conn.is_demo() {
            return; // demo
        }
        let cwd = self.current_cwd();
        self.editor.loading_file = true;
        self.editor.file_error = None;
        let cwd = (!cwd.is_empty()).then_some(cwd.as_str());
        let read = if self.editor.mode == EditorMode::Hex { request::file_read_bytes } else { request::file_read };
        self.editor.read_req = self.conn.send(read(&path, cwd));
        if self.editor.read_req.is_none() {
            self.editor.read_failed("Could not reach bridge".into());
        }
    }

    pub(crate) fn record_recent_file(&mut self, path: &str) {
        let clean = path.trim();
        if clean.is_empty() {
            return;
        }
        crate::settings::push_recent(&mut self.settings.recent_files, clean, 8);
        self.mark_dirty();
    }

    pub(crate) fn handle_editor_events(&mut self, events: &[ClientEvent]) {
        self.editor.sync_host(&self.conn);
        for ev in self.editor.ingest(events) {
            match ev {
                EditorEvent::CreatedFile(p) => {
                    self.toast(format!("Created {}", leaf_name(&p)));
                    let dir = self.editor.cwd.clone();
                    self.browse_editor_dir((!dir.is_empty()).then_some(dir.as_str()));
                    if self.active_tab == crate::ViewTab::Files {
                        self.open_editor_tab(&p, EditorMode::Visual);
                    }
                }
                EditorEvent::CreatedDir(p) => {
                    self.toast(format!("Created folder {}", leaf_name(&p)));
                    self.browse_editor_dir(Some(&p));
                }
                EditorEvent::Trashed(p) => {
                    if self.editor.open_path.as_deref() == Some(&p) {
                        self.close_editor();
                    }
                    self.editor.files.retain(|entry| entry.path != p);
                    if self.editor.selected_file.as_deref() == Some(&p) {
                        self.editor.selected_file = None;
                    }
                    self.settings.recent_files.retain(|path| path != &p);
                    self.mark_dirty();
                    let dir = self.editor.cwd.clone();
                    if !self.editor.loading_dir {
                        self.browse_editor_dir((!dir.is_empty()).then_some(dir.as_str()));
                    }
                    self.toast(format!("Moved {} to .naron-trash", leaf_name(&p)));
                }
                EditorEvent::Loaded => {
                    self.load_micro_config();
                    if self.editor.mode != EditorMode::Hex {
                        self.load_baseline();
                    }
                }
                EditorEvent::ShellDone => self.load_baseline(),
                EditorEvent::Saved { path: p, renamed, close } => {
                    if renamed {
                        self.record_recent_file(&p);
                        if !close && self.editor.mode != EditorMode::Hex {
                            self.load_baseline();
                        }
                    }
                    self.toast(format!("Saved {}", leaf_name(&p)));
                    self.reload_micro_config_after(&p);
                    if close && !self.editor.protected() {
                        self.close_editor();
                    }
                }
            }
        }
    }

    pub(crate) fn editor_view(&mut self, ui: &mut egui::Ui, pal: &Palette, show_native_fields: bool) {
        let connected = self.conn.status() == Status::Connected;
        if let Some(open_path) = self.editor.open_path.clone() {
            match self.editor.mode {
                EditorMode::Visual | EditorMode::Preview | EditorMode::Diff | EditorMode::Hex => {
                    self.editor_visual_view(ui, pal, &open_path, connected, show_native_fields);
                }
                EditorMode::Terminal => {
                    self.editor.preview_selection.clear();
                    self.editor_terminal_view(ui, pal, &open_path, connected, show_native_fields);
                }
            }
        } else {
            ui.add_space(terminal::KEY_H + terminal::toolbar_gap(ui.ctx()));
            let area = ui.available_rect_before_wrap();
            fx::work_surface(ui.painter(), area, pal, self.backdrop.frost(), Fx::of(ui.ctx()));
            terminal::empty_hint(ui, area, "No file open");
        }
    }

    fn editor_terminal_view(&mut self, ui: &mut egui::Ui, pal: &Palette, file_path: &str, connected: bool, show_native_fields: bool) {
        let cwd = self.current_cwd();
        let target = self.settings.active().ws_target();
        let editor = (self.settings.editor_pref != "auto").then(|| self.settings.editor_pref.clone());
        let kind = PtyKind::Editor { file: file_path.to_owned(), editor };
        self.editor.term.editor_pref.clone_from(&self.settings.editor_pref);
        self.editor.term.frost = self.backdrop.frost();
        if connected {
            self.editor.term.ensure(self.conn.origin, &target, kind.clone(), self.settings.agent, &cwd, ui.ctx());
        }
        let (act, restart) = self.editor.term.show(
            ui,
            pal,
            &kind,
            self.settings.agent,
            connected,
            show_native_fields,
            "editor-term",
            |_| (),
        );
        if restart && connected {
            self.editor.term.restart(
                self.conn.origin,
                &target,
                kind,
                self.settings.agent,
                &cwd,
                ui.ctx(),
            );
        }
        match act {
            Some(TerminalAction::CloseEditor) => self.close_editor(),
            Some(TerminalAction::SwitchEditor(mode)) => self.set_editor_mode(mode),
            Some(TerminalAction::OpenEditorSettings) => self.open_settings(SettingsTab::Editor),
            _ => {}
        }
    }

    fn editor_visual_view(
        &mut self,
        ui: &mut egui::Ui,
        pal: &Palette,
        file_path: &str,
        connected: bool,
        show_native_fields: bool,
    ) {
        let file_name = leaf_name(file_path).to_owned();
        let device = self.editor.is_device_file();
        let writable = self.editor.device_writable();
        let can_save = if device { writable } else { connected };
        let can_reload = if device {
            self.editor.device_file.as_ref().is_some_and(|d| d.inline_bytes.is_none())
        } else {
            connected
        };
        let hex = self.editor.mode == EditorMode::Hex;
        let preview = self.editor.mode == EditorMode::Preview;
        let diff_mode = self.editor.mode == EditorMode::Diff;
        let can_preview = is_previewable(file_path);
        let dirty = self.editor.is_dirty();
        let loading = self.editor.loading_file;
        // Nothing to edit, and typing then saving would overwrite the file.
        let locked = loading || self.editor.unreadable;
        let saving = self.editor.saving();

        let mut want_close = false;
        let mut want_mode = None;
        let mut want_reload = false;
        let mut want_save = false;
        let mut want_link = false;
        let mut want_open = false;

        let total_lines = self.editor.draft.split('\n').count().max(1);
        if self.editor.active_line == 0 || self.editor.active_line > total_lines {
            self.editor.active_line = 1;
        }
        // Keys come through `keyboard::shortcut`; only egui's own pinch is read here.
        if !locked && !preview {
            let zoom = ui.input(|i| i.zoom_delta());
            if (zoom - 1.0).abs() > 0.01 {
                self.editor.zoom_scale(zoom);
            }
        }

        // `.tui-toolbar` in VisualEditorView.tsx shares the terminal controls.
        let save_label = if saving {
            "Saving…"
        } else if device && !writable {
            "Read-only"
        } else if dirty {
            "Save"
        } else {
            "Saved"
        };
        let save = TuiKey::new(save_label, KeyLook::Agent)
            .enabled(can_save && !loading && !saving && dirty);
        want_save |= terminal::toolbar(
            ui,
            "visual-editor",
            terminal::SEG_H,
            0.0,
            |ui| {
                if TuiKey::new("Close", KeyLook::Agent)
                    .icon(Icon::Close, 13.0)
                    .show(ui, pal)
                    .clicked()
                {
                    want_close = true;
                }
                if TuiKey::new("Open", KeyLook::Tone(Tone::Read))
                    .icon(Icon::Folder, 13.0)
                    .show(ui, pal)
                    .on_hover_text("Open another file (Ctrl+O)")
                    .clicked()
                {
                    want_open = true;
                }
                want_mode = mode_switch(ui, pal, self.editor.mode, can_preview, !device);
                let badge = if dirty {
                    format!("{file_name} ●")
                } else {
                    file_name.clone()
                };
                TuiKey::new(&badge, KeyLook::Tone(Tone::Edit))
                    .filename_color(filename(&file_name, pal))
                    .static_label()
                    .max_width(190.0)
                    .show(ui, pal)
                    .on_hover_text(file_path);
                let toggle = |active| {
                    if active {
                        KeyLook::Agent
                    } else {
                        KeyLook::Tone(Tone::Read)
                    }
                };
                if diff_mode {
                    let has_head = self.editor.tools.baseline.is_some();
                    if has_head
                        && TuiKey::new("HEAD", toggle(self.editor.diff.source == diff::DiffSource::Auto))
                            .show(ui, pal)
                            .on_hover_text("Compare against git HEAD")
                            .clicked()
                    {
                        self.editor.diff.source = diff::DiffSource::Auto;
                        self.editor.diff.picker_open = false;
                    }
                    let saved_active = self.editor.diff.source == diff::DiffSource::Saved
                        || (!has_head && self.editor.diff.source == diff::DiffSource::Auto);
                    if TuiKey::new("Disk", toggle(saved_active))
                        .show(ui, pal)
                        .on_hover_text("Compare against last saved file on disk")
                        .clicked()
                    {
                        self.editor.diff.source = diff::DiffSource::Saved;
                        self.editor.diff.picker_open = false;
                    }
                    if !device {
                        let cmp_active = self.editor.diff.picker_open
                            || matches!(self.editor.diff.source, diff::DiffSource::File(_));
                        let cmp_label = match &self.editor.diff.source {
                            diff::DiffSource::File(p) => format!("vs {}", leaf_name(p)),
                            _ => "Compare…".into(),
                        };
                        if TuiKey::new(&cmp_label, toggle(cmp_active))
                            .max_width(150.0)
                            .show(ui, pal)
                            .on_hover_text("Compare against another file")
                            .clicked()
                        {
                            self.editor.diff.picker_open = !self.editor.diff.picker_open;
                            if self.editor.diff.picker_open {
                                self.editor.diff.focus_picker = true;
                            }
                        }
                    }
                    let has_hunks = self.editor.diff.doc.as_ref().is_some_and(|d| !d.is_unchanged());
                    if TuiKey::new("↑ Hunk", KeyLook::Tone(Tone::Read))
                        .enabled(has_hunks)
                        .show(ui, pal)
                        .on_hover_text("Previous change")
                        .clicked()
                    {
                        self.editor.diff.step_hunk(false);
                    }
                    if TuiKey::new("↓ Hunk", KeyLook::Tone(Tone::Read))
                        .enabled(has_hunks)
                        .show(ui, pal)
                        .on_hover_text("Next change")
                        .clicked()
                    {
                        self.editor.diff.step_hunk(true);
                    }
                    let has_folds = self.editor.diff.doc.as_ref().is_some_and(|d| !d.folds().is_empty());
                    if has_folds {
                        let expanded = self.editor.diff.doc.as_ref().is_some_and(diff::document::DiffDocument::all_expanded);
                        let label = if expanded { "Fold" } else { "Expand" };
                        if TuiKey::new(label, toggle(expanded))
                            .show(ui, pal)
                            .on_hover_text(if expanded { "Collapse unchanged lines" } else { "Show all unchanged lines" })
                            .clicked()
                            && let Some(doc) = self.editor.diff.doc.as_mut()
                        {
                            if expanded {
                                doc.collapse_all();
                            } else {
                                doc.expand_all();
                            }
                        }
                    }
                    for (label, kind) in [("> Cmd", tools::BarKind::Command), ("$ Shell", tools::BarKind::Shell)] {
                        if device && kind == tools::BarKind::Shell {
                            continue;
                        }
                        if TuiKey::new(label, toggle(self.editor.tools.is_open(kind))).show(ui, pal).clicked() {
                            self.editor.tools.toggle_bar(kind);
                        }
                    }
                    if TuiKey::new("A−", KeyLook::Tone(Tone::Read))
                        .show(ui, pal)
                        .on_hover_text("Zoom out diff text")
                        .clicked()
                    {
                        self.editor.zoom_by(-1.0);
                    }
                    if (self.editor.font_size - DEFAULT_FONT_SIZE).abs() > 0.25 {
                        let pct = format!(
                            "{}%",
                            ((self.editor.font_size / DEFAULT_FONT_SIZE) * 100.0).round() as i32
                        );
                        if TuiKey::new(&pct, KeyLook::Agent)
                            .show(ui, pal)
                            .on_hover_text("Reset editor zoom to 100%")
                            .clicked()
                        {
                            self.editor.reset_zoom();
                        }
                    }
                    if TuiKey::new("A+", KeyLook::Tone(Tone::Read))
                        .show(ui, pal)
                        .on_hover_text("Zoom in diff text")
                        .clicked()
                    {
                        self.editor.zoom_by(1.0);
                    }
                } else if !preview {
                    if !hex
                        && TuiKey::new("Find", toggle(self.editor.find_open))
                            .show(ui, pal)
                            .clicked()
                    {
                        self.editor.toggle_find();
                    }
                    for (label, kind) in [("> Cmd", tools::BarKind::Command), ("$ Shell", tools::BarKind::Shell)] {
                        if device && kind == tools::BarKind::Shell {
                            continue;
                        }
                        if TuiKey::new(label, toggle(self.editor.tools.is_open(kind))).show(ui, pal).clicked() {
                            self.editor.tools.toggle_bar(kind);
                        }
                    }
                    if TuiKey::new("Keys", toggle(self.editor.tools.help_open()))
                        .show(ui, pal)
                        .on_hover_text("Commands and hardware keys (Ctrl+G)")
                        .clicked()
                    {
                        self.micro_action(ui.ctx(), micro::MicroAction::ToggleHelp);
                    }
                    if !hex && !device {
                        let label = format!("Link {}", lines::line_label(self.editor.selected_lines()));
                        if TuiKey::new(&label, KeyLook::Tone(Tone::Search))
                            .enabled(!locked)
                            .show(ui, pal)
                            .on_hover_text("Add the selected lines to the chat draft")
                            .clicked()
                        {
                            want_link = true;
                        }
                    }
                    if TuiKey::new("Undo", KeyLook::Tone(Tone::Web))
                        .enabled(!locked && self.editor.can_undo())
                        .show(ui, pal)
                        .clicked()
                    {
                        self.editor.undo();
                    }
                    if TuiKey::new("Redo", KeyLook::Tone(Tone::Web))
                        .enabled(!locked && self.editor.can_redo())
                        .show(ui, pal)
                        .clicked()
                    {
                        self.editor.redo();
                    }
                    if !hex {
                        use micro::MicroAction as A;
                        for (label, action, tip) in [
                            ("Indent", A::IndentLine, "Indent the active line"),
                            ("Dedent", A::OutdentLine, "Dedent the active line"),
                            ("Dup", A::DuplicateLine, "Duplicate the active line (Ctrl+D)"),
                        ] {
                            if TuiKey::new(label, KeyLook::Tone(Tone::Other)).enabled(!locked).show(ui, pal).on_hover_text(tip).clicked() {
                                self.micro_action(ui.ctx(), action);
                            }
                        }
                        if TuiKey::new("Wrap", toggle(self.editor.wrap))
                            .show(ui, pal)
                            .clicked()
                        {
                            self.editor.wrap = !self.editor.wrap;
                        }
                    }
                    // Editor font zoom controls (A− / size% / A+)
                    if TuiKey::new("A−", KeyLook::Tone(Tone::Read))
                        .show(ui, pal)
                        .on_hover_text("Zoom out editor text")
                        .clicked()
                    {
                        self.editor.zoom_by(-1.0);
                    }
                    if (self.editor.font_size - DEFAULT_FONT_SIZE).abs() > 0.25 {
                        let pct = format!(
                            "{}%",
                            ((self.editor.font_size / DEFAULT_FONT_SIZE) * 100.0).round() as i32
                        );
                        if TuiKey::new(&pct, KeyLook::Agent)
                            .show(ui, pal)
                            .on_hover_text("Reset editor zoom to 100%")
                            .clicked()
                        {
                            self.editor.reset_zoom();
                        }
                    }
                    if TuiKey::new("A+", KeyLook::Tone(Tone::Read))
                        .show(ui, pal)
                        .on_hover_text("Zoom in editor text")
                        .clicked()
                    {
                        self.editor.zoom_by(1.0);
                    }
                }
                if TuiKey::new("Reload", KeyLook::Tone(Tone::Edit))
                    .enabled(!loading && !saving && !dirty && can_reload)
                    .show(ui, pal)
                    .clicked()
                {
                    want_reload = true;
                }
                if save.show(ui, pal).clicked() {
                    want_save = true;
                }
            },
            |_| false,
        );

        let compact = crate::layout::is_compact(ui.ctx());
        let gap = terminal::toolbar_gap(ui.ctx());
        ui.add_space(gap);

        // 2. Find & Go-to-line bar (.ve-findbar)
        if !preview && !diff_mode && self.editor.find_open {
            self.editor.search.refresh(&self.editor.draft, &self.editor.find_query, total_lines);
            bars::bar_card(ui, pal, |ui| {
                let count = self.editor.search.count_label();
                let has_matches = self.editor.search.hit().is_some();
                let prev = TuiKey::new("↑", KeyLook::Tone(Tone::Read)).enabled(has_matches);
                let next = TuiKey::new("↓", KeyLook::Tone(Tone::Read)).enabled(has_matches);
                let close = TuiKey::new("", KeyLook::Tone(Tone::Other)).icon(Icon::Close, 13.0);
                let count_w = if count.is_empty() { 0.0 } else { ui.fonts_mut(|f| f.layout_no_wrap(count.clone(), FontId::monospace(11.0), pal.text_secondary)).size().x + 6.0 };
                let controls_w = prev.width(ui) + next.width(ui) + close.width(ui) + 3.0 * 6.0 + count_w;
                ui.horizontal(|ui| {
                    let (sr, _) = ui.allocate_exact_size(vec2(16.0, 30.0), Sense::hover());
                    style::paint_icon(ui.painter(), Icon::Search, sr.center(), 13.0, pal.text_muted);
                    let avail = (ui.available_width() - controls_w - 6.0).max(80.0);
                    if show_native_fields {
                        let opts = TextFieldOptions {
                            hint: "Find or :line",
                            request_focus: std::mem::take(&mut self.editor.focus_find),
                            kind: FieldKind::Url,
                            accent: pal.agent[1],
                            font_size: 13.0,
                            ..Default::default()
                        };
                        let out = ui
                            .allocate_ui_with_layout(vec2(avail, 30.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                field_box(ui, false, pal, |ui| text_field(ui, "editor-find", &mut self.editor.find_query, &opts))
                            })
                            .inner;
                        if out.changed {
                            self.editor.find_first();
                            ui.ctx().request_repaint();
                        } else if out.submitted {
                            self.editor.step_match(true);
                        }
                    } else {
                        let _ = ui.allocate_exact_size(vec2(avail, 30.0), Sense::hover());
                    }
                    if !count.is_empty() {
                        ui.label(RichText::new(count).size(11.0).monospace().color(pal.text_secondary));
                    }
                    if prev.show(ui, pal).on_hover_text("Previous match").clicked() {
                        self.editor.step_match(false);
                    }
                    if next.show(ui, pal).on_hover_text("Next match").clicked() {
                        self.editor.step_match(true);
                    }
                    if close.show(ui, pal).on_hover_text("Close find").clicked() {
                        self.editor.toggle_find();
                    }
                });
                if let Some((ln, col, snippet)) = self.editor.search.hit() {
                    ui.add(egui::Label::new(RichText::new(format!("Ln {ln}, Col {col}: {snippet}")).size(11.0).monospace().color(pal.ink)).truncate());
                }
            });
            ui.add_space(gap);
        } else {
            self.editor.search.release_results();
        }

        if diff_mode {
            self.diff_compare_bar(ui, pal, show_native_fields, gap);
        }

        if !preview {
            self.editor_bars(ui, pal, show_native_fields, gap);
        }

        // 3. Error / warning banner (styled like the bridge connection-lost banner)
        if let Some(err) = self.editor.file_error.clone() {
            let retry = error_banner(ui, pal, &err, connected, |ui| {
                let free = connected && !dirty && !saving;
                if !hex && is_not_text_error(&err) && button(ui, ButtonKind::Primary, None, "Open in hex editor", pal, free).clicked() {
                    want_mode = Some(EditorMode::Hex);
                }
                if button(ui, ButtonKind::Ghost, None, "Open in terminal editor", pal, free).clicked() {
                    want_mode = Some(EditorMode::Terminal);
                }
            });
            want_reload |= retry;
            ui.add_space(gap);
        }

        // 4. Main editor surface (.visual-editor-surface with line numbers + focused-line orbital prompt aura)
        let footer_h = if compact { 28.0 } else { 38.0 };
        let footer_gap = if compact { 4.0 } else { 8.0 };
        let surface_h = (ui.available_height() - footer_h - footer_gap - 2.0).max(12.0);
        let gutter_bg = pal.surface;
        let text_col = pal.text;
        #[cfg(not(target_os = "android"))]
        let active_line = self.editor.active_line;
        let font_size = self.editor.font_size;

        let surface = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), surface_h));
        fx::work_surface(
            ui.painter(),
            surface,
            pal,
            self.backdrop.frost(),
            Fx::of(ui.ctx()),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(surface.shrink(1.0)), |ui| {
                let inner_h = surface_h - 2.0;
            ui.set_clip_rect(surface.shrink(1.0));
                if loading {
                egui::Frame::new()
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.allocate_ui(
                            vec2(ui.available_width(), (inner_h - 20.0).max(0.0)),
                            |ui| {
                                ui.label(
                                    RichText::new(format!("Loading {file_name}…"))
                                        .size(13.0)
                                        .color(pal.text_muted),
                                );
                            },
                        );
                    });
                } else if preview && !self.editor.unreadable {
                    let theme_key = (pal.light, pal.text, pal.agent[0], pal.agent[1]);
                let stale = self
                    .editor
                    .md_cache
                    .as_ref()
                    .is_none_or(|c| c.text != self.editor.draft || c.theme_key != theme_key);
                    if stale {
                        self.editor.md_cache = Some(PreviewCache {
                            text: self.editor.draft.clone(),
                            theme_key,
                            blocks: markdown::parse(&self.editor.draft, true, pal),
                        });
                    }
                    self.editor.preview_selection.begin_frame(surface);
                    let avail_w = ui.available_width();
                    let col_w = avail_w.min(780.0);
                    let side_pad = ((avail_w - col_w) / 2.0).max(0.0);
                    egui::ScrollArea::vertical()
                        .id_salt("editor-preview-scroll")
                        .max_height(inner_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::Frame::new()
                                .inner_margin(egui::Margin {
                                    left: (side_pad + 14.0).round() as i8,
                                    right: (side_pad + 14.0).round() as i8,
                                    top: if compact { 6 } else { 12 },
                                    bottom: if compact { 8 } else { 16 },
                                })
                                .show(ui, |ui| {
                                    ui.set_width((col_w - 28.0).max(120.0));
                                    if let Some(cache) = &self.editor.md_cache {
                                        if cache.blocks.is_empty() {
                                            ui.label(RichText::new("Empty document").size(13.0).color(pal.text_muted));
                                        } else {
                                            let file = self.editor.open_path.as_deref().unwrap_or_default();
                                            crate::images::set_base(ui.ctx(), file.rsplit_once(['/', '\\']).map_or("", |(dir, _)| dir));
                                            markdown::show(ui, pal, &cache.blocks, MessageKey::Sent(0), &mut self.editor.preview_selection);
                                        }
                                    }
                                });
                        });
                    let sel_out = self.editor.preview_selection.finish_frame(ui.ctx(), pal, show_native_fields);
                    if sel_out.copied {
                        self.toast("Copied");
                    }
                } else if diff_mode && !self.editor.unreadable {
                    diff::view::show_vertical(
                        ui,
                        &mut self.editor.diff,
                        file_path,
                        self.editor.tools.baseline.as_deref(),
                        &self.editor.saved_content,
                        &self.editor.draft,
                        dirty,
                        font_size,
                        pal,
                    );
                } else if hex && !self.editor.unreadable {
                    self.editor.hex.show(ui, pal, inner_h, font_size, show_native_fields, locked);
                } else if show_native_fields && !self.editor.unreadable {
                    let marks = self.editor.tools.marks(&self.editor.saved_content, &self.editor.draft).to_vec();
                    let opts = TextFieldOptions {
                        hint: "Empty file",
                        code: Some(CodeExtras {
                            marks: &marks,
                            mark_colours: tools::mark_colours(pal),
                            auto_indent: self.editor.tools.settings.autoindent,
                            reveal: self.editor.tools.reveal.take(),
                        }),
                        request_focus: std::mem::take(&mut self.editor.focus_text),
                        kind: FieldKind::Code,
                        multiline: true,
                        min_rows: 8,
                        max_rows: 200,
                        fixed_height: Some((inner_h - if cfg!(target_os = "android") { 0.0 } else { 4.0 }).max(1.0)),
                        font_size,
                        wrap: self.editor.wrap,
                        gutter: Some((gutter_bg, (pal.corners.card - 1.0).max(0.0))),
                        text_colour: text_col,
                        hint_colour: pal.text_muted,
                        accent: pal.agent[1],
                    };
                    // On Android, NaronCodeEditText draws its own scroll-locked gutter & orbital focused-line effect flush on the left.
                    #[cfg(target_os = "android")]
                    let out = egui::Frame::new()
                        .inner_margin(egui::Margin { left: 0, right: 4, top: 0, bottom: 0 })
                        .show(ui, |ui| text_field(ui, "editor-code-body", &mut self.editor.draft, &opts))
                        .inner;
                    #[cfg(not(target_os = "android"))]
                    let out = egui::ScrollArea::new([!self.editor.wrap, true])
                        .id_salt("editor-code-scroll")
                        .max_height(inner_h)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                if let Some(ln) = paint_gutter(ui, pal, total_lines, active_line, font_size, gutter_bg, &marks) {
                                    self.editor.active_line = ln;
                                }
                                egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 8)).show(ui, |ui| {
                                    paint_focused_line_effect(ui, pal, active_line, font_size);
                                    text_field(ui, "editor-code-body", &mut self.editor.draft, &opts)
                                }).inner
                            }).inner
                        })
                        .inner;
                    if let Some(lines) = out.cursor_lines {
                        self.editor.active_line = lines.0.clamp(1, total_lines);
                        self.editor.selection = lines;
                    }
                    if let Some(factor) = out.zoom {
                        self.editor.zoom_scale(factor);
                        ui.ctx().request_repaint();
                    }
                    if out.changed {
                        self.editor.record_edit();
                    }
                } else {
                    let _ = ui.allocate_exact_size(vec2(ui.available_width(), inner_h), Sense::hover());
                }
            });

        // 5. Floating glass status bar footer (reuses Naron's glass + ribbons + sheen + edge_ring effect)
        ui.add_space(footer_gap);
        let filetype = if hex { hex_filetype(file_path) } else { detect_filetype(file_path) };
        let bracket_info = matching_bracket_line(&self.editor.draft, self.editor.active_line);
        let zoomed = (self.editor.font_size - DEFAULT_FONT_SIZE).abs() > 0.25;
        let zoom_pct = ((self.editor.font_size / DEFAULT_FONT_SIZE) * 100.0).round() as i32;
        let (bar_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), footer_h), Sense::hover());
        let tokens = fx::Tokens::from_palette(pal);
        let env = fx::Env {
            t: &tokens, frost: self.backdrop.frost(), busy: saving || loading,
            launching: false, fx: Fx::of(ui.ctx()),
        };
        let painter = ui.painter().with_clip_rect(ui.ctx().content_rect());
        fx::composer(&painter, bar_rect, &env, (dirty || saving).then_some(pal.agent_line));

        let inner_bar = bar_rect.shrink2(vec2(10.0, if compact { 2.0 } else { 4.0 }));
        let mut bar_ui = ui.new_child(egui::UiBuilder::new().max_rect(inner_bar).layout(egui::Layout::left_to_right(egui::Align::Center)));
        egui::ScrollArea::horizontal()
            .id_salt("editor-statusbar-scroll")
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(&mut bar_ui, |ui| {
                ui.set_min_height(inner_bar.height());
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 0.0);

                    // Filetype pill (agent-tinted soft badge)
                    status_pill(ui, &filetype, pal.soft(), pal.ink, Some(fade(pal.agent[1], 0.32)), false);

                    if preview {
                        let pv_col = pal.tone(Tone::Read);
                        status_pill(ui, "Preview", fade(pv_col, 0.16), pv_col, Some(fade(pv_col, 0.36)), false);
                    } else if diff_mode {
                        let df_col = pal.tone(Tone::Read);
                        status_pill(ui, "Diff", fade(df_col, 0.16), df_col, Some(fade(df_col, 0.36)), false);
                        let src_label = diff::view::source_pill_label(
                            &self.editor.diff,
                            self.editor.tools.baseline.is_some(),
                        );
                        status_pill(ui, &src_label, fade(pal.surface, 0.72), pal.text_secondary, Some(pal.border), true);
                        if let Some(doc) = &self.editor.diff.doc {
                            if doc.is_unchanged() {
                                status_pill(ui, "Unchanged", fade(pal.surface, 0.55), pal.text_muted, Some(pal.border), false);
                            } else {
                                if doc.insertions() > 0 {
                                    status_pill(
                                        ui,
                                        &format!("+{}", doc.insertions()),
                                        fade(pal.success, 0.14),
                                        pal.success,
                                        Some(fade(pal.success, 0.36)),
                                        true,
                                    );
                                }
                                if doc.deletions() > 0 {
                                    status_pill(
                                        ui,
                                        &format!("-{}", doc.deletions()),
                                        fade(pal.danger, 0.14),
                                        pal.danger,
                                        Some(fade(pal.danger, 0.36)),
                                        true,
                                    );
                                }
                            }
                        }
                        if zoomed
                            && status_pill_button(
                                ui,
                                &format!("{zoom_pct}%"),
                                pal.soft(),
                                pal.ink,
                                Some(fade(pal.agent[0], 0.42)),
                                true,
                                "Reset editor zoom to 100%",
                            )
                            .clicked()
                        {
                            self.editor.reset_zoom();
                        }
                    } else if hex {
                        let len_text = format!("{} B", self.editor.hex.bytes.len());
                        status_pill(ui, &len_text, fade(pal.surface, 0.72), pal.text_secondary, Some(pal.border), true);
                        if !self.editor.hex.bytes.is_empty() {
                            let off_text = format!("Offset 0x{:04X}", self.editor.hex.cursor);
                            status_pill(ui, &off_text, fade(pal.surface, 0.72), pal.text_secondary, Some(pal.border), true);
                        }
                        if zoomed
                            && status_pill_button(
                                ui,
                                &format!("{zoom_pct}%"),
                                pal.soft(),
                                pal.ink,
                                Some(fade(pal.agent[0], 0.42)),
                                true,
                                "Reset editor zoom to 100%",
                            )
                            .clicked()
                        {
                            self.editor.reset_zoom();
                        }
                    } else {
                        // Line counter pill
                        let ln_text = format!("Ln {}/{}", self.editor.active_line, total_lines);
                        status_pill(ui, &ln_text, fade(pal.surface, 0.72), pal.text_secondary, Some(pal.border), true);

                        // Matching bracket pill
                        if let Some((ch, match_ln)) = bracket_info {
                            let br_col = pal.tone(Tone::Search);
                            status_pill(ui, &format!("{ch}→L{match_ln}"), fade(br_col, 0.14), br_col, Some(fade(br_col, 0.34)), true);
                        }

                        // Interactive Wrap pill
                        let wrap_col = pal.tone(Tone::Read);
                        let (wrap_bg, wrap_fg, wrap_bd) = if self.editor.wrap {
                            (fade(wrap_col, 0.18), wrap_col, Some(fade(wrap_col, 0.40)))
                        } else {
                            (fade(pal.surface, 0.55), pal.text_muted, Some(pal.border))
                        };
                        if status_pill_button(ui, "Wrap", wrap_bg, wrap_fg, wrap_bd, true, "Toggle line wrap").clicked() {
                            self.editor.wrap = !self.editor.wrap;
                        }

                        // Interactive Zoom pill when zoomed (tap to reset to 100%)
                        if zoomed
                            && status_pill_button(
                                ui,
                                &format!("{zoom_pct}%"),
                                pal.soft(),
                                pal.ink,
                                Some(fade(pal.agent[0], 0.42)),
                                true,
                                "Reset editor zoom to 100%",
                            )
                            .clicked()
                        {
                            self.editor.reset_zoom();
                        }
                    }

                    // Live status dot + Saved/Modified/Saving/Read-only pill
                    let (status_label, status_col, status_bg) = if saving {
                        ("Saving…", pal.agent[0], fade(pal.agent[0], 0.16))
                    } else if device && !writable {
                        ("Read-only", pal.text_muted, fade(pal.surface, 0.55))
                    } else if dirty {
                        ("● Modified", pal.agent[0], fade(pal.agent[0], 0.14))
                    } else {
                        ("Saved", pal.text_muted, fade(pal.surface, 0.55))
                    };
                    status_pill(
                        ui,
                        status_label,
                        status_bg,
                        status_col,
                        Some(if dirty || saving {
                            fade(pal.agent[0], 0.36)
                        } else {
                            pal.border
                        }),
                        false,
                    );

                    // Path label on the right
                    ui.add_space(2.0);
                    ui.add(
                        egui::Label::new(
                            RichText::new(file_path)
                                .size(11.0)
                                .monospace()
                                .color(pal.text_muted),
                        )
                        .truncate(),
                    )
                        .on_hover_text(file_path);
                });
            });

        if want_close {
            self.close_editor();
        } else if let Some(mode) = want_mode {
            self.request_editor_mode(mode);
        } else if want_reload {
            self.reload_editor_file();
        } else if want_save && dirty {
            self.save_editor_file();
        } else if want_open {
            self.micro_action(ui.ctx(), micro::MicroAction::OpenFile);
        } else if want_link && let Some(problem) = self.link_lines_to_chat(None) {
            self.toast(problem);
        }
    }
}

#[cfg(not(target_os = "android"))]
/// Paints the same orbital prompt aura used in the terminal behind the editor's focused line.
fn paint_focused_line_effect(ui: &egui::Ui, pal: &Palette, active_line: usize, font_size: f32) {
    let area = ui.available_rect_before_wrap();
    if area.width() <= 8.0 {
        return;
    }
    let font = FontId::monospace(font_size);
    let row_h = ui.fonts_mut(|f| f.row_height(&font)).max(12.0);
    let y0 = ui.cursor().top() + (active_line.saturating_sub(1) as f32) * row_h;
    let band = Rect::from_min_max(
        pos2(area.left() - 4.0, y0 - 1.5),
        pos2(area.right() + 4.0, y0 + row_h + 1.5),
    );
    let clip_rect = ui.clip_rect();
    let visible = band.intersect(clip_rect);
    if visible.height() > 2.0 && visible.width() > 4.0 {
        let fx = Fx::of(ui.ctx());
        let painter = ui.painter().with_clip_rect(clip_rect);
        fx::selected_line::paint_selected_line(&painter, band, pal, fx, None);
        fx.animate(ui.ctx());
    }
}

fn status_pill(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32, border: Option<Color32>, mono: bool) {
    let style = TextStyle::new(if mono { Family::Mono } else { Family::Sans }, Weight::W600, 11.0);
    let g = style.galley(ui, text, fg);
    let (rect, _) = ui.allocate_exact_size(vec2(g.size().x + 14.0, 22.0), Sense::hover());
    let radius = rect.height() / 2.0;
    ui.painter().rect_filled(rect, radius, bg);
    if let Some(bc) = border {
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, bc), egui::StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - g.size() / 2.0, g, fg);
}

fn status_pill_button(ui: &mut egui::Ui, text: &str, bg: Color32, fg: Color32, border: Option<Color32>, mono: bool, tip: &str) -> egui::Response {
    let style = TextStyle::new(if mono { Family::Mono } else { Family::Sans }, Weight::W600, 11.0);
    let g = style.galley(ui, text, fg);
    let (rect, resp) = ui.allocate_exact_size(vec2(g.size().x + 14.0, 22.0), Sense::click());
    let radius = rect.height() / 2.0;
    let fill = if resp.hovered() { theme::lerp(bg, fg, 0.14) } else { bg };
    ui.painter().rect_filled(rect, radius, fill);
    if let Some(bc) = border {
        ui.painter().rect_stroke(rect, radius, Stroke::new(1.0, bc), egui::StrokeKind::Inside);
    }
    ui.painter().galley(rect.center() - g.size() / 2.0, g, fg);
    resp.on_hover_text(tip)
}

#[cfg(not(target_os = "android"))]
/// `.ve-gutter`: right-aligned line number column with `.is-current` bold `--agent-ink` highlight.
fn paint_gutter(ui: &mut egui::Ui, pal: &Palette, lines: usize, active_line: usize, font_size: f32, bg: Color32, marks: &[u8]) -> Option<usize> {
    let shown = lines.clamp(1, MAX_HIGHLIGHT_LINES);
    let mut job = egui::text::LayoutJob::default();
    let normal = TextFormat { font_id: FontId::monospace(font_size), color: pal.text_muted, ..Default::default() };
    let current = TextFormat { font_id: crate::fonts::mono(Weight::W700, font_size), color: pal.ink, ..Default::default() };
    for n in 1..=shown {
        let fmt = if n == active_line { current.clone() } else { normal.clone() };
        let s = if n < shown { format!("{n:>4}\n") } else { format!("{n:>4}") };
        job.append(&s, 0.0, fmt);
    }
    let min_w = (font_size * 2.65).max(34.0);
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new().inner_margin(egui::Margin { left: 4, right: 6, top: 8, bottom: 8 }).show(ui, |ui| {
        ui.set_min_width(min_w);
        ui.add(egui::Label::new(job).selectable(false))
    });
    let rect = inner.response.rect;
    let column = Rect::from_x_y_ranges(rect.x_range(), ui.clip_rect().y_range());
    let radius = (pal.corners.card as u8).saturating_sub(1);
    let mut shapes = vec![
        // The column follows the editor surface: its full height, with its rounded corners.
        Shape::rect_filled(column, CornerRadius { nw: radius, sw: radius, ne: 0, se: 0 }, bg),
        Shape::line_segment([column.right_top(), column.right_bottom()], Stroke::new(1.0, pal.border)),
    ];
    let row_h = (rect.height() - 16.0).max(1.0) / shown as f32;
    for (row, &mark) in marks.iter().take(shown).enumerate() {
        if let Some(colour) = tools::mark_colour(pal, mark) {
            let top = rect.top() + 8.0 + row as f32 * row_h;
            // A deletion has no line of its own: a short tick under the one above it.
            let y = if mark == lines::mark::DELETED_BELOW { top + row_h - 2.0..=top + row_h + 1.0 } else { top..=top + row_h };
            shapes.push(Shape::rect_filled(Rect::from_x_y_ranges(column.right() - 3.0..=column.right(), y), 0.0, colour));
        }
    }
    ui.painter().set(slot, Shape::Vec(shapes));
    let resp = ui.interact(rect, ui.scope_id().with("ve-gutter"), Sense::click());
    if resp.clicked()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let content_top = rect.top() + 8.0;
        let idx = ((pos.y - content_top) / row_h).floor().max(0.0) as usize;
        return Some((idx + 1).clamp(1, shown));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_filetype_and_error_helpers() {
        assert_eq!(hex_filetype("/a.b/photo.png"), "png");
        assert_eq!(hex_filetype("/a.b/.profile"), "Binary");
        assert!(is_too_large_error("File too large for hex editor (3000 KB, max 2 MB)"));
        assert!(is_not_text_error("Not a UTF-8 text file, so the editor cannot open it."));
    }

    #[test]
    fn undo_redo_tracks_edits_cleanly() {
        let mut ed = EditorState {
            open_path: Some("a.rs".into()),
            saved_content: "v0".into(),
            draft: "v0".into(),
            ..Default::default()
        };
        ed.reset_history("v0");
        ed.draft = "v1".into();
        ed.record_edit();
        ed.draft = "v2".into();
        ed.record_edit();
        assert!(ed.is_dirty());
        ed.undo();
        assert_eq!(ed.draft, "v1");
        ed.undo();
        assert_eq!(ed.draft, "v0");
        assert!(!ed.is_dirty());
        ed.redo();
        assert_eq!(ed.draft, "v1");
    }

    #[test]
    fn find_matches_returns_line_and_col() {
        let hits = find_matches("İ🪐XX", "x");
        assert_eq!((hits[0].1, hits[1].1), (3, 4));
        let hits = find_matches("alpha beta\ngamma BETA\n", "beta");
        assert_eq!(hits.len(), 2);
        assert_eq!((hits[0].0, hits[0].1), (1, 7));
        assert_eq!((hits[1].0, hits[1].1), (2, 7));
        assert_eq!(detect_filetype("/tmp/main.rs"), "Rust");
        assert!(has_syntax_highlighting("/tmp/main.rs"));
        assert!(!has_syntax_highlighting("/tmp/photo.png"));
        assert!(!has_syntax_highlighting("/tmp/notes.txt"));
    }

    #[test]
    fn micro_features_goto_indent_duplicate_and_brackets() {
        assert_eq!(parse_goto_line(":12", 50), Some(12));
        assert_eq!(parse_goto_line(":999", 50), Some(50));
        assert_eq!(parse_goto_line("foo", 50), None);

        let src = "fn main() {\n    let x = 1;\n}";
        assert_eq!(matching_bracket_line(src, 1), Some(('}', 3)));
        assert_eq!(matching_bracket_line(src, 3), Some(('{', 1)));

        let mut ed = EditorState { draft: "a\nb".into(), saved_content: "a\nb".into(), open_path: Some("x.rs".into()), ..Default::default() };
        ed.reset_history("a\nb");
        ed.change_line(2, |line| format!("\t{line}"));
        assert_eq!(ed.draft, "a\n\tb");
        ed.change_line(2, |line| lines::outdent(line, 4).to_owned());
        assert_eq!(ed.draft, "a\nb");
        ed.duplicate_line(1);
        assert_eq!(ed.draft, "a\na\nb");
        assert_eq!(ed.active_line, 2);
    }

    #[test]
    fn editor_zoom_clamps_and_resets() {
        let mut ed = EditorState::default();
        assert_eq!(ed.font_size, DEFAULT_FONT_SIZE);
        ed.zoom_by(20.0);
        assert_eq!(ed.font_size, MAX_FONT_SIZE);
        ed.zoom_by(-50.0);
        assert_eq!(ed.font_size, MIN_FONT_SIZE);
        ed.zoom_scale(1.5);
        assert!((ed.font_size - 12.0).abs() < 0.01);
        ed.reset_zoom();
        assert_eq!(ed.font_size, DEFAULT_FONT_SIZE);
    }

    #[test]
    fn markdown_files_are_previewable_and_others_are_not() {
        assert_eq!(preview_kind("README.md"), Some(PreviewKind::Markdown));
        assert_eq!(preview_kind("/tmp/docs/GUIDE.MD#section"), Some(PreviewKind::Markdown));
        assert_eq!(preview_kind("notes.markdown"), Some(PreviewKind::Markdown));
        assert!(is_previewable("PLAN.md"));
        assert!(!is_previewable("src/main.rs"));
        assert!(!is_previewable("notes.txt"));
        assert!(!is_previewable("README"));
    }

    #[test]
    fn code_file_extensions_are_detected_and_device_files_round_trip() {
        for name in [
            "main.rs",
            "script.py",
            "module.c",
            "header.h",
            "app.cpp",
            "app.cc",
            "app.cxx",
            "header.hpp",
            "header.hh",
            "header.hxx",
        ] {
            assert!(has_syntax_highlighting(name), "{name} should have syntax highlighting");
        }
        let dir = std::env::temp_dir().join(format!("naron-device-open-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file_path = dir.join("sample.rs");
        std::fs::write(&file_path, "fn main() {}\n").unwrap();
        let uri = format!("file://{}", file_path.display());

        let mut app = NaronApp::for_tests();
        app.open_device_file(crate::platform::DeviceFile {
            uri: uri.clone(),
            name: "sample.rs".into(),
            bytes: b"fn main() {}\n".to_vec(),
            writable: true,
            error: String::new(),
        });
        assert_eq!(app.active_tab, crate::ViewTab::Editor);
        assert_eq!(app.editor.mode, EditorMode::Visual);
        assert_eq!(app.editor.open_path.as_deref(), Some("sample.rs"));
        assert!(app.editor.is_device_file());
        app.editor.set_draft("fn main() { println!(\"hi\"); }\n".into());
        assert!(app.editor.is_dirty());
        app.save_editor_file();
        assert!(!app.editor.is_dirty());
        assert_eq!(std::fs::read_to_string(&file_path).unwrap(), "fn main() { println!(\"hi\"); }\n");

        // Binary device files open in Hex mode without failing.
        app.open_device_file(crate::platform::DeviceFile {
            uri: "content://example/bin.dat".into(),
            name: "bin.dat".into(),
            bytes: vec![0x7f, b'E', b'L', b'F', 0, 1, 2],
            writable: false,
            error: String::new(),
        });
        assert_eq!(app.editor.mode, EditorMode::Hex);
        assert!(!app.editor.device_writable());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dir_error_reply_preserves_host_filename_colors() {
        ls_colors::set_host(&serde_json::json!({
            "ezaTheme": "extensions:\n  rs: {filename: {foreground: Yellow}}\n"
        }));
        let mut ed = EditorState { browse_req: Some(7), ..Default::default() };
        ed.ingest(&[ClientEvent::Event {
            req_id: Some(7),
            event: ServerEvent::Other {
                kind: "fs:dirs".into(),
                value: serde_json::json!({"cwd": "/missing", "dirs": [], "error": "Directory not found"}),
            },
        }]);
        assert!(ls_colors::entry("main.rs", EntryKind::File).is_some());
    }
}
