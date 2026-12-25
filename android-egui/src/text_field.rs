//! Text input fields.
//!
//! On Android every field is a native `EditText` laid over the egui surface (PLAN "Rust
//! preferred, not forced"): egui reserves the space and draws what's around it, Rust sends the
//! field's rectangle and style to `EguiActivity` when they change, and text flows both ways over
//! JNI. So selection handles, the Cut/Copy/Paste toolbar, the magnifier, double-tap, keyboard
//! shortcuts, autofill, spellcheck and every IME behave exactly as in other Android apps.
//! On the desktop the same call is an egui `TextEdit`.
//!
//! Usage: `text_field(ui, "composer", &mut text, &TextFieldOptions { .. })` each frame, and
//! [`end_frame`] once at the end of the frame (removes fields that weren't drawn).

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};

use crate::settings::FontMode;

/// Active font mode (`Default = 0`, `Geometric = 1`, `Mono = 2`, `System = 3`). Set by `fonts::install`.
static FONT_MODE: AtomicU8 = AtomicU8::new(0);

/// Native fields and conversation overlay follow the font mode (called by `fonts::install` / `fonts::set_mode`).
pub fn set_font_mode(mode: FontMode) {
    let code = match mode {
        FontMode::Default => 0,
        FontMode::Geometric => 1,
        FontMode::Mono => 2,
        FontMode::System => 3,
    };
    FONT_MODE.store(code, Ordering::Relaxed);
}

/// Active [`FontMode`] installed in egui.
pub fn font_mode() -> FontMode {
    match FONT_MODE.load(Ordering::Relaxed) {
        1 => FontMode::Geometric,
        2 => FontMode::Mono,
        3 => FontMode::System,
        _ => FontMode::Default,
    }
}

/// Whether native fields use the system fonts.
pub fn system_font() -> bool {
    font_mode() == FontMode::System
}

/// What a field holds: picks the Android keyboard and, for secrets, hides the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FieldKind {
    /// Prose: sentence caps, autocorrect.
    #[default]
    Text = 0,
    /// URLs and paths: no caps or autocorrect.
    Url = 1,
    /// Tokens, passwords: dots, no suggestions.
    Secret = 2,
    /// Source code / plain text editor: monospace, no caps or autocorrect, top-aligned.
    Code = 3,
}

/// Byte ranges of a text in order, each with an index into [`Highlight::colours`].
pub type Spans = Vec<(std::ops::Range<usize>, usize)>;

/// Syntax colours for a field's text.
#[derive(Debug, Clone, Copy)]
pub struct Highlight {
    pub spans: fn(&str) -> Spans,
    pub colours: [egui::Color32; 6],
}

impl Highlight {
    /// `text` in `font`, in `colour` where nothing else applies.
    fn job(&self, text: &str, font: &egui::FontId, colour: egui::Color32) -> egui::text::LayoutJob {
        let mut job = egui::text::LayoutJob::default();
        let mut at = 0;
        for (range, index) in (self.spans)(text) {
            job.append(&text[at..range.start], 0.0, egui::TextFormat::simple(font.clone(), colour));
            job.append(&text[range.clone()], 0.0, egui::TextFormat::simple(font.clone(), self.colours[index]));
            at = range.end;
        }
        job.append(&text[at..], 0.0, egui::TextFormat::simple(font.clone(), colour));
        job
    }

    /// `[start, end, ARGB]` runs in UTF-16 units, as Android counts.
    fn runs(&self, text: &str) -> Vec<i32> {
        let (mut at, mut units) = (0, 0);
        let mut out = Vec::new();
        for (range, index) in (self.spans)(text) {
            let start = units + text[at..range.start].encode_utf16().count();
            units = start + text[range.clone()].encode_utf16().count();
            at = range.end;
            out.extend([start as i32, units as i32, argb(self.colours[index])]);
        }
        out
    }
}

