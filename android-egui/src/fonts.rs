//! The web UI's typography: `--font-sans: Inter`, `--font-display: Space Grotesk`,
//! `--font-mono: JetBrains Mono` (bundled static TTFs, SIL OFL 1.1, `assets/fonts/`), Noto Emoji
//! as fallback, and the `[data-font='system']` switch (Settings -> Look -> Font).
//!
//! Usage: `fonts::font(Family::Display, Weight::W700, 16.0)` gives the `FontId` for CSS
//! `font-family: var(--font-display); font-weight: 700; font-size: 16px`. Letter spacing:
//! [`TextStyle::tracking`] (CSS `em`) -> `TextFormat::extra_letter_spacing`, e.g.
//! `TextStyle::new(Family::Display, Weight::W700, 12.0).tracking(0.06).galley(ui, "LABEL", c)`.
//! `FontFamily::Proportional` / `Monospace` (plain `ui.label`, `RichText`, `TextEdit`) are
//! Inter 400 / JetBrains Mono 400.
//!
//! Weights resolve like the browser does with the faces the web actually loads
//! (`web/src/main.tsx`: Inter 400 + 600, Space Grotesk 500 + 700, JetBrains Mono 400), using the
//! CSS font-matching rule ([`css_match`]): Inter 500 -> 400, Inter 700 -> 600, Space Grotesk 600
//! -> 700. Mono 600/700 is synthetic bold on the web; here it is JetBrains Mono Bold (close).
//!
//! System mode: Android loads `/system/fonts/Roboto-Regular.ttf` (variable `wght` axis on
//! Android 12+, else the static Roboto files) and `DroidSansMono.ttf` (what `monospace` maps to);
//! the desktop falls back to egui's own fonts. [`set_mode`] switches live; native `EditText`s
//! follow through [`crate::text_field::set_system_font`].

use crate::settings::FontMode;
use egui::epaint::text::{FontData, FontDefinitions, LayoutJob, TextFormat};
use egui::{Color32, FontFamily, FontId, Ui};
use std::sync::Arc;

// FONT PARITY: on Android, selected conversation text is redrawn by a native `TextView`
// (`native_text_overlay.rs`, `NaronTextOverlay.kt`). Any change to faces, weights, size scaling,
// line height, spacing or shaping here must be made there too (ARCHITECTURE.md,
// "Conversation text overlay").

/// CSS `font-family` token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    /// `--font-sans` (Inter): body text, controls.
    Sans,
    /// `--font-display` (Space Grotesk): titles, section labels, chips with display text.
    Display,
    /// `--font-mono` (JetBrains Mono): code, paths, terminal.
    Mono,
}

/// CSS `font-weight` values used by `styles.css`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Weight {
    W400 = 400,
    W500 = 500,
    W600 = 600,
    W700 = 700,
}

impl Weight {
    pub const ALL: [Weight; 4] = [Weight::W400, Weight::W500, Weight::W600, Weight::W700];
    pub fn css(self) -> u16 {
        self as u16
    }
}

/// The egui family name that stands for `family` at `weight` (the face behind it depends on the
/// font mode; the names stay the same so `FontId`s survive a live switch).
pub fn family_name(family: Family, weight: Weight) -> &'static str {
    use {Family::*, Weight::*};
    match (family, weight) {
        (Sans, W400) => "naron-sans-400",
        (Sans, W500) => "naron-sans-500",
        (Sans, W600) => "naron-sans-600",
        (Sans, W700) => "naron-sans-700",
        (Display, W400) => "naron-display-400",
        (Display, W500) => "naron-display-500",
        (Display, W600) => "naron-display-600",
        (Display, W700) => "naron-display-700",
        (Mono, W400) => "naron-mono-400",
        (Mono, W500) => "naron-mono-500",
        (Mono, W600) => "naron-mono-600",
        (Mono, W700) => "naron-mono-700",
    }
}

