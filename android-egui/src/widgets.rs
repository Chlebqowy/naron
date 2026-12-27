//! Shared form widgets: text rows, section heads, boxes, buttons, pills, inputs, selects and the
//! QR code. Settings and first-time setup draw with these, so both look the same.
//! (Values from the web's styles.css; 1 CSS px = 1 pt.)

use crate::fonts::{Family, TextStyle, Weight};
use crate::fx;
use crate::style::{Icon, Palette, paint_icon};
use crate::text_field::{FieldKind, TextFieldOptions, text_field};
use crate::theme::{self, Gradient, Tone, fade, mix};
use egui::{Color32, Id, Rect, Response, Sense, Shape, Stroke, Ui, UiBuilder, pos2, vec2};

/// A text style with the body's `line-height: 1.5`, scaled for Android text size.
pub(crate) fn ts(f: Family, w: Weight, size: f32) -> TextStyle {
    TextStyle::web(f, w, size).line_height(1.5)
}

/// A flex column with `gap`.
pub(crate) fn col<R>(ui: &mut Ui, gap: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = gap;
        add(ui)
    })
    .inner
}

/// One line of text (no wrap) in a box `line-height` tall.
pub(crate) fn line(ui: &mut Ui, st: TextStyle, text: &str, colour: Color32) -> Response {
    let g = st.galley(ui, text, colour);
    let h = st.size * st.line_height.unwrap_or(1.5);
    let (r, resp) = ui.allocate_exact_size(
        vec2(g.size().x.min(ui.available_width()), h),
        Sense::hover(),
    );
    ui.painter().with_clip_rect(r.expand(2.0)).galley(
        pos2(r.left(), r.center().y - g.size().y / 2.0),
        g,
        colour,
    );
    resp
}

/// Wrapped text at the available width.
pub(crate) fn para(ui: &mut Ui, st: TextStyle, text: &str, colour: Color32) {
    let g = st.galley_wrapped(ui, text, colour, ui.available_width());
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, colour);
}

/// `.field-hint`: consistent 12 px muted body text across all settings tabs.
pub(crate) fn hint(ui: &mut Ui, pal: &Palette, text: &str) {
    para(
        ui,
        TextStyle::web(Family::Sans, Weight::W400, 12.0).line_height(1.45),
        text,
        pal.text_muted,
    );
}

/// `.field-label`: 12 px 600 `--text-secondary`.
pub(crate) fn field_label(ui: &mut Ui, pal: &Palette, text: &str) {
    para(
        ui,
        ts(Family::Sans, Weight::W600, 12.0),
        text,
        pal.text_secondary,
    );
}

/// A `.field-label` with `<code>` parts (mono).
pub(crate) fn label_parts(ui: &mut Ui, pal: &Palette, parts: &[(&str, bool)]) {
    let mut job = egui::text::LayoutJob::default();
    for (text, code) in parts {
        let st = if *code {
            ts(Family::Mono, Weight::W600, 12.0)
        } else {
            ts(Family::Sans, Weight::W600, 12.0)
        };
        job.append(text, 0.0, st.format(pal.text_secondary));
    }
    job.wrap.max_width = ui.available_width();
    let g = ui.fonts_mut(|f| f.layout_job(job));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), g.size().y), Sense::hover());
    ui.painter().galley(r.min, g, pal.text_secondary);
}

/// `.field`: label + control, gap 4.
pub(crate) fn field<R>(
    ui: &mut Ui,
    pal: &Palette,
    label: &[(&str, bool)],
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    col(ui, 4.0, |ui| {
        label_parts(ui, pal, label);
        add(ui)
    })
}

/// `.sync-section`: 1 px top border, padding-top 16, gap 12.
pub(crate) fn section<R>(ui: &mut Ui, pal: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    let top = ui.cursor().top();
    let r = Rect::from_min_size(
        pos2(ui.max_rect().left(), top),
        vec2(ui.available_width(), 1.0),
    );
    ui.painter().rect_filled(r, 0.0, pal.border);
    ui.add_space(17.0);
    col(ui, 12.0, add)
}

