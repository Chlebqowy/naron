//! Diff viewer mode (`EditorMode::Diff`): compares the open file against git `HEAD`,
//! its last saved text, or another file.
//!
//! Diff engine and row rendering are adapted from `fastframe-ui-diff` (MIT License).
//! On mobile (Naron), the two sides are tiled vertically (old on top, new on bottom)
//! with synchronized scrolling; in Acrux they are tiled horizontally (side by side).

pub mod document;
pub(crate) mod embed;
pub(crate) mod view;

mod pair;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::OnceLock;

use egui::{Color32, Vec2};
use naron_proto::{ClientEvent, ServerEvent, request};
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;

use super::leaf_name;
use document::{DiffDocument, DiffLayout};

const MAX_HIGHLIGHT_LINES: usize = 4000;

/// What the open file's current draft is compared against.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DiffSource {
    /// Git `HEAD` when available, otherwise the last saved text.
    #[default]
    Auto,
    /// Explicitly the last saved text (useful when git `HEAD` is also available).
    Saved,
    /// Another file loaded for comparison.
    File(String),
    /// Two explicit revision snapshots (e.g. a commit opened from the Git chart).
    Commit { old_label: String, new_label: String },
}

/// Syntax-highlighted byte spans for one line.
pub(super) type LineSpans = Vec<(Color32, Range<usize>)>;

/// Cached syntax colours for every line of one side (`old` or `new`).
struct SyntaxCache {
    key: u64,
    old_spans: Vec<LineSpans>,
    new_spans: Vec<LineSpans>,
}

/// Persistent state of the editor's Diff viewer mode.
#[derive(Default)]
pub struct DiffState {
    pub picker_open: bool,
    pub paths: [String; 2],
    pub revisions: [String; 2],
    pending_pair: Option<([String; 2], String)>,
    pub source: DiffSource,
    /// Compare-file picker bar open state and path input.
    pub picker_side: usize,
    pub focus_picker: bool,
    /// Another file's loaded text when `source == DiffSource::File(..)`.
    pub compare_path: Option<String>,
    pub compare_text: Option<String>,
    pub compare_error: Option<String>,
    compare_req: Option<u64>,
    /// Explicit `(old, new)` texts when `source == DiffSource::Commit { .. }`.
    pub commit_old: Option<String>,
    pub commit_new: Option<String>,
    /// Cached diff document and key `(old_hash, new_hash)` so diffing never runs per frame.
    doc_key: (u64, u64),
    pub doc: Option<DiffDocument>,
    /// Cached syntax highlighting spans for the cached document.
    syntax: Option<SyntaxCache>,
    /// Synchronized scroll offset `(x, y)` shared between the two tiled panes.
    pub scroll: Vec2,
    /// Pending target row to scroll into view (e.g. from Prev/Next hunk).
    pub scroll_to_row: Option<usize>,
    /// Active hunk index for Prev/Next hunk stepping.
    pub current_hunk: Option<usize>,
}

impl DiffState {
    pub fn clear(&mut self) {
        self.source = DiffSource::Auto;
        self.picker_open = false;
        self.paths = Default::default();
        self.revisions = Default::default();
        self.picker_side = 0;
        self.pending_pair = None;
        self.focus_picker = false;
        self.compare_path = None;
        self.compare_text = None;
        self.compare_error = None;
        self.compare_req = None;
        self.commit_old = None;
        self.commit_new = None;
        self.doc_key = (0, 0);
        self.doc = None;
        self.syntax = None;
        self.scroll = Vec2::ZERO;
        self.scroll_to_row = None;
        self.current_hunk = None;
    }

    pub fn loading_compare(&self) -> bool {
        self.compare_req.is_some()
    }

    /// Loads an explicit commit `(old, new)` pair for viewing in Diff mode.
    pub fn set_commit_diff(
        &mut self,
        old_label: String,
        new_label: String,
        old_text: String,
        new_text: String,
    ) {
        self.picker_open = false;
        self.compare_error = None;
        self.commit_old = Some(old_text);
        self.commit_new = Some(new_text);
        self.source = DiffSource::Commit { old_label, new_label };
        self.scroll = Vec2::ZERO;
        self.scroll_to_row = None;
        self.current_hunk = None;
    }