/// How a field looks and behaves.
#[derive(Debug, Clone)]
pub struct TextFieldOptions<'a> {
    pub hint: &'a str,
    pub kind: FieldKind,
    pub multiline: bool,
    /// Request keyboard focus on this frame, for example when entering inline rename.
    pub request_focus: bool,
    /// Height range in text lines (multiline grows with its content between these).
    pub min_rows: usize,
    pub max_rows: usize,
    /// Optional fixed height in points (used by full-pane editors).
    pub fixed_height: Option<f32>,
    /// Text size in points.
    pub font_size: f32,
    pub text_colour: egui::Color32,
    pub hint_colour: egui::Color32,
    /// Cursor, selection handles and (translucent) selection highlight.
    pub accent: egui::Color32,
    /// Multiline: break long lines (else they run on and the field scrolls sideways).
    pub wrap: bool,
    /// Code editors on Android: the line-number column's fill and the editor's corner radius
    /// (points), so the column follows the surface it sits on.
    pub gutter: Option<(egui::Color32, f32)>,
    /// What only the code editor has.
    pub code: Option<CodeExtras<'a>>,
    /// Syntax colours of a single-line field.
    pub highlight: Option<Highlight>,
}

#[derive(Debug, Clone, Copy)]
pub struct CodeExtras<'a> {
    /// One diff gutter mark per line: 0 none, 1 added, 2 modified, 3 deleted below.
    pub marks: &'a [u8],
    /// Colours of added, modified and deleted.
    pub mark_colours: [egui::Color32; 3],
    /// A new line starts with the previous one's indentation (Android).
    pub auto_indent: bool,
    /// Line and column (1-based) to put the caret on and scroll to; set for one frame.
    pub reveal: Option<(usize, usize)>,
}

impl Default for TextFieldOptions<'_> {
    fn default() -> Self {
        Self {
            hint: "",
            kind: FieldKind::Text,
            multiline: false,
            request_focus: false,
            min_rows: 1,
            max_rows: 1,
            fixed_height: None,
            font_size: 15.0,
            text_colour: egui::Color32::from_rgb(0xec, 0xee, 0xfa),
            hint_colour: egui::Color32::from_rgb(0x8a, 0x8f, 0xab),
            accent: egui::Color32::from_rgb(0x2f, 0x8f, 0xff),
            wrap: true,
            gutter: None,
            code: None,
            highlight: None,
        }
    }
}

pub struct TextFieldOutput {
    /// The space the field occupies (hover/click on it is the native field's, not egui's).
    pub response: egui::Response,
    /// The user edited the text this frame.
    pub changed: bool,
    /// Single-line: the keyboard's action key (Done) was pressed.
    pub submitted: bool,
    pub focused: bool,
    /// First and last selected line (1-based, equal for a bare caret) when known (multiline editors).
    pub cursor_lines: Option<(usize, usize)>,
    /// Native code editors: a pinch's scale factor.
    pub zoom: Option<f32>,
}

/// What the native side reported since the last frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FieldEvents {
    pub text: Option<String>,
    pub focused: Option<bool>,
    /// (text layout height, line height) in physical pixels.
    pub heights: Option<(i32, i32)>,
    pub submitted: bool,
    /// First and last selected line (1-based) when the selection moved.
    pub cursor_lines: Option<(usize, usize)>,
    /// Pinch over a code editor: the scale factor since the last frame.
    pub zoom: Option<f32>,
}