/// `FontId` for CSS family + weight + size (px = points).
pub fn font(family: Family, weight: Weight, size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(family_name(family, weight).into()))
}
/// `--font-sans` at `weight`.
pub fn sans(weight: Weight, size: f32) -> FontId {
    font(Family::Sans, weight, size)
}
/// `--font-display` at `weight`.
pub fn display(weight: Weight, size: f32) -> FontId {
    font(Family::Display, weight, size)
}
/// `--font-mono` at `weight`.
pub fn mono(weight: Weight, size: f32) -> FontId {
    font(Family::Mono, weight, size)
}

/// CSS `letter-spacing: <em>em` at `size` in points.
pub fn tracking(size: f32, em: f32) -> f32 {
    size * em
}

/// A CSS text style: family, weight, size, letter-spacing (em) and line-height (multiple).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub family: Family,
    pub weight: Weight,
    pub size: f32,
    /// `letter-spacing` in em (0 = normal).
    pub tracking_em: f32,
    /// `line-height` as a multiple of the size (`None` = the font's normal height).
    pub line_height: Option<f32>,
}

impl TextStyle {
    pub fn new(family: Family, weight: Weight, size: f32) -> Self {
        Self { family, weight, size, tracking_em: 0.0, line_height: None }
    }
    /// A web CSS size adjusted for Android's system text scale.
    pub fn web(family: Family, weight: Weight, size: f32) -> Self {
        Self::new(family, weight, web_size(size))
    }
    /// `letter-spacing: <em>em`.
    pub fn tracking(self, em: f32) -> Self {
        Self { tracking_em: em, ..self }
    }
    /// `line-height: <m>` (unitless multiple).
    pub fn line_height(self, m: f32) -> Self {
        Self { line_height: Some(m), ..self }
    }
    pub fn font_id(&self) -> FontId {
        font(self.family, self.weight, self.size)
    }
    pub fn format(&self, color: Color32) -> TextFormat {
        TextFormat {
            font_id: self.font_id(),
            extra_letter_spacing: tracking(self.size, self.tracking_em),
            line_height: self.line_height.map(|m| m * self.size),
            color,
            ..Default::default()
        }
    }
    /// A layout job; `max_width` = wrap width (`f32::INFINITY` for one line).
    pub fn job(&self, text: &str, color: Color32, max_width: f32) -> LayoutJob {
        let mut job = LayoutJob::single_section(text.to_owned(), self.format(color));
        job.wrap.max_width = max_width;
        job
    }
    /// One line of text, laid out (for custom widgets: `painter.galley(pos, g, color)`).
    pub fn galley(&self, ui: &Ui, text: &str, color: Color32) -> Arc<egui::Galley> {
        ui.fonts_mut(|f| f.layout_job(self.job(text, color, f32::INFINITY)))
    }
    /// Wrapped at `max_width`.
    pub fn galley_wrapped(&self, ui: &Ui, text: &str, color: Color32, max_width: f32) -> Arc<egui::Galley> {
        ui.fonts_mut(|f| f.layout_job(self.job(text, color, max_width)))
    }
    /// One line of text truncated with `…` at `max_width` (CSS `text-overflow: ellipsis`).
    pub fn galley_ellipsized(&self, ui: &Ui, text: &str, color: Color32, max_width: f32) -> Arc<egui::Galley> {
        let mut job = self.job(text, color, max_width.max(1.0));
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        ui.fonts_mut(|f| f.layout_job(job))
    }
    /// `RichText` in this style (no letter-spacing: `RichText` has none; use `galley` for that).
    pub fn rich(&self, text: impl Into<String>) -> egui::RichText {
        let mut r = egui::RichText::new(text).font(self.font_id());
        if let Some(m) = self.line_height {
            r = r.line_height(Some(m * self.size));
        }
        r
    }
}

/// The weight a native input's regular text renders at: 400 plus Android's Bold text adjustment.
pub(crate) fn input_weight() -> Weight {
    let desired = 400 + crate::platform::font_weight_adjustment();
    Weight::ALL.into_iter().min_by_key(|weight| (i32::from(weight.css()) - desired).abs()).unwrap_or(Weight::W400)
}

pub fn web_size(css_px: f32) -> f32 {
    css_px * crate::platform::font_scale()
}