/// `.settings-section-head`: 36 px tone icon tile + title (+ sub).
pub(crate) fn section_head(
    ui: &mut Ui,
    pal: &Palette,
    tone: Tone,
    icon: Icon,
    title: &str,
    sub: Option<&str>,
) {
    let w = ui.available_width();
    let text_w = w - 36.0 - 12.0;
    let tg = TextStyle::web(Family::Display, Weight::W700, 14.0)
        .line_height(1.3)
        .galley_wrapped(ui, title, pal.text, text_w);
    let sg = sub.map(|s| {
        TextStyle::web(Family::Sans, Weight::W400, 12.0)
            .line_height(1.45)
            .galley_wrapped(ui, s, pal.text_muted, text_w)
    });
    let text_h = tg.size().y + sg.as_ref().map_or(0.0, |g| g.size().y);
    let h = text_h.max(36.0);
    let (r, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
    let tile = Rect::from_min_size(pos2(r.left(), r.center().y - 18.0), vec2(36.0, 36.0));
    icon_tile(ui.painter(), (pal.tone(tone), pal.tone_2(tone)), icon, tile, 16.0);
    let mut y = r.center().y - text_h / 2.0;
    let x = tile.right() + 12.0;
    let th = tg.size().y;
    ui.painter().galley(pos2(x, y), tg, pal.text);
    y += th;
    if let Some(g) = sg {
        ui.painter().galley(pos2(x, y), g, pal.text_muted);
    }
}

/// What whoever holds a pairing link can do; Acrux shows the same words.
pub(crate) const PAIRING_WARNING: &str = "A paired device gets full control of the host: it can run commands, read and change files and use your signed-in agents. Pair only your own devices and keep the link private.";

/// A bordered surface box (`.pairing-box` etc.): `pad` (x, y), gap 8.
pub(crate) fn boxed<R>(
    ui: &mut Ui,
    pal: &Palette,
    pad: (i8, i8),
    gap: f32,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(pad.0, pad.1))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            col(ui, gap, add)
        });
    let r = inner.response.rect;
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(r, 8.0, pal.surface),
            Shape::rect_stroke(
                r,
                8.0,
                Stroke::new(1.0, pal.border),
                egui::StrokeKind::Inside,
            ),
        ]),
    );
    inner.inner
}

/// `.pairing-box`: padding 12, gap 8, `--surface`, 1 px `--border`, radius 8.
pub(crate) fn pbox<R>(ui: &mut Ui, pal: &Palette, add: impl FnOnce(&mut Ui) -> R) -> R {
    boxed(ui, pal, (12, 12), 8.0, add)
}

/// `.sync-actions` / `.peer-pills` (wrapping rows).
pub(crate) fn actions<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    wrap_row(ui, 8.0, add)
}
pub(crate) fn pills_row<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    wrap_row(ui, 4.0, add)
}
pub(crate) fn wrap_row<R>(ui: &mut Ui, gap: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        add(ui)
    })
    .inner
}

/// `.auth-inline-form`: a centred row, gap 8; `add` gets the row width.
pub(crate) fn inline_form<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui, f32) -> R) -> R {
    let w = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
        add(ui, w)
    })
    .inner
}

/// `.tool-pre` (+ `.sync-log` / `.diag-log` max height): code-bg box, mono text, scrolls.
pub(crate) fn pre(ui: &mut Ui, pal: &Palette, id: &str, text: &str, max_h: f32, size: f32) {
    let slot = ui.painter().add(Shape::Noop);
    let inner = egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical()
                .id_salt(id)
                .max_height(max_h - 18.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    para(
                        ui,
                        ts(Family::Mono, Weight::W400, size),
                        text,
                        pal.text_secondary,
                    );
                });
        });
    let r = inner.response.rect;
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(r, 8.0, pal.code_bg),
            Shape::rect_stroke(
                r,
                8.0,
                Stroke::new(1.0, pal.border),
                egui::StrokeKind::Inside,
            ),
        ]),
    );
}

/// A box tinted with `tone` (`.termux-req-box`): 8 corners, tone wash and border.
pub(crate) fn tinted_box<R>(ui: &mut Ui, pal: &Palette, tone: Tone, add: impl FnOnce(&mut Ui) -> R) -> R {
    let tone = pal.tone(tone);
    let slot = ui.painter().add(Shape::Noop);
    ui.add_space(8.0 - ui.spacing().item_spacing.y.min(8.0)); // margin-top 8 (inside a 12 gap: collapses into it)
    let inner = egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    });
    let r = inner.response.rect;
    ui.painter().set(
        slot,
        Shape::Vec(vec![
            Shape::rect_filled(r, 8.0, mix(tone, 0.08, pal.surface)),
            Shape::rect_stroke(r, 8.0, Stroke::new(1.0, mix(tone, 0.35, pal.border)), egui::StrokeKind::Inside),
        ]),
    );
    inner.inner
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Size {
    /// base `.btn-*`: 44 tall, padding 16, 14 px.
    Md,
    /// `.btn-sm`: 36, padding 12, 12 px.
    Sm,
    /// `.btn-xs`: 28, padding 12, 12 px, pill, gap 4.
    Xs,
    /// `.version-refresh-btn` (`.btn-xs` 26 tall, padding 8).
    Refresh,
}

/// (height, padding, font size, radius, gap, icon size)
pub(crate) fn size_spec(size: Size) -> (f32, f32, f32, f32, f32, f32) {
    match size {
        Size::Md => (44.0, 16.0, 14.0, 8.0, 8.0, 16.0),
        Size::Sm => (36.0, 12.0, 12.0, 8.0, 8.0, 14.0),
        Size::Xs => (28.0, 12.0, 12.0, 8.0, 4.0, 12.0),
        Size::Refresh => (26.0, 8.0, 12.0, 16.0, 4.0, 12.0),
    }
}