/// Where a native field is and how it looks, in physical pixels (surface coordinates).
#[derive(Debug, Clone, PartialEq)]
pub struct FieldSpec {
    pub rect: [i32; 4],
    /// Visible part (top, bottom) when the field is partly scrolled out; equal = hidden.
    pub visible_y: [i32; 2],
    pub multiline: bool,
    pub wrap: bool,
    pub kind: FieldKind,
    pub hint: String,
    pub text_size_px: f32,
    /// ARGB.
    pub text_colour: i32,
    pub hint_colour: i32,
    pub accent: i32,
    /// Line-number column (ARGB fill) and its corner radius in pixels; transparent when unused.
    pub gutter_colour: i32,
    pub gutter_radius_px: f32,
    /// System fonts (Roboto / monospace) instead of the bundled Inter / JetBrains Mono.
    pub system_font: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CodeState {
    pub marks: Vec<u8>,
    pub mark_colours: [i32; 3],
    pub auto_indent: bool,
}

/// The native side (Android: `EguiActivity` over JNI; tests: a fake).
pub trait FieldHost {
    fn update(&self, key: i32, spec: &FieldSpec);
    fn set_text(&self, key: i32, text: &str);
    fn focus(&self, key: i32);
    /// The gutter's diff marks, their ARGB colours and auto-indent; sent when they change.
    fn set_code(&self, _key: i32, _code: &CodeState) {}
    /// Android counts the 1-based column in UTF-16 code units.
    fn reveal(&self, _key: i32, _line: usize, _column: usize) {}
    /// Colours `[start, end, ARGB]` runs (UTF-16) of `text`, if that is still what the field holds.
    fn set_spans(&self, _key: i32, _text: &str, _runs: &[i32]) {}
    fn remove(&self, key: i32);
    fn take_events(&self, key: i32) -> FieldEvents;
}

#[derive(Clone)]
struct Field {
    key: i32,
    sent: Option<FieldSpec>,
    sent_code: Option<CodeState>,
    /// The text and colours last sent to `set_spans`.
    sent_spans: Option<(String, [egui::Color32; 6])>,
    /// Text both sides agree on.
    known_text: String,
    focused: bool,
    heights: Option<(i32, i32)>,
    seen_pass: u64,
}

#[derive(Clone, Default)]
struct Fields {
    by_id: HashMap<egui::Id, Field>,
    next_key: i32,
    /// Last heights each field reported, kept after the field is removed (hidden behind an
    /// overlay or during an animation) so it comes back at its real height, not a guess.
    last_heights: HashMap<egui::Id, (i32, i32)>,
}

/// The height (points) a field takes: `fixed_height`, else its content between min and max rows.
fn field_height(opts: &TextFieldOptions, heights: Option<(i32, i32)>, ppp: f32) -> f32 {
    let line_px = heights.map_or(opts.font_size * 1.35 * ppp, |(_, line)| line.max(1) as f32);
    let rows_px = |rows: usize| rows.max(1) as f32 * line_px;
    let content_px = heights.map_or(rows_px(opts.min_rows), |(h, _)| h as f32);
    let max_rows = if opts.multiline { opts.max_rows.max(opts.min_rows) } else { 1 };
    opts.fixed_height.unwrap_or_else(|| content_px.clamp(rows_px(opts.min_rows), rows_px(max_rows)) / ppp)
}

/// Takes the space [`text_field`] would and paints what the field shows, without a native
/// field: for frames where it must not be on screen (an overlay covers it, or it is moving).
/// Call it in the same place (same `ui` nesting and `id_salt`) as the live field.
pub fn hidden_text_field(ui: &mut egui::Ui, id_salt: impl egui::AsIdSalt, text: &str, opts: &TextFieldOptions, enabled: bool) -> egui::Response {
    let id = ui.make_persistent_id(id_salt);
    let heights = ui.ctx().data(|d| d.get_temp::<Fields>(fields_id()).and_then(|f| f.last_heights.get(&id).copied()));
    let height = field_height(opts, heights, ui.ctx().pixels_per_point());
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());
    paint_hidden_field(ui, rect, text, opts, enabled);
    response
}

/// Paints a field's text (or hint) in `rect` as its `EditText` shows it: same face, size, weight
/// (including Android's Bold text) and colours, so nothing changes when the native field
/// returns. Single-line text is centred and clipped at the edge; multiline wraps to `max_rows`.
pub fn paint_hidden_field(ui: &egui::Ui, rect: egui::Rect, text: &str, opts: &TextFieldOptions, enabled: bool) {
    use crate::fonts::Family;
    let dots;
    let (shown, colour) = if text.is_empty() || !enabled {
        (opts.hint, opts.hint_colour)
    } else if opts.kind == FieldKind::Secret {
        dots = "•".repeat(text.chars().count().min(40));
        (dots.as_str(), opts.text_colour)
    } else {
        (text, opts.text_colour)
    };
    let family = if opts.kind == FieldKind::Code { Family::Mono } else { Family::Sans };
    let style = crate::fonts::TextStyle::new(family, crate::fonts::input_weight(), opts.font_size);
    let galley = if opts.multiline {
        let mut job = style.job(shown, colour, rect.width().max(1.0));
        job.wrap.max_rows = opts.max_rows.max(1);
        ui.fonts_mut(|f| f.layout_job(job))
    } else {
        // An EditText clips a long line at its edge (no ellipsis).
        match opts.highlight.filter(|_| enabled && !text.is_empty()) {
            Some(highlight) => {
                let mut job = style.job(shown, colour, f32::INFINITY);
                let format = job.sections[0].format.clone();
                let coloured = highlight.job(shown, &format.font_id, colour);
                job.sections = coloured
                    .sections
                    .into_iter()
                    .map(|mut section| {
                        section.format = egui::TextFormat { color: section.format.color, ..format.clone() };
                        section
                    })
                    .collect();
                ui.fonts_mut(|f| f.layout_job(job))
            }
            None => style.galley(ui, shown, colour),
        }
    };
    // Same gravity as EguiActivity: code editors top-aligned, everything else centred.
    let y = if opts.kind == FieldKind::Code && opts.multiline {
        rect.top()
    } else {
        rect.center().y - galley.size().y.min(rect.height()) / 2.0
    };
    let clip = ui.clip_rect().intersect(rect.expand2(egui::vec2(0.0, 4.0)));
    ui.painter().with_clip_rect(clip).galley(egui::pos2(rect.left(), y), galley, colour);
}