/// CSS Fonts 4 font matching: which available weight the browser uses for `desired`.
pub fn css_match(available: &[u16], desired: u16) -> u16 {
    let mut sorted = available.to_vec();
    sorted.sort_unstable();
    if sorted.is_empty() {
        return desired;
    }
    if sorted.contains(&desired) {
        return desired;
    }
    let up = |from: u16, to: u16| sorted.iter().copied().find(|w| *w >= from && *w <= to);
    let down = |below: u16| sorted.iter().rev().copied().find(|w| *w < below);
    let pick = if (400..=500).contains(&desired) {
        up(desired, 500).or_else(|| down(desired)).or_else(|| up(501, u16::MAX))
    } else if desired < 400 {
        down(desired).or_else(|| up(desired, u16::MAX))
    } else {
        up(desired, u16::MAX).or_else(|| down(desired))
    };
    pick.unwrap_or(sorted[0])
}

// --- bundled faces (web/src/main.tsx loads exactly these weights) ---
const INTER_400: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const INTER_600: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");
const GROTESK_500: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk-Medium.ttf");
const GROTESK_700: &[u8] = include_bytes!("../assets/fonts/SpaceGrotesk-Bold.ttf");
const MONO_400: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf");
const MONO_700: &[u8] = include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf");
/// Caveat Medium (OFL), Latin and Cyrillic: the handwriting of `letter.rs`.
const CAVEAT_500: &[u8] = include_bytes!("../assets/fonts/Caveat-Medium.ttf");
const NOTO_EMOJI: &[u8] = include_bytes!("../assets/fonts/NotoEmoji.ttf");
/// Nerd Font symbols (v3.4.0, MIT/OFL): the Termux rice prompt capsules and icons in the terminal tabs.
const NERD_SYMBOLS: &[u8] = include_bytes!("../assets/fonts/SymbolsNerdFontMono-Regular.ttf");

/// For each family: (weight, font_data key) of the faces available in a mode.
type Faces = [Vec<(u16, String)>; 3];

/// Builds the font definitions for `mode`.
pub fn definitions(mode: FontMode) -> FontDefinitions {
    let mut defs = FontDefinitions::default();
    let tail_prop = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let tail_mono = defs.families.get(&FontFamily::Monospace).cloned().unwrap_or_default();
    let mut add = |key: &str, data: FontData| {
        defs.font_data.insert(key.to_owned(), Arc::new(data));
        key.to_owned()
    };
    add("noto_emoji", FontData::from_static(NOTO_EMOJI));
    add("nerd_symbols", FontData::from_static(NERD_SYMBOLS));
    add("caveat-500", FontData::from_static(CAVEAT_500));
    let faces: Faces = match mode {
        FontMode::System => system_faces(&mut add),
        FontMode::Default => [
            vec![(400, add("inter-400", FontData::from_static(INTER_400))), (600, add("inter-600", FontData::from_static(INTER_600)))],
            vec![(500, add("space-grotesk-500", FontData::from_static(GROTESK_500))), (700, add("space-grotesk-700", FontData::from_static(GROTESK_700)))],
            // the web synthesises mono bold from 400; the real Bold is the closest face
            vec![(400, add("jetbrains-mono-400", FontData::from_static(MONO_400))), (700, add("jetbrains-mono-700", FontData::from_static(MONO_700)))],
        ],
        FontMode::Geometric => {
            let g500 = add("space-grotesk-500", FontData::from_static(GROTESK_500));
            let g700 = add("space-grotesk-700", FontData::from_static(GROTESK_700));
            let m400 = add("jetbrains-mono-400", FontData::from_static(MONO_400));
            let m700 = add("jetbrains-mono-700", FontData::from_static(MONO_700));
            [
                vec![(500, g500.clone()), (700, g700.clone())],
                vec![(500, g500), (700, g700)],
                vec![(400, m400), (700, m700)],
            ]
        }
        FontMode::Mono => {
            let m400 = add("jetbrains-mono-400", FontData::from_static(MONO_400));
            let m700 = add("jetbrains-mono-700", FontData::from_static(MONO_700));
            [
                vec![(400, m400.clone()), (700, m700.clone())],
                vec![(400, m400.clone()), (700, m700.clone())],
                vec![(400, m400), (700, m700)],
            ]
        }
    };
    for (fi, family) in [Family::Sans, Family::Display, Family::Mono].into_iter().enumerate() {
        let avail: Vec<u16> = faces[fi].iter().map(|(w, _)| *w).collect();
        let tail = if family == Family::Mono { &tail_mono } else { &tail_prop };
        for weight in Weight::ALL {
            let w = css_match(&avail, weight.css());
            let mut list: Vec<String> = faces[fi].iter().filter(|(fw, _)| *fw == w).map(|(_, k)| k.clone()).collect();
            if family == Family::Mono {
                // Place Nerd Font symbols immediately after the primary mono face so egui's
                // built-in `emoji-icon-font` (which overlaps PUA codepoints) cannot shadow them.
                list.push("nerd_symbols".to_owned());
            }
            let rest: Vec<String> = tail.iter().filter(|k| !list.contains(k)).cloned().collect();
            list.extend(rest);
            list.push("noto_emoji".to_owned());
            defs.families.insert(FontFamily::Name(family_name(family, weight).into()), list);
        }
    }
    let sans = defs.families[&FontFamily::Name(family_name(Family::Sans, Weight::W400).into())].clone();
    let mono = defs.families[&FontFamily::Name(family_name(Family::Mono, Weight::W400).into())].clone();
    let hand = std::iter::once("caveat-500".to_owned()).chain(sans.iter().cloned()).collect();
    defs.families.insert(FontFamily::Name(crate::letter::HAND.into()), hand);
    defs.families.insert(FontFamily::Proportional, sans);
    defs.families.insert(FontFamily::Monospace, mono);
    defs
}