pub(crate) fn btn_width(ui: &Ui, size: Size, icon: Option<Icon>, text: &str) -> f32 {
    let (_, pad, fs, _, gap, isz) = size_spec(size);
    let g = TextStyle::new(Family::Sans, Weight::W600, fs).galley(ui, text, Color32::WHITE);
    pad * 2.0 + g.size().x + icon.map_or(0.0, |_| isz + gap)
}

/// `brightness(k)`.
pub(crate) fn bright(c: Color32, k: f32) -> Color32 {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    let f = |v: u8| ((v as f32 * k).round()).min(255.0) as u8;
    Color32::from_rgba_unmultiplied(f(r), f(g), f(b), a)
}

/// `.btn-primary|secondary|ghost|danger` in a size.
pub(crate) fn btn(
    ui: &mut Ui,
    pal: &Palette,
    kind: Kind,
    size: Size,
    icon: Option<Icon>,
    text: &str,
    enabled: bool,
) -> Response {
    let (h, _pad, fs, radius, gap, isz) = size_spec(size);
    let weight = if kind == Kind::Ghost {
        Weight::W500
    } else {
        Weight::W600
    };
    let st = TextStyle::new(Family::Sans, weight, fs);
    // Never wider than its row: a long label (a model name) is elided instead.
    let w = btn_width(ui, size, icon, text).min(ui.max_rect().width());
    let (rect, resp) = ui.allocate_exact_size(
        vec2(w, h),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, text));
    let hover = enabled && resp.hovered();
    let pressed = enabled && resp.is_pointer_button_down_on();
    let r = if pressed && kind != Kind::Ghost {
        Rect::from_center_size(rect.center(), rect.size() * 0.96)
    } else {
        rect
    };
    let mut p = ui.painter().clone();
    if !enabled {
        p.multiply_opacity(0.42);
    }
    let fg = match kind {
        Kind::Primary => pal.on_fill,
        Kind::Secondary => pal.text,
        Kind::Ghost if hover => pal.text,
        Kind::Ghost => pal.text_secondary,
        Kind::Danger => pal.danger,
    };
    match kind {
        Kind::Primary => {
            if enabled {
                fx::box_shadows(
                    &p,
                    r,
                    radius,
                    &[fx::BoxShadow::new(
                        0.0,
                        4.0,
                        16.0,
                        0.0,
                        fade(pal.agent[1], 0.35),
                    )],
                );
            }
            let g = if hover {
                Gradient::new(
                    pal.fill_grad.angle,
                    &pal.fill_grad
                        .stops()
                        .iter()
                        .map(|s| (s.pos, bright(s.color, 1.12)))
                        .collect::<Vec<_>>(),
                )
            } else {
                pal.fill_grad
            };
            theme::gradient_rect(&p, r, radius, &g);
            if enabled {
                fx::inset_highlight(&p, r, radius, 1.0, Color32::from_white_alpha(51));
            }
        }
        Kind::Secondary => {
            let g = if hover {
                Gradient::new(
                    120.0,
                    &[
                        (0.0, pal.surface_hover),
                        (1.0, mix(pal.agent[1], 0.16, pal.surface_raised)),
                    ],
                )
            } else {
                Gradient::new(
                    120.0,
                    &[
                        (0.0, pal.surface_raised),
                        (1.0, mix(pal.agent[1], 0.10, pal.surface)),
                    ],
                )
            };
            theme::gradient_rect(&p, r, radius, &g);
            p.rect_stroke(
                r,
                radius,
                Stroke::new(1.0, if hover { pal.border_strong } else { pal.border }),
                egui::StrokeKind::Inside,
            );
        }
        Kind::Ghost => {
            if hover || pressed {
                p.rect_filled(r, radius, pal.surface_raised);
            }
        }
        Kind::Danger => {
            let (a, b) = if hover { (0.26, 0.20) } else { (0.16, 0.12) };
            theme::gradient_rect(
                &p,
                r,
                radius,
                &Gradient::new(
                    120.0,
                    &[
                        (0.0, fade(pal.danger, a)),
                        (1.0, fade(pal.tone_2(Tone::Edit), b)),
                    ],
                ),
            );
            p.rect_stroke(
                r,
                radius,
                Stroke::new(1.0, fade(pal.danger, 0.4)),
                egui::StrokeKind::Inside,
            );
        }
    }
    let lead = icon.map_or(0.0, |_| isz + gap);
    let g = st.galley_ellipsized(ui, text, fg, w - lead - 2.0);
    let content_w = g.size().x + lead;
    let mut x = r.center().x - content_w / 2.0;
    if let Some(icon) = icon {
        paint_icon(&p, icon, pos2(x + isz / 2.0, r.center().y), isz, fg);
        x += isz + gap;
    }
    p.galley(pos2(x, r.center().y - g.size().y / 2.0), g, fg);
    resp
}