fn fields_id() -> egui::Id {
    egui::Id::unique("naron-native-text-fields")
}

/// A text field: native `EditText` on Android, egui `TextEdit` elsewhere.
pub fn text_field(ui: &mut egui::Ui, id_salt: impl egui::AsIdSalt, text: &mut String, opts: &TextFieldOptions) -> TextFieldOutput {
    #[cfg(target_os = "android")]
    {
        native_text_field(ui, id_salt, text, opts, &crate::platform::NativeFields)
    }
    #[cfg(not(target_os = "android"))]
    {
        egui_text_field(ui, id_salt, text, opts)
    }
}

/// Removes native fields that weren't drawn this frame. Call once at the end of the frame.
pub fn end_frame(ctx: &egui::Context) {
    #[cfg(target_os = "android")]
    end_frame_with(ctx, &crate::platform::NativeFields);
    #[cfg(not(target_os = "android"))]
    let _ = ctx;
}

/// [`end_frame`] against any host.
pub fn end_frame_with(ctx: &egui::Context, host: &dyn FieldHost) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let fields = d.get_temp_mut_or_default::<Fields>(fields_id());
        fields.by_id.retain(|_, f| {
            let keep = f.seen_pass == pass;
            if !keep {
                host.remove(f.key);
            }
            keep
        });
    });
}

fn argb(c: egui::Color32) -> i32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    i32::from_be_bytes([a, r, g, b])
}