/// System faces: Roboto (+ DroidSansMono) on Android; egui's own fonts elsewhere.
fn system_faces(add: &mut dyn FnMut(&str, FontData) -> String) -> Faces {
    #[cfg(target_os = "android")]
    if let Some(faces) = android_system_faces(add) {
        return faces;
    }
    let _ = add;
    [vec![(400, "Ubuntu-Light".to_owned())], vec![(400, "Ubuntu-Light".to_owned())], vec![(400, "Hack".to_owned())]]
}

/// Bytes of `/system/fonts/<name>` (read once per process).
#[cfg(target_os = "android")]
fn system_font(name: &'static str) -> Option<egui::epaint::text::Blob> {
    use std::collections::HashMap;
    use std::sync::Mutex;
    static CACHE: Mutex<Option<HashMap<&'static str, Option<egui::epaint::text::Blob>>>> = Mutex::new(None);
    let mut cache = CACHE.lock().ok()?;
    cache
        .get_or_insert_with(HashMap::new)
        .entry(name)
        .or_insert_with(|| std::fs::read(format!("/system/fonts/{name}")).ok().map(|b| Arc::new(b) as egui::epaint::text::Blob))
        .clone()
}

#[cfg(target_os = "android")]
fn android_system_faces(add: &mut dyn FnMut(&str, FontData) -> String) -> Option<Faces> {
    use egui::epaint::text::{FontTweak, VariationCoords};
    let roboto = system_font("Roboto-Regular.ttf")?;
    let data = FontData::from_blob(roboto.clone(), 0);
    let variable = data.variation_axes().iter().any(|a| a.tag == "wght");
    let sans: Vec<(u16, String)> = if variable {
        // one instance per CSS weight (Android 12+: Roboto is a variable font)
        Weight::ALL
            .iter()
            .map(|w| {
                let tweak = FontTweak { coords: VariationCoords::new([(b"wght", w.css() as f32)]), ..Default::default() };
                (w.css(), add(&format!("system-sans-{}", w.css()), FontData::from_blob(roboto.clone(), 0).tweak(tweak)))
            })
            .collect()
    } else {
        let mut v = vec![(400, add("system-sans-400", data))];
        for (w, file) in [(500u16, "Roboto-Medium.ttf"), (700, "Roboto-Bold.ttf")] {
            if let Some(b) = system_font(file) {
                v.push((w, add(&format!("system-sans-{w}"), FontData::from_blob(b, 0))));
            }
        }
        v
    };
    let mono = match system_font("DroidSansMono.ttf") {
        Some(b) => vec![(400, add("system-mono-400", FontData::from_blob(b, 0)))],
        None => vec![(400, "Hack".to_owned())],
    };
    Some([sans.clone(), sans, mono])
}