/// `.peer-pill-btn` (`.seg-active` when selected): 34 tall, pill, 12 px 600.
pub(crate) fn peer_pill(
    ui: &mut Ui,
    pal: &Palette,
    text: &str,
    icon: Option<Icon>,
    selected: bool,
) -> Response {
    let fg = if selected {
        pal.on_fill
    } else {
        pal.text_secondary
    };
    let g = TextStyle::new(Family::Sans, Weight::W600, 12.0).galley(ui, text, fg);
    let lead = if icon.is_some() { 12.0 + 6.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(vec2(24.0 + lead + g.size().x, 34.0), Sense::click());
    let label = if icon == Some(Icon::Plus) {
        format!("+ {text}")
    } else {
        text.to_owned()
    };
    resp.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::RadioButton, true, selected, &label)
    });
    pill_bg(ui, pal, rect, selected, resp.hovered());
    let mut x = rect.left() + 12.0;
    if let Some(icon) = icon {
        paint_icon(ui.painter(), icon, pos2(x + 6.0, rect.center().y), 12.0, fg);
        x += lead;
    }
    ui.painter()
        .galley(pos2(x, rect.center().y - g.size().y / 2.0), g, fg);
    resp
}

pub(crate) fn pill_bg(ui: &Ui, pal: &Palette, rect: Rect, selected: bool, hover: bool) {
    let p = ui.painter();
    let radius = pal.corners.pill(rect.height());
    if selected {
        fx::box_shadows(
            p,
            rect,
            radius,
            &[fx::BoxShadow::new(
                0.0,
                2.0,
                10.0,
                0.0,
                fade(pal.agent[1], 0.35),
            )],
        );
        theme::gradient_rect(p, rect, radius, &pal.fill_grad);
    } else {
        p.rect(
            rect,
            radius,
            pal.surface,
            Stroke::new(1.0, if hover { pal.border_strong } else { pal.border }),
            egui::StrokeKind::Inside,
        );
    }
}

/// `.segmented.font-switch`: full width, padding 3, gap 2, `flex: 1` buttons 36 tall.
pub(crate) fn segmented(
    ui: &mut Ui,
    pal: &Palette,
    id: &str,
    options: &[&str],
    selected: usize,
) -> Option<usize> {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::hover());
    let p = ui.painter();
    theme::gradient_rect(
        p,
        rect,
        16.0,
        &Gradient::new(
            120.0,
            &[
                (0.0, pal.surface_raised),
                (1.0, mix(pal.agent[1], 0.10, pal.surface)),
            ],
        ),
    );
    p.rect_stroke(
        rect,
        16.0,
        Stroke::new(1.0, pal.border),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(4.0);
    let n = options.len() as f32;
    let bw = (inner.width() - 2.0 * (n - 1.0)) / n;
    let mut out = None;
    for (i, label) in options.iter().enumerate() {
        let r = Rect::from_min_size(
            pos2(inner.left() + i as f32 * (bw + 2.0), inner.top()),
            vec2(bw, 36.0),
        );
        let resp = ui.interact(r, Id::unique(("seg", id, i)), Sense::click());
        let sel = i == selected;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, sel, *label));
        let fg = if sel {
            pal.on_fill
        } else if resp.hovered() {
            pal.text
        } else {
            pal.text_secondary
        };
        if sel {
            fx::box_shadows(
                ui.painter(),
                r,
                16.0,
                &[fx::BoxShadow::new(
                    0.0,
                    2.0,
                    10.0,
                    0.0,
                    fade(pal.agent[1], 0.35),
                )],
            );
            theme::gradient_rect(ui.painter(), r, 16.0, &pal.fill_grad);
        }
        let g = TextStyle::web(Family::Sans, Weight::W600, 12.0).galley(ui, label, fg);
        ui.painter().galley(r.center() - g.size() / 2.0, g, fg);
        if resp.clicked() && !sel {
            out = Some(i);
        }
    }
    out
}

/// The box of [`checkbox_row`].
pub(crate) fn paint_checkbox(p: &egui::Painter, pal: &Palette, bx: Rect, checked: bool) {
    if checked {
        p.rect_filled(bx, 4.0, pal.agent[1]);
        let pts = [
            pos2(bx.left() + 4.0, bx.center().y + 0.5),
            pos2(bx.left() + 7.5, bx.bottom() - 4.5),
            pos2(bx.right() - 3.5, bx.top() + 4.5),
        ];
        p.add(Shape::line(pts.to_vec(), Stroke::new(2.2, pal.on_fill)));
    } else {
        p.rect(
            bx,
            4.0,
            pal.surface,
            Stroke::new(1.5, pal.border_strong),
            egui::StrokeKind::Inside,
        );
    }
}