    /// Resolves which baseline label and text to compare `draft` against.
    pub fn resolve_baseline<'a>(
        &'a self,
        git_baseline: Option<&'a str>,
        saved_content: &'a str,
    ) -> (String, &'a str) {
        match &self.source {
            DiffSource::Auto => match git_baseline {
                Some(head) => ("HEAD".into(), head),
                None => ("Saved".into(), saved_content),
            },
            DiffSource::Saved => ("Saved".into(), saved_content),
            DiffSource::File(path) => {
                let label = leaf_name(path).to_owned();
                let text = self.compare_text.as_deref().unwrap_or("");
                (label, text)
            }
            DiffSource::Commit { old_label, .. } => {
                (old_label.clone(), self.commit_old.as_deref().unwrap_or(""))
            }
        }
    }

    /// Rebuilds the cached [`DiffDocument`] when either side changes.
    pub fn ensure_document(&mut self, old: &str, new: &str) -> &mut DiffDocument {
        let key = (hash_str(old), hash_str(new));
        let same = self.doc.as_ref().is_some_and(|d| {
            self.doc_key == key && d.old_text() == old && d.new_text() == new
        });
        if !same {
            self.doc = Some(DiffDocument::new(old, new));
            self.doc_key = key;
            self.syntax = None;
            self.current_hunk = None;
        }
        self.doc.as_mut().expect("DiffDocument initialized above")
    }

    /// Ensures syntax spans are cached for the current document, filetype and theme polarity.
    pub(super) fn ensure_syntax(&mut self, file_path: &str, light: bool) -> (&[LineSpans], &[LineSpans]) {
        let mut h = DefaultHasher::new();
        (self.doc_key, file_path, light).hash(&mut h);
        let key = h.finish();
        if self.syntax.as_ref().is_none_or(|c| c.key != key) {
            let (old_spans, new_spans) = match &self.doc {
                Some(doc) => (
                    highlight_lines(doc.old_text(), file_path, light),
                    highlight_lines(doc.new_text(), file_path, light),
                ),
                None => (Vec::new(), Vec::new()),
            };
            self.syntax = Some(SyntaxCache {
                key,
                old_spans,
                new_spans,
            });
        }
        let cache = self.syntax.as_ref().expect("SyntaxCache initialized above");
        (&cache.old_spans, &cache.new_spans)
    }

    /// Steps to the next (`forward == true`) or previous hunk in the side-by-side layout.
    pub fn step_hunk(&mut self, forward: bool) -> bool {
        let Some(doc) = &self.doc else { return false };
        let hunks = doc.hunk_starts(DiffLayout::SideBySide);
        if hunks.is_empty() {
            return false;
        }
        let next_idx = match (self.current_hunk, forward) {
            (None, true) => 0,
            (None, false) => hunks.len() - 1,
            (Some(i), true) => (i + 1) % hunks.len(),
            (Some(i), false) => (i + hunks.len() - 1) % hunks.len(),
        };
        self.current_hunk = Some(next_idx);
        self.scroll_to_row = Some(hunks[next_idx]);
        true
    }

    /// Handles replies to the compare-file `file:read` request.
    pub fn ingest(&mut self, ev: &ClientEvent) {
        match ev {
            ClientEvent::Event { event, req_id }
                if self.compare_req.is_some() && *req_id == self.compare_req =>
            {
                self.compare_req = None;
                match event {
                    ServerEvent::Other { kind, value } if kind == "file:comparison" => {
                        if let Err(error) = self.apply_pair(value) {
                            self.compare_error = Some(error);
                        }
                    }
                    ServerEvent::Other { kind, value } if kind == "file:content" => {
                        match value["content"].as_str() {
                            Some(text) if !text.contains('\0') => {
                                let normalized = text.replace("\r\n", "\n");
                                let resolved = value["path"]
                                    .as_str()
                                    .filter(|s| !s.is_empty())
                                    .map(str::to_owned)
                                    .or_else(|| self.compare_path.clone())
                                    .unwrap_or_default();
                                self.compare_path = Some(resolved.clone());
                                self.compare_text = Some(normalized);
                                self.compare_error = None;
                                self.source = DiffSource::File(resolved);
                                self.picker_open = false;
                                self.scroll = Vec2::ZERO;
                            }
                            Some(_) => {
                                self.compare_error =
                                    Some("Cannot diff against a binary file.".into());
                            }
                            None => {
                                self.compare_error = Some("Missing file content.".into());
                            }
                        }
                    }
                    ServerEvent::Error { message } if !message.is_empty() => {
                        self.compare_error = Some(message.clone());
                    }
                    _ => {
                        self.compare_error = Some("Could not load comparison file.".into());
                    }
                }
            }
            ClientEvent::SendFailed { req_id } if self.compare_req == Some(*req_id) => {
                self.compare_req = None;
                self.compare_error = Some("Could not reach bridge.".into());
            }
            ClientEvent::State(naron_proto::ConnState::Disconnected { .. })
                if self.compare_req.is_some() =>
            {
                self.compare_req = None;
                self.compare_error = Some("Bridge disconnected while loading comparison file.".into());
            }
            _ => {}
        }
    }
}

impl crate::NaronApp {
    fn compare_pair(&mut self) {
        if !self.require_editor_host() { return; }
        let cwd = self.current_cwd();
        let ed = &mut self.editor;
        let req = ed.diff.pair_request(ed.open_path.as_deref().unwrap_or_default(), &cwd, &ed.draft);
        ed.diff.compare_req = self.conn.send(req);
        if ed.diff.compare_req.is_none() {
            ed.diff.compare_error = Some("Could not reach bridge.".into());
        }
    }