#[derive(Clone, Copy, PartialEq)]
struct Installed(FontMode);

/// Installs the fonts for `mode` (call once at start; [`set_mode`] for later switches).
pub fn install(ctx: &egui::Context, mode: FontMode) {
    ctx.set_fonts(definitions(mode));
    ctx.data_mut(|d| d.insert_temp(egui::Id::unique("naron-font-mode"), Installed(mode)));
    crate::text_field::set_font_mode(mode);
}

/// Switches fonts live when `mode` differs from the installed one (cheap to call every frame).
pub fn set_mode(ctx: &egui::Context, mode: FontMode) {
    let current = ctx.data(|d| d.get_temp::<Installed>(egui::Id::unique("naron-font-mode")));
    if current != Some(Installed(mode)) {
        install(ctx, mode);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_matching_like_the_browser() {
        // Inter: 400 + 600 loaded
        assert_eq!(css_match(&[400, 600], 500), 400);
        assert_eq!(css_match(&[400, 600], 700), 600);
        assert_eq!(css_match(&[400, 600], 600), 600);
        // Space Grotesk: 500 + 700
        assert_eq!(css_match(&[500, 700], 400), 500);
        assert_eq!(css_match(&[500, 700], 600), 700);
        assert_eq!(css_match(&[500, 700], 700), 700);
        assert_eq!(css_match(&[400], 700), 400);
    }

    fn glyph_width(ctx: &egui::Context, id: FontId, text: &str) -> f32 {
        ctx.fonts_mut(|f| f.layout_no_wrap(text.into(), id, Color32::WHITE)).size().x
    }

    #[test]
    fn every_family_and_weight_resolves_and_differs() {
        let ctx = egui::Context::default();
        install(&ctx, FontMode::Default);
        let mut out = ctx.run_pass(egui::RawInput::default(), |ctx| {
            for f in [Family::Sans, Family::Display, Family::Mono] {
                for w in Weight::ALL {
                    assert!(glyph_width(ctx, font(f, w, 14.0), "Naron") > 20.0);
                }
            }
            // Inter 600 is wider than 400 (Space Grotesk keeps its advances across weights)
            let s = "Wide heading text";
            assert!(glyph_width(ctx, sans(Weight::W600, 14.0), s) > glyph_width(ctx, sans(Weight::W400, 14.0), s));
            // 700 on Inter uses the 600 face (the web loads no 700)
            assert_eq!(glyph_width(ctx, sans(Weight::W700, 14.0), s), glyph_width(ctx, sans(Weight::W600, 14.0), s));
            // monospace: every glyph the same advance
            assert_eq!(glyph_width(ctx, mono(Weight::W400, 13.0), "iiii"), glyph_width(ctx, mono(Weight::W400, 13.0), "WWWW"));
            // letter-spacing widens text
            let ui_less = ctx.fonts_mut(|f| f.layout_job(TextStyle::new(Family::Display, Weight::W700, 12.0).job("LABEL", Color32::WHITE, f32::INFINITY))).size().x;
            let ui_more = ctx.fonts_mut(|f| f.layout_job(TextStyle::new(Family::Display, Weight::W700, 12.0).tracking(0.06).job("LABEL", Color32::WHITE, f32::INFINITY))).size().x;
            assert!(ui_more > ui_less + 2.0);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn weights_map_to_the_faces_the_web_loads() {
        let defs = definitions(FontMode::Default);
        let face = |f: Family, w: Weight| defs.families[&FontFamily::Name(family_name(f, w).into())][0].clone();
        assert_eq!(face(Family::Sans, Weight::W400), "inter-400");
        assert_eq!(face(Family::Sans, Weight::W500), "inter-400");
        assert_eq!(face(Family::Sans, Weight::W700), "inter-600");
        assert_eq!(face(Family::Display, Weight::W400), "space-grotesk-500");
        assert_eq!(face(Family::Display, Weight::W600), "space-grotesk-700");
        assert_eq!(face(Family::Mono, Weight::W600), "jetbrains-mono-700");
        assert_eq!(defs.families[&FontFamily::Proportional][0], "inter-400");
        assert_eq!(defs.families[&FontFamily::Monospace][0], "jetbrains-mono-400");
        assert!(defs.families[&FontFamily::Proportional].contains(&"noto_emoji".to_owned()));
        let mono = &defs.families[&FontFamily::Monospace];
        let nerd_pos = mono.iter().position(|k| k == "nerd_symbols").expect("nerd_symbols in Monospace");
        assert_eq!(nerd_pos, 1, "nerd_symbols must come right after primary mono face before emoji-icon-font/Hack");
        assert!(!defs.families[&FontFamily::Proportional].contains(&"nerd_symbols".to_owned()));
    }

    #[test]
    fn monospace_renders_nerd_font_symbols() {
        let mut no_nerd = definitions(FontMode::Default);
        for list in no_nerd.families.values_mut() {
            list.retain(|k| k != "nerd_symbols");
        }
        let ctx_plain = egui::Context::default();
        ctx_plain.set_fonts(no_nerd);
        let ctx_nerd = egui::Context::default();
        install(&ctx_nerd, FontMode::Default);

        // Capsule caps (U+E0B6/E0B4), git branch (U+E0A0), Rust icon (U+E7A8)
        let probe = "\u{e0b6}\u{e0b4}\u{e0a0}\u{e7a8}";
        let plain_uvs = std::cell::Cell::new(Vec::new());
        let nerd_uvs = std::cell::Cell::new(Vec::new());
        let mut out1 = ctx_plain.run_pass(egui::RawInput::default(), |ctx| {
            let g = ctx.fonts_mut(|f| f.layout_no_wrap(probe.into(), mono(Weight::W400, 14.0), Color32::WHITE));
            plain_uvs.set(g.rows[0].glyphs.iter().map(|gl| gl.uv_rect.size).collect());
        });
        out1.textures_delta.clear();
        let mut out2 = ctx_nerd.run_pass(egui::RawInput::default(), |ctx| {
            let g = ctx.fonts_mut(|f| f.layout_no_wrap(probe.into(), mono(Weight::W400, 14.0), Color32::WHITE));
            nerd_uvs.set(g.rows[0].glyphs.iter().map(|gl| gl.uv_rect.size).collect());
        });
        out2.textures_delta.clear();
        assert_ne!(plain_uvs.into_inner(), nerd_uvs.into_inner(), "nerd_symbols fallback should supply real glyphs instead of tofu");
    }

    #[test]
    fn system_mode_switches_live() {
        let ctx = egui::Context::default();
        install(&ctx, FontMode::Default);
        let inter = std::cell::Cell::new(0.0);
        let mut out = ctx.run_pass(egui::RawInput::default(), |ctx| inter.set(glyph_width(ctx, sans(Weight::W400, 14.0), "Naron system")));
        out.textures_delta.clear();
        set_mode(&ctx, FontMode::System);
        let mut out = ctx.run_pass(egui::RawInput::default(), |ctx| {
            let sys = glyph_width(ctx, sans(Weight::W400, 14.0), "Naron system");
            assert!(sys > 20.0 && (sys - inter.get()).abs() > 0.1, "system face differs from Inter");
        });
        out.textures_delta.clear();
    }

    #[test]
    fn geometric_and_mono_font_sets_switch_sans_family() {
        let geom = definitions(FontMode::Geometric);
        assert_eq!(
            geom.families[&FontFamily::Name(family_name(Family::Sans, Weight::W400).into())][0],
            "space-grotesk-500"
        );
        let mono_defs = definitions(FontMode::Mono);
        assert_eq!(
            mono_defs.families[&FontFamily::Name(family_name(Family::Sans, Weight::W400).into())][0],
            "jetbrains-mono-400"
        );
        assert_eq!(
            mono_defs.families[&FontFamily::Name(family_name(Family::Display, Weight::W700).into())][0],
            "jetbrains-mono-700"
        );
    }
}