/// `.checkbox-row` (`.checkbox-sub` = 12 px 400 secondary): Chromium's checkbox, 18 px,
/// `accent-color: var(--agent-2)`. Returns whether it changed.
pub(crate) fn checkbox_row(
    ui: &mut Ui,
    pal: &Palette,
    checked: &mut bool,
    label: &str,
    sub: bool,
    enabled: bool,
) -> bool {
    let st = if sub {
        ts(Family::Sans, Weight::W400, 12.0)
    } else {
        ts(Family::Sans, Weight::W500, 14.0)
    };
    let colour = if sub { pal.text_secondary } else { pal.text };
    let w = ui.available_width();
    let g = st.galley_wrapped(ui, label, colour, w - 26.0);
    let h = g.size().y.max(36.0);
    let (rect, resp) = ui.allocate_exact_size(
        vec2(w, h),
        if enabled {
            Sense::click()
        } else {
            Sense::hover()
        },
    );
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, enabled, *checked, label));
    let mut p = ui.painter().clone();
    if !enabled {
        p.multiply_opacity(0.5);
    }
    let bx = Rect::from_min_size(pos2(rect.left(), rect.center().y - 9.0), vec2(18.0, 18.0));
    paint_checkbox(&p, pal, bx, *checked);
    p.galley(
        pos2(bx.right() + 8.0, rect.center().y - g.size().y / 2.0),
        g,
        colour,
    );
    if enabled && resp.clicked() {
        *checked = !*checked;
        return true;
    }
    false
}

pub(crate) struct InputOut {
    pub changed: bool,
    pub submitted: bool,
}

/// `.text-input` (`.mono-input`): 44 tall box around a native field (or, while the sheet moves,
/// the text painted in its place).
#[allow(clippy::too_many_arguments)]
pub(crate) fn input(
    ui: &mut Ui,
    pal: &Palette,
    live: bool,
    id: impl Into<String>,
    value: &mut String,
    hint_text: &str,
    kind: FieldKind,
    mono: bool,
) -> InputOut {
    input_h(ui, pal, live, id.into(), value, hint_text, kind, mono, 44.0)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn input_h(
    ui: &mut Ui,
    pal: &Palette,
    live: bool,
    id: String,
    value: &mut String,
    hint_text: &str,
    kind: FieldKind,
    mono: bool,
    h: f32,
) -> InputOut {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let slot = ui.painter().add(Shape::Noop);
    let fs: f32 = if mono { 12.0 } else { 14.0 };
    let field_kind = if mono && kind != FieldKind::Secret {
        FieldKind::Code
    } else {
        kind
    };
    let fh = (fs * 1.35).round();
    let inner = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.center().y - fh / 2.0),
        vec2(rect.width() - 24.0, fh),
    );
    let mut out = InputOut {
        changed: false,
        submitted: false,
    };
    let mut focused = false;
    let opts = TextFieldOptions {
        hint: hint_text,
        kind: field_kind,
        font_size: fs,
        text_colour: pal.text,
        hint_colour: pal.text_muted,
        accent: pal.agent[1],
        ..Default::default()
    };
    if live {
        // A detached child: `scope_builder` would move the cursor back up to the text's bottom,
        // so whatever follows would overlap the box.
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let o = text_field(&mut child, id, value, &opts);
        out = InputOut {
            changed: o.changed,
            submitted: o.submitted,
        };
        focused = o.focused;
    } else {
        crate::text_field::paint_hidden_field(ui, inner, value, &opts, true);
    }
    let mut shapes = Vec::new();
    if focused {
        let ring = egui::Shadow {
            offset: [0, 0],
            blur: 0,
            spread: 3,
            color: pal.agent_soft,
        };
        shapes.push(ring.as_shape(rect, egui::CornerRadius::same(8)).into());
    }
    shapes.push(Shape::rect_filled(rect, 8.0, pal.surface));
    shapes.push(Shape::rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, if focused { pal.agent[1] } else { pal.border }),
        egui::StrokeKind::Inside,
    ));
    ui.painter().set(slot, Shape::Vec(shapes));
    out
}