    /// Requests another file from the bridge to use as the Diff baseline.
    pub(crate) fn load_diff_compare_file(&mut self, path: &str) {
        let clean = path.trim();
        if clean.is_empty() {
            return;
        }
        if !self.require_editor_host() {
            return;
        }
        if self.editor.is_device_file() {
            self.editor.diff.compare_error =
                Some("Comparing with another file requires a bridge connection.".into());
            return;
        }
        if self.conn.status() != crate::connection::Status::Connected {
            self.editor.diff.compare_error =
                Some("Connect to a bridge to load a comparison file.".into());
            return;
        }
        self.editor.diff.compare_path = Some(clean.to_owned());
        self.editor.diff.compare_error = None;
        let cwd = self.current_cwd();
        let cwd = (!cwd.is_empty()).then_some(cwd.as_str());
        self.editor.diff.compare_req = self.conn.send(request::file_read(clean, cwd));
        if self.editor.diff.compare_req.is_none() {
            self.editor.diff.compare_error = Some("Could not reach bridge.".into());
        }
    }
}

fn hash_str(s: &str) -> u64 {
    let mut h = DefaultHasher::new();
    s.hash(&mut h);
    h.finish()
}

fn theme_set() -> &'static ThemeSet {
    static TS: OnceLock<ThemeSet> = OnceLock::new();
    TS.get_or_init(ThemeSet::load_defaults)
}

/// Computes per-line `(color, byte_range)` spans for `text` using `syntect` (capped at
/// [`MAX_HIGHLIGHT_LINES`]).
fn highlight_lines(text: &str, path: &str, light: bool) -> Vec<LineSpans> {
    let ss = super::syntax_set();
    let ts = theme_set();
    let theme_name = if light { "InspiredGitHub" } else { "base16-ocean.dark" };
    let theme = ts
        .themes
        .get(theme_name)
        .or_else(|| ts.themes.values().next())
        .expect("syntect default themes");
    let ext = path.rsplit('.').next().unwrap_or("");
    let syntax = ss
        .find_syntax_by_extension(ext)
        .or_else(|| ss.find_syntax_by_token(leaf_name(path)))
        .unwrap_or_else(|| ss.find_syntax_plain_text());
    let mut hl = HighlightLines::new(syntax, theme);
    let ranges = document::line_ranges(text);
    let mut out = Vec::with_capacity(ranges.len().min(MAX_HIGHLIGHT_LINES));
    for (idx, range) in ranges.iter().enumerate() {
        if idx >= MAX_HIGHLIGHT_LINES {
            break;
        }
        let line = &text[range.clone()];
        let mut spans = Vec::new();
        // syntect's newline-aware syntaxes expect a trailing '\n' to advance state accurately.
        let mut with_nl = String::with_capacity(line.len() + 1);
        with_nl.push_str(line);
        with_nl.push('\n');
        if let Ok(tokens) = hl.highlight_line(&with_nl, ss) {
            let mut offset = 0usize;
            for (style, piece) in tokens {
                let trimmed = piece.strip_suffix('\n').unwrap_or(piece);
                if !trimmed.is_empty() {
                    let color = Color32::from_rgb(
                        style.foreground.r,
                        style.foreground.g,
                        style.foreground.b,
                    );
                    let end = (offset + trimmed.len()).min(line.len());
                    if end > offset {
                        spans.push((color, offset..end));
                    }
                    offset = end;
                }
            }
        }
        out.push(spans);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_baseline_prefers_git_head_then_saved_or_explicit_file() {
        let mut st = DiffState::default();
        assert_eq!(st.resolve_baseline(Some("head"), "saved"), ("HEAD".into(), "head"));
        assert_eq!(st.resolve_baseline(None, "saved"), ("Saved".into(), "saved"));
        st.source = DiffSource::Saved;
        assert_eq!(st.resolve_baseline(Some("head"), "saved"), ("Saved".into(), "saved"));
        st.compare_text = Some("other".into());
        st.source = DiffSource::File("/tmp/other.rs".into());
        assert_eq!(st.resolve_baseline(Some("head"), "saved"), ("other.rs".into(), "other"));
    }

    #[test]
    fn step_hunk_wraps_around_changes() {
        let mut st = DiffState::default();
        let old: String = (1..=30).map(|n| format!("line {n}\n")).collect();
        let new = old
            .replace("line 3\n", "line THREE\n")
            .replace("line 25\n", "line TWENTY-FIVE\n");
        st.ensure_document(&old, &new);
        assert!(st.step_hunk(true));
        let first = st.scroll_to_row.unwrap();
        assert!(st.step_hunk(true));
        let second = st.scroll_to_row.unwrap();
        assert_ne!(first, second);
        assert!(st.step_hunk(true));
        assert_eq!(st.scroll_to_row.unwrap(), first);
        assert!(st.step_hunk(false));
        assert_eq!(st.scroll_to_row.unwrap(), second);
    }
}