/// The native-field path, against any host (tests use a fake one).
pub fn native_text_field(ui: &mut egui::Ui, id_salt: impl egui::AsIdSalt, text: &mut String, opts: &TextFieldOptions, host: &dyn FieldHost) -> TextFieldOutput {
    let id = ui.make_persistent_id(id_salt);
    let ctx = ui.ctx().clone();
    let ppp = ctx.pixels_per_point();
    let mut field = ctx.data_mut(|d| {
        let fields = d.get_temp_mut_or_default::<Fields>(fields_id());
        if !fields.by_id.contains_key(&id) {
            fields.next_key += 1;
            let key = fields.next_key;
            let heights = fields.last_heights.get(&id).copied();
            fields.by_id.insert(id, Field { key, sent: None, sent_code: None, sent_spans: None, known_text: String::new(), focused: false, heights, seen_pass: 0 });
        }
        fields.by_id[&id].clone()
    });
    let mut changed = false;

    // 1. What the user did in the native field.
    let ev = host.take_events(field.key);
    if let Some(t) = ev.text
        && t != field.known_text
    {
        changed = t != *text;
        *text = t.clone();
        field.known_text = t;
    }
    if let Some(f) = ev.focused {
        field.focused = f;
    }
    if let Some(h) = ev.heights {
        field.heights = Some(h);
        ctx.data_mut(|d| d.get_temp_mut_or_default::<Fields>(fields_id()).last_heights.insert(id, h));
    }
    // 2. What the app did to the text (e.g. cleared it after Send).
    if *text != field.known_text || field.sent.is_none() {
        host.set_text(field.key, text);
        field.known_text = text.clone();
    }

    // 3. Space for the field: fixed height if requested, else grows between min and max rows.
    let height = field_height(opts, field.heights, ppp);
    let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), height), egui::Sense::hover());

    // 4. Tell the native side where it is and how it looks (only when that changes).
    let px = |v: f32| (v * ppp).round() as i32;
    let clip = ui.clip_rect();
    let (vis_top, vis_bottom) = (rect.top().max(clip.top()), rect.bottom().min(clip.bottom()).max(rect.top().max(clip.top())));
    let spec = FieldSpec {
        rect: [px(rect.left()), px(rect.top()), px(rect.width()), px(rect.height())],
        visible_y: [px(vis_top), px(vis_bottom)],
        multiline: opts.multiline,
        wrap: opts.wrap,
        kind: opts.kind,
        hint: opts.hint.to_owned(),
        text_size_px: opts.font_size * ppp,
        text_colour: argb(opts.text_colour),
        hint_colour: argb(opts.hint_colour),
        accent: argb(opts.accent),
        gutter_colour: opts.gutter.map_or(0, |(colour, _)| argb(colour)),
        gutter_radius_px: opts.gutter.map_or(0.0, |(_, radius)| radius * ppp),
        system_font: system_font(),
    };
    if field.sent.as_ref() != Some(&spec) {
        host.update(field.key, &spec);
        field.sent = Some(spec);
    }
    if let Some(code) = opts.code {
        let state = CodeState { marks: code.marks.to_vec(), mark_colours: code.mark_colours.map(argb), auto_indent: code.auto_indent };
        if field.sent_code.as_ref() != Some(&state) {
            host.set_code(field.key, &state);
            field.sent_code = Some(state);
        }
        // After `update`, so a field created this frame is there to move in.
        if let Some((line, column)) = code.reveal {
            host.reveal(field.key, line, utf16_column(text, line, column));
        }
    }
    if let Some(highlight) = opts.highlight
        && field.sent_spans.as_ref().is_none_or(|(sent, colours)| sent != text || *colours != highlight.colours)
    {
        host.set_spans(field.key, text, &highlight.runs(text));
        field.sent_spans = Some((text.clone(), highlight.colours));
    }
    if opts.request_focus {
        host.focus(field.key);
    }

    field.seen_pass = ctx.cumulative_pass_nr();
    let focused = field.focused;
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Fields>(fields_id()).by_id.insert(id, field);
    });
    if changed {
        ctx.request_repaint();
    }
    TextFieldOutput { response, changed, submitted: ev.submitted, focused, cursor_lines: ev.cursor_lines, zoom: ev.zoom }
}

/// Convert the editor's scalar column to Android's UTF-16 column without splitting a surrogate pair.
fn utf16_column(text: &str, line: usize, column: usize) -> usize {
    let row = text.split('\n').nth(line.saturating_sub(1)).unwrap_or_default();
    1 + row.chars().take(column.saturating_sub(1)).map(char::len_utf16).sum::<usize>()
}

/// The character offset of a 1-based line and column, clamped to the text.
fn char_index(text: &str, line: usize, column: usize) -> usize {
    let mut at = 0;
    for (number, content) in text.split('\n').enumerate() {
        if number + 1 == line {
            return at + (column.max(1) - 1).min(content.chars().count());
        }
        at += content.chars().count() + 1;
    }
    text.chars().count()
}

/// The first and last line (1-based) a selection of characters `start..end` touches. One that ends
/// before a line's first character leaves that line out, as `EguiActivity` does.
fn selected_lines(text: &str, start: usize, end: usize) -> (usize, usize) {
    let line_at = |index: usize| text.chars().take(index).filter(|&c| c == '\n').count() + 1;
    let first = line_at(start);
    (first, line_at(end.saturating_sub(1).max(start)).max(first))
}