/// A multiline text input using the same field surface as [`input`], wrapping across `rows` lines.
#[allow(clippy::too_many_arguments)]
pub(crate) fn input_multiline(
    ui: &mut Ui,
    pal: &Palette,
    live: bool,
    id: impl Into<String>,
    value: &mut String,
    hint_text: &str,
    rows: usize,
) -> InputOut {
    let fs: f32 = 13.5;
    let line_h = (fs * 1.4).round();
    let pad_y = 10.0;
    let h = line_h * rows.max(2) as f32 + pad_y * 2.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let slot = ui.painter().add(Shape::Noop);
    let inner = Rect::from_min_size(
        pos2(rect.left() + 12.0, rect.top() + pad_y),
        vec2(rect.width() - 24.0, (rect.height() - pad_y * 2.0).max(line_h)),
    );
    let mut out = InputOut {
        changed: false,
        submitted: false,
    };
    let mut focused = false;
    let opts = TextFieldOptions {
        hint: hint_text,
        kind: FieldKind::Text,
        multiline: true,
        max_rows: rows.max(2),
        font_size: fs,
        text_colour: pal.text,
        hint_colour: pal.text_muted,
        accent: pal.agent[1],
        ..Default::default()
    };
    if live {
        let mut child = ui.new_child(
            UiBuilder::new()
                .max_rect(inner)
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        let o = text_field(&mut child, id.into(), value, &opts);
        out = InputOut {
            changed: o.changed,
            submitted: o.submitted,
        };
        focused = o.focused;
    } else {
        crate::text_field::paint_hidden_field(ui, inner, value, &opts, true);
    }
    let mut shapes = Vec::new();
    if focused {
        let ring = egui::Shadow {
            offset: [0, 0],
            blur: 0,
            spread: 3,
            color: pal.agent_soft,
        };
        shapes.push(ring.as_shape(rect, egui::CornerRadius::same(8)).into());
    }
    shapes.push(Shape::rect_filled(rect, 8.0, pal.surface));
    shapes.push(Shape::rect_stroke(
        rect,
        8.0,
        Stroke::new(1.0, if focused { pal.agent[1] } else { pal.border }),
        egui::StrokeKind::Inside,
    ));
    ui.painter().set(slot, Shape::Vec(shapes));
    out
}

/// A `<select class="text-input">`: the closed box with its chevron; the options open inline
/// below it (an overlay would cover the native fields underneath).
pub(crate) fn select<T: Copy + PartialEq>(
    ui: &mut Ui,
    pal: &Palette,
    id: &str,
    options: &[(T, &str)],
    value: T,
    open: &mut bool,
) -> Option<T> {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let cur = options.iter().find(|o| o.0 == value).map_or("", |o| o.1);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, cur));
    let p = ui.painter();
    p.rect(
        rect,
        8.0,
        pal.surface,
        Stroke::new(1.0, if *open { pal.agent[1] } else { pal.border }),
        egui::StrokeKind::Inside,
    );
    let g = TextStyle::new(Family::Sans, Weight::W400, 14.0).galley(ui, cur, pal.text);
    p.galley(
        pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0),
        g,
        pal.text,
    );
    paint_icon(
        p,
        Icon::ChevronDown,
        pos2(rect.right() - 16.0, rect.center().y),
        14.0,
        pal.text,
    );
    if resp.clicked() {
        *open = !*open;
    }
    let mut out = None;
    if *open {
        boxed(ui, pal, (4, 4), 2.0, |ui| {
            for (v, label) in options {
                let (r, resp) =
                    ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::click());
                resp.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::ListBoxOption, true, *v == value, *label)
                });
                if *v == value {
                    ui.painter().rect_filled(r, 6.0, pal.agent_soft);
                } else if resp.hovered() {
                    ui.painter().rect_filled(r, 6.0, pal.surface_raised);
                }
                let g =
                    TextStyle::new(Family::Sans, Weight::W400, 14.0).galley(ui, label, pal.text);
                ui.painter().galley(
                    pos2(r.left() + 8.0, r.center().y - g.size().y / 2.0),
                    g,
                    pal.text,
                );
                if resp.clicked() {
                    out = Some(*v);
                    *open = false;
                }
            }
        });
        let _ = id;
    }
    out
}

/// `.custom-color-grid`: [`color_field`]s (label, value, default) two to a row; `group` keeps
/// equal labels of different grids apart. Returns whether any changed.
pub(crate) fn color_grid(ui: &mut Ui, pal: &Palette, live: bool, group: &str, cells: &mut [(&str, &mut String, String)]) -> bool {
    let cw = (ui.available_width() - 8.0) / 2.0;
    let mut any = false;
    for pair in cells.chunks_mut(2) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            for (label, value, default) in pair {
                ui.allocate_ui_with_layout(
                    vec2(cw, 42.0),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        any |= color_field(ui, pal, live, (group, label), value, default);
                    },
                );
            }
        });
    }
    any
}