/// The desktop path: an egui `TextEdit` with the same options.
pub fn egui_text_field(ui: &mut egui::Ui, id_salt: impl egui::AsIdSalt, text: &mut String, opts: &TextFieldOptions) -> TextFieldOutput {
    let id = ui.make_persistent_id(id_salt);
    let font = if opts.kind == FieldKind::Code {
        egui::FontId::monospace(opts.font_size)
    } else {
        egui::FontId::proportional(opts.font_size)
    };
    let rows = opts.fixed_height.map(|h| ((h / (opts.font_size * 1.35)).floor() as usize).max(opts.min_rows)).unwrap_or(opts.min_rows);
    let edit_text_snapshot = opts.code.and_then(|code| code.reveal).map(|_| text.clone()).unwrap_or_default();
    let edit = if opts.multiline { egui::TextEdit::multiline(text).desired_rows(rows) } else { egui::TextEdit::singleline(text) };
    let mut unwrapped = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _: f32| {
        let job = egui::text::LayoutJob::simple(buf.as_str().to_owned(), font.clone(), opts.text_colour, f32::INFINITY);
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let highlight = opts.highlight;
    let mut coloured = |ui: &egui::Ui, buf: &dyn egui::TextBuffer, _: f32| {
        let job = highlight.map(|h| h.job(buf.as_str(), &font, opts.text_colour)).unwrap_or_default();
        ui.fonts_mut(|f| f.layout_job(job))
    };
    let edit = if opts.multiline && !opts.wrap {
        edit.layouter(&mut unwrapped)
    } else if highlight.is_some() {
        edit.layouter(&mut coloured)
    } else {
        edit
    };
    let reveal = opts.code.and_then(|code| code.reveal);
    if let Some((line, column)) = reveal {
        let index = char_index(edit_text_snapshot.as_str(), line, column);
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(index))));
        state.store(ui.ctx(), id);
    }
    let response = ui.add(
        edit.id(id)
            .font(font.clone())
            .text_color(opts.text_colour)
            .hint_text(egui::RichText::new(opts.hint).color(opts.hint_colour))
            .frame(egui::Frame::NONE)
            .password(opts.kind == FieldKind::Secret)
            .desired_width(f32::INFINITY),
    );
    if opts.request_focus {
        response.request_focus();
    }
    if let Some((line, _)) = reveal {
        let rows = text.split('\n').count().max(1);
        let row_h = response.rect.height() / rows as f32;
        let top = response.rect.top() + line.saturating_sub(1) as f32 * row_h;
        let row = egui::Rect::from_x_y_ranges(response.rect.left()..=response.rect.left() + 1.0, top..=top + row_h);
        ui.scroll_to_rect(row, Some(egui::Align::Center));
    }
    let cursor_lines = if opts.multiline {
        egui::TextEdit::load_state(ui.ctx(), id)
            .and_then(|st| st.cursor.char_range())
            .map(|range| {
                let [start, end] = range.sorted_cursors().map(|cursor| cursor.index.into());
                selected_lines(text, start, end)
            })
    } else {
        None
    };
    let submitted = !opts.multiline && response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    // egui sees its own pinch and Ctrl+scroll; only the native field has to report one.
    TextFieldOutput { changed: response.changed(), submitted, focused: response.has_focus(), cursor_lines, zoom: None, response }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn reveal_counts_utf16_units_only_on_the_requested_line() {
        let text = "🙂\n🪐éx\n";
        assert_eq!(utf16_column(text, 2, 1), 1);
        assert_eq!(utf16_column(text, 2, 2), 3);
        assert_eq!(utf16_column(text, 2, usize::MAX), 5);
        assert_eq!(utf16_column(text, 3, 5), 1);
    }

    #[derive(Default)]
    struct FakeHost {
        updates: RefCell<Vec<(i32, FieldSpec)>>,
        texts: RefCell<Vec<(i32, String)>>,
        removed: RefCell<Vec<i32>>,
        pending: RefCell<HashMap<i32, FieldEvents>>,
    }
    impl FieldHost for FakeHost {
        fn focus(&self, _key: i32) {}
        fn update(&self, key: i32, spec: &FieldSpec) {
            self.updates.borrow_mut().push((key, spec.clone()));
        }
        fn set_text(&self, key: i32, text: &str) {
            self.texts.borrow_mut().push((key, text.to_owned()));
        }
        fn remove(&self, key: i32) {
            self.removed.borrow_mut().push(key);
        }
        fn take_events(&self, key: i32) -> FieldEvents {
            self.pending.borrow_mut().remove(&key).unwrap_or_default()
        }
    }

    fn frame(ctx: &egui::Context, host: &FakeHost, text: &mut String, show: bool) -> Option<TextFieldOutput> {
        let mut result = None;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            if show {
                let opts = TextFieldOptions { multiline: true, min_rows: 1, max_rows: 4, ..Default::default() };
                result = Some(native_text_field(ui, "composer", text, &opts, host));
            }
            end_frame_with(ui.ctx(), host);
        });
        out.textures_delta.clear();
        result
    }

    #[test]
    fn first_frame_creates_the_field_with_its_text() {
        let (ctx, host) = (egui::Context::default(), FakeHost::default());
        let mut text = String::from("draft");
        frame(&ctx, &host, &mut text, true);
        assert_eq!(host.texts.borrow().as_slice(), &[(1, "draft".to_owned())]);
        assert_eq!(host.updates.borrow().len(), 1);
        // unchanged layout: nothing more is sent
        frame(&ctx, &host, &mut text, true);
        assert_eq!(host.updates.borrow().len(), 1);
        assert_eq!(host.texts.borrow().len(), 1);
    }

    #[test]
    fn typing_flows_in_and_app_edits_flow_out() {
        let (ctx, host) = (egui::Context::default(), FakeHost::default());
        let mut text = String::new();
        frame(&ctx, &host, &mut text, true);
        host.pending.borrow_mut().insert(1, FieldEvents { text: Some("hello".into()), focused: Some(true), ..Default::default() });
        let out = frame(&ctx, &host, &mut text, true).unwrap();
        assert!(out.changed && out.focused);
        assert_eq!(text, "hello");
        assert_eq!(host.texts.borrow().len(), 1, "the native text isn't echoed back");
        text.clear(); // send
        frame(&ctx, &host, &mut text, true);
        assert_eq!(host.texts.borrow().last().unwrap(), &(1, String::new()));
    }

    #[test]
    fn a_selection_covers_the_lines_it_touches() {
        let text = "ab\ncd\nef";
        assert_eq!(selected_lines(text, 4, 4), (2, 2), "a caret");
        assert_eq!(selected_lines(text, 1, 5), (1, 2));
        assert_eq!(selected_lines(text, 0, 3), (1, 1), "up to the start of line 2");
        assert_eq!(selected_lines(text, 0, 8), (1, 3));
        assert_eq!(selected_lines(text, 3, 3), (2, 2), "a caret at a line's start");
    }

    #[test]
    fn grows_with_content_up_to_max_rows() {
        let (ctx, host) = (egui::Context::default(), FakeHost::default());
        let mut text = String::new();
        frame(&ctx, &host, &mut text, true);
        let h = |host: &FakeHost| host.updates.borrow().last().unwrap().1.rect[3];
        host.pending.borrow_mut().insert(1, FieldEvents { heights: Some((60, 20)), ..Default::default() });
        frame(&ctx, &host, &mut text, true);
        assert_eq!(h(&host), 60, "three lines");
        host.pending.borrow_mut().insert(1, FieldEvents { heights: Some((200, 20)), ..Default::default() });
        frame(&ctx, &host, &mut text, true);
        assert_eq!(h(&host), 80, "capped at four lines");
    }

    #[test]
    fn fields_not_drawn_are_removed() {
        let (ctx, host) = (egui::Context::default(), FakeHost::default());
        let mut text = String::new();
        frame(&ctx, &host, &mut text, true);
        frame(&ctx, &host, &mut text, false);
        assert_eq!(host.removed.borrow().as_slice(), &[1]);
    }

    #[test]
    fn a_field_shown_again_starts_at_its_last_height() {
        let (ctx, host) = (egui::Context::default(), FakeHost::default());
        let mut text = String::from("one
two
three");
        frame(&ctx, &host, &mut text, true);
        host.pending.borrow_mut().insert(1, FieldEvents { heights: Some((60, 20)), ..Default::default() });
        frame(&ctx, &host, &mut text, true);
        frame(&ctx, &host, &mut text, false); // hidden behind an overlay: removed
        frame(&ctx, &host, &mut text, true); // a new native field (key 2), no heights reported yet
        let (key, spec) = host.updates.borrow().last().unwrap().clone();
        assert_eq!((key, spec.rect[3]), (2, 60), "not the one-line guess");
    }
}