/// `.color-field`: label, hex field, swatch (the web's `<input type=color>` is 28x24). While the
/// field is empty, `default` is its hint and swatch.
pub(crate) fn color_field(ui: &mut Ui, pal: &Palette, live: bool, (group, label): (&str, &str), value: &mut String, default: &str) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
    let p = ui.painter();
    p.rect(
        rect,
        8.0,
        pal.surface,
        Stroke::new(1.0, pal.border),
        egui::StrokeKind::Inside,
    );
    let g = TextStyle::new(Family::Sans, Weight::W400, 12.0).galley(ui, label, pal.text_secondary);
    let lw = g.size().x;
    p.galley(
        pos2(rect.left() + 12.0, rect.center().y - g.size().y / 2.0),
        g,
        pal.text_secondary,
    );
    let sw = Rect::from_min_size(
        pos2(rect.right() - 12.0 - 28.0, rect.center().y - 12.0),
        vec2(28.0, 24.0),
    );
    let shown = if value.trim().is_empty() { default } else { value.as_str() };
    let swatch = valid_hex(shown).unwrap_or(Color32::TRANSPARENT);
    p.rect(
        sw.shrink(2.0),
        3.0,
        swatch,
        Stroke::new(1.0, pal.border_strong),
        egui::StrokeKind::Outside,
    );
    let fr = Rect::from_min_max(
        pos2(rect.left() + 12.0 + lw + 8.0, rect.top() + 1.0),
        pos2(sw.left() - 8.0, rect.bottom() - 1.0),
    );
    let mut changed = false;
    if fr.width() > 30.0 {
        {
            let mut field_ui = ui.new_child(UiBuilder::new().max_rect(fr));
            let ui = &mut field_ui;
            let fh = 17.0;
            let inner = Rect::from_min_size(
                pos2(fr.left(), fr.center().y - fh / 2.0),
                vec2(fr.width(), fh),
            );
            if live {
                ui.scope_builder(UiBuilder::new().max_rect(inner), |ui| {
                    let opts = TextFieldOptions {
                        hint: default,
                        kind: FieldKind::Code,
                        font_size: 12.0,
                        text_colour: pal.text,
                        hint_colour: pal.text_muted,
                        accent: pal.agent[1],
                        ..Default::default()
                    };
                    changed = text_field(ui, ("custom-colour", group, label), value, &opts).changed;
                });
            } else {
                let (text, colour) = if value.is_empty() {
                    (default, pal.text_muted)
                } else {
                    (value.as_str(), pal.text)
                };
                let g = TextStyle::new(Family::Mono, Weight::W400, 12.0).galley(ui, text, colour);
                ui.painter().galley(
                    pos2(inner.left(), inner.center().y - g.size().y / 2.0),
                    g,
                    colour,
                );
            }
        }
    }
    changed
}

/// Rounded rect with a dashed 1 px border (`border-style: dashed`).
pub(crate) fn dashed_rrect(p: &egui::Painter, r: Rect, radius: f32, colour: Color32) {
    let stroke = Stroke::new(1.0, colour);
    let r = r.shrink(0.5);
    let (dash, gap) = (3.0, 3.0);
    for (a, b) in [
        (
            pos2(r.left() + radius, r.top()),
            pos2(r.right() - radius, r.top()),
        ),
        (
            pos2(r.right(), r.top() + radius),
            pos2(r.right(), r.bottom() - radius),
        ),
        (
            pos2(r.right() - radius, r.bottom()),
            pos2(r.left() + radius, r.bottom()),
        ),
        (
            pos2(r.left(), r.bottom() - radius),
            pos2(r.left(), r.top() + radius),
        ),
    ] {
        p.extend(Shape::dashed_line(&[a, b], stroke, dash, gap));
    }
    for (c, start) in [
        (pos2(r.left() + radius, r.top() + radius), 180.0f32),
        (pos2(r.right() - radius, r.top() + radius), 270.0),
        (pos2(r.right() - radius, r.bottom() - radius), 0.0),
        (pos2(r.left() + radius, r.bottom() - radius), 90.0),
    ] {
        let pts: Vec<_> = (0..=6)
            .map(|i| {
                let a = (start + 90.0 * i as f32 / 6.0).to_radians();
                c + vec2(a.cos(), a.sin()) * radius
            })
            .collect();
        p.add(Shape::line(pts, stroke));
    }
}

/// Draws a crisp, scanner-friendly QR code (dark modules on a white quiet zone) for `data`.
pub(crate) fn paint_qr_code(ui: &mut Ui, data: &str) {
    let Ok(code) = qrcode::QrCode::new(data.as_bytes()) else {
        line(
            ui,
            ts(Family::Sans, Weight::W400, 12.0),
            "Could not encode QR code",
            style_danger(ui),
        );
        return;
    };
    let n = code.width();
    let quiet = 4usize;
    let total = n + quiet * 2;
    let side = ui.available_width().clamp(140.0, 210.0);
    let cell = (side / total as f32).floor().max(2.0);
    let exact = cell * total as f32;
    let (rect, _) = ui.allocate_exact_size(vec2(exact, exact), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, 8.0, Color32::WHITE);
    for y in 0..n {
        for x in 0..n {
            if code[(x, y)] == qrcode::Color::Dark {
                let min = pos2(
                    rect.left() + (x + quiet) as f32 * cell,
                    rect.top() + (y + quiet) as f32 * cell,
                );
                painter.rect_filled(
                    Rect::from_min_size(min, vec2(cell, cell)),
                    0.0,
                    Color32::BLACK,
                );
            }
        }
    }
}

pub(crate) fn style_danger(ui: &Ui) -> Color32 {
    crate::style::current(ui.ctx()).map_or(crate::style::DANGER, |p| p.danger)
}

pub(crate) fn valid_hex(s: &str) -> Option<Color32> {
    let h = s.trim().strip_prefix('#')?;
    (h.len() == 6)
        .then(|| u32::from_str_radix(h, 16).ok())
        .flatten()
        .map(theme::hex)
}

/// A tappable card for one of a few big choices: tone tile with an icon, title, a sentence, chevron.
pub(crate) fn choice_card(ui: &mut Ui, pal: &Palette, tone: Tone, icon: Icon, title: &str, text: &str) -> Response {
    choice_card_with(ui, pal, (pal.tone(tone), pal.tone_2(tone)), icon, title, text, None)
}

/// A choice card that can be ticked (pick several): a ring that fills with a check when `on`.
pub(crate) fn choice_card_toggle(ui: &mut Ui, pal: &Palette, hues: [Color32; 2], icon: Icon, title: &str, text: &str, on: bool) -> Response {
    choice_card_with(ui, pal, (hues[0], hues[1]), icon, title, text, Some(on))
}

fn choice_card_with(ui: &mut Ui, pal: &Palette, (c, c2): (Color32, Color32), icon: Icon, title: &str, text: &str, tick: Option<bool>) -> Response {
    let w = ui.available_width();
    let text_w = (w - 16.0 - 40.0 - 12.0 - 8.0 - 16.0 - 12.0).max(80.0);
    let tg = TextStyle::web(Family::Display, Weight::W700, 16.0).line_height(1.3).galley_wrapped(ui, title, pal.text, text_w);
    let sg = TextStyle::web(Family::Sans, Weight::W400, 13.0).line_height(1.45).galley_wrapped(ui, text, pal.text_secondary, text_w);
    let text_h = tg.size().y + 2.0 + sg.size().y;
    let (rect, resp) = ui.allocate_exact_size(vec2(w, (text_h + 28.0).max(72.0)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let r = if resp.is_pointer_button_down_on() { rect.shrink2(rect.size() * 0.01) } else { rect };
    let p = ui.painter();
    let radius = pal.corners.card;
    p.rect_filled(r, radius, pal.glass);
    theme::gradient_rect(p, r, radius, &Gradient::new(90.0, &[(0.0, fade(c, 0.14)), (0.8, Color32::TRANSPARENT), (1.0, Color32::TRANSPARENT)]));
    let active = resp.hovered() || resp.has_focus();
    p.rect_stroke(r, radius, Stroke::new(1.0, fade(c, if active { 0.65 } else { 0.32 })), egui::StrokeKind::Inside);
    let on = tick.map_or(0.0, |on| {
        let t = if fx::Fx::of(ui.ctx()).none() { f32::from(on) } else { ui.ctx().animate_bool_with_time(resp.id, on, 0.16) };
        if on { resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, true, title)); }
        t
    });
    if on > 0.0 {
        theme::gradient_rect(p, r, radius, &Gradient::new(90.0, &[(0.0, fade(c, 0.22 * on)), (1.0, fade(c2, 0.10 * on))]));
        p.rect_stroke(r, radius, Stroke::new(1.5, fade(c, 0.9 * on)), egui::StrokeKind::Inside);
    }
    let tile = Rect::from_min_size(pos2(r.left() + 16.0, r.center().y - 20.0), vec2(40.0, 40.0));
    icon_tile(p, (c, c2), icon, tile, 18.0);
    let x = tile.right() + 12.0;
    let y = r.center().y - text_h / 2.0;
    let th = tg.size().y;
    p.galley(pos2(x, y), tg, pal.text);
    p.galley(pos2(x, y + th + 2.0), sg, pal.text_secondary);
    if tick.is_some() {
        let centre = pos2(r.right() - 12.0 - 8.0, r.center().y);
        p.circle_filled(centre, 11.0 * on, c);
        p.circle_stroke(centre, 11.0, Stroke::new(1.5, mix(c, on, pal.text_muted)));
        if on > 0.0 {
            paint_icon(p, Icon::Check, centre, 14.0, pal.bg[0]);
        }
    } else {
        paint_icon(p, Icon::ChevronRight, pos2(r.right() - 12.0 - 8.0, r.center().y), 16.0, pal.text_muted);
    }
    resp
}

/// The rounded tone tile an icon sits on (section heads, choice cards).
fn icon_tile(p: &egui::Painter, (c, c2): (Color32, Color32), icon: Icon, tile: Rect, size: f32) {
    let wash = Gradient::new(135.0, &[(0.0, fade(c, 0.24)), (1.0, fade(c2, 0.24))]);
    theme::gradient_rect(p, tile, 10.0, &wash);
    paint_icon(p, icon, tile.center(), size, c);
}

/// A result in words on a tinted box: what happened and what to do (errors, success).
pub(crate) fn notice_box(ui: &mut Ui, pal: &Palette, colour: Color32, icon: Icon, text: &str) {
    egui::Frame::new()
        .fill(mix(colour, 0.10, pal.surface))
        .stroke(Stroke::new(1.0, mix(colour, 0.40, pal.border)))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let (r, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
                paint_icon(ui.painter(), icon, r.center(), 15.0, colour);
                para(ui, ts(Family::Sans, Weight::W400, 13.0), text, pal.text);
            });
        });
}
