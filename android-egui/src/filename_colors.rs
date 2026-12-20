//! Shared with Acrux. Resolve only filename styles, never icon or metadata colours.
use lscolors::{Color, LsColors, Style};
use serde_yaml_ng::Value;
use std::collections::HashMap;

#[derive(Default)]
pub(crate) struct Rules {
    overrides: HashMap<String, Style>,
    theme: HashMap<String, Style>,
    pub ls: Option<LsColors>,
}

fn color(v: &Value) -> Option<Color> {
    if let Some(map) = v.as_mapping() {
        if let Some(idx) = map.get(Value::String("Fixed".into())).and_then(Value::as_u64) {
            return idx.try_into().ok().map(Color::Fixed);
        }
        if let Some(rgb) = map.get(Value::String("Rgb".into())).and_then(Value::as_sequence)
            && rgb.len() == 3
        {
            let r = u8::try_from(rgb[0].as_u64()?).ok()?;
            let g = u8::try_from(rgb[1].as_u64()?).ok()?;
            let b = u8::try_from(rgb[2].as_u64()?).ok()?;
            return Some(Color::RGB(r, g, b));
        }
    }
    let s = v.as_str().unwrap_or_default().trim();
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6 {
            let n = u32::from_str_radix(hex, 16).ok()?;
            return Some(Color::RGB((n >> 16) as u8, (n >> 8) as u8, n as u8));
        }
        if hex.len() == 3 {
            let n = u16::from_str_radix(hex, 16).ok()?;
            let expand = |d: u16| (d as u8) * 17;
            return Some(Color::RGB(expand((n >> 8) & 0xf), expand((n >> 4) & 0xf), expand(n & 0xf)));
        }
    }
    let names = [
        "black",
        "red",
        "green",
        "yellow",
        "blue",
        "purple",
        "cyan",
        "white",
        "darkgray",
        "lightred",
        "lightgreen",
        "lightyellow",
        "lightblue",
        "lightpurple",
        "lightcyan",
        "lightgray",
    ];
    let key = s
        .to_ascii_lowercase()
        .replace(['_', '-', ' '], "")
        .replace("bright", "light")
        .replace("magenta", "purple")
        .replace("grey", "gray");
    let idx = names
        .iter()
        .position(|x| *x == key)
        .map(|i| i as u8)
        .or_else(|| s.parse().ok())
        .or_else(|| v.as_u64()?.try_into().ok())?;
    Some(Color::Fixed(idx))
}

fn yaml_style(v: &Value) -> Option<Style> {
    let v = v.get("filename").unwrap_or(v);
    let mut style = Style {
        foreground: color(&v["foreground"]),
        background: color(&v["background"]),
        ..Default::default()
    };
    let flag = |k: &str| v[k].as_bool() == Some(true);
    let f = &mut style.font_style;
    f.bold = flag("is_bold");
    f.dimmed = flag("is_dimmed");
    f.italic = flag("is_italic");
    f.underline = flag("is_underline");
    f.strikethrough = flag("is_strikethrough");
    (style != Style::default()).then_some(style)
}

impl Rules {
    pub fn from_reply(v: &serde_json::Value) -> Self {
        let field = |key: &str| v[key].as_str().unwrap_or_default();
        Self::new(field("ezaColors"), field("ezaTheme"), field("lsColors"))
    }

    pub fn new(eza: &str, yaml: &str, ls: &str) -> Self {
        let mut rules = Self {
            ls: (!ls.trim().is_empty()).then(|| LsColors::from_string(ls)),
            ..Default::default()
        };
        for pair in eza.split(':') {
            if let Some((key, value)) = pair.split_once('=')
                && !key.is_empty()
                && let Some(style) = Style::from_ansi_sequence(value)
            {
                rules.overrides.insert(key.to_owned(), style);
            }
        }
        let yaml = yaml.strip_prefix('\u{feff}').unwrap_or(yaml);
        if yaml.len() <= 65536
            && let Ok(root) = serde_yaml_ng::from_str::<Value>(yaml)
        {
            for section in ["extensions", "filenames", "filekinds", "file_type"] {
                if let Some(map) = root[section].as_mapping() {
                    for (key, val) in map {
                        if let (Some(key), Some(style)) = (key.as_str(), yaml_style(val)) {
                            let stored = if section == "extensions" {
                                key.to_ascii_lowercase()
                            } else {
                                key.to_owned()
                            };
                            rules.theme.insert(format!("{section}/{stored}"), style);
                        }
                    }
                }
            }
        }
        rules
    }

    pub fn eza(&self, path: &str, kind: &str) -> Option<&Style> {
        let name = path.rsplit(['/', '\\']).next()?;
        let (kind_name, category, code) = match kind {
            "di" => ("directory", "", ""),
            "ln" => ("symlink", "", ""),
            "ex" => ("executable", "", ""),
            _ => {
                let (category, code) = category(name);
                ("normal", category, code)
            }
        };
        let o = &self.overrides;
        let t = &self.theme;
        if kind == "fi" {
            if name.len() > 2
                && let Some(s) = o.get(name)
            {
                return Some(s);
            }
            for (i, _) in name.match_indices('.') {
                if let Some(s) = o.get(&format!("*{}", &name[i..])) {
                    return Some(s);
                }
            }
        }
        o.get(code)
            .or_else(|| o.get(kind))
            .or_else(|| t.get(&format!("filenames/{name}")))
            .or_else(|| {
                if kind == "fi" {
                    name.rsplit_once('.')
                        .and_then(|(_, ext)| t.get(&format!("extensions/{}", ext.to_ascii_lowercase())))
                } else {
                    None
                }
            })
            .or_else(|| t.get(&format!("file_type/{category}")))
            .or_else(|| t.get(&format!("filekinds/{kind_name}")))
    }
}

fn category(name: &str) -> (&'static str, &'static str) {
    if matches!(
        name,
        "Makefile"
            | "README.md"
            | "README"
            | "Dockerfile"
            | "Cargo.toml"
            | "CMakeLists.txt"
            | "build.gradle"
            | "package.json"
    ) {
        return ("build", "bu");
    }
    let ext = name.rsplit_once('.').map_or("", |(_, e)| e);
    match ext.to_ascii_lowercase().as_str() {
        "jpg" | "jpeg" | "png" | "webp" | "gif" | "bmp" | "svg" | "ico" | "avif" | "tiff" => {
            ("image", "im")
        }
        "mp4" | "webm" | "mkv" | "avi" | "mov" => ("video", "vi"),
        "mp3" | "ogg" | "opus" | "m4a" => ("music", "mu"),
        "wav" | "flac" | "alac" => ("lossless", "lo"),
        "pem" | "key" | "gpg" | "asc" => ("crypto", "cr"),
        "pdf" | "doc" | "docx" | "odt" | "xlsx" | "pptx" => ("document", "do"),
        "zip" | "tar" | "gz" | "xz" | "bz2" | "7z" | "rar" | "zst" => ("compressed", "co"),
        "tmp" | "bak" | "swp" => ("temp", "tm"),
        "o" | "class" | "so" | "dll" | "pyc" | "rlib" => ("compiled", "cm"),
        "rs" | "py" | "cpp" | "c" | "h" | "hpp" | "go" | "js" | "ts" | "jsx" | "tsx" | "java"
        | "kt" | "sh" | "rb" | "lua" | "cs" | "swift" | "php" | "zig" => ("source", "sc"),
        _ => ("", ""),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filename_colors_precedence() {
        let r = Rules::new(
            "*.rs=31:im=35:*.py=bad",
            "extensions:\n  rs: {filename: {foreground: Yellow}}\n  py: {filename: {foreground: LightYellow}}\nfilenames:\n  main.py: {filename: {foreground: '#123456'}}",
            "*.md=32",
        );
        let fg = |n| r.eza(n, "fi").unwrap().foreground;
        assert_eq!(fg("lib.rs"), Some(Color::Red));
        assert_eq!(fg("a.py"), Some(Color::Fixed(11)));
        assert_eq!(fg("src/main.py"), Some(Color::RGB(18, 52, 86)));
        assert_eq!(fg("photo.png"), Some(Color::Magenta));
        assert!(r.eza("a.md", "fi").is_none());
        assert_eq!(
            r.ls.unwrap().style_for_str("a.md").unwrap().foreground,
            Some(Color::Green)
        );
        assert!(Rules::new("", "[bad", "").eza("", "fi").is_none());
    }

    #[test]
    fn parses_full_eza_theme_with_empty_sections_bom_and_case_insensitive_extensions() {
        let yaml = "\u{feff}colourful: true\n\
            filekinds:\n  normal: {foreground: Default}\n  directory: {foreground: Cyan}\n  executable: {foreground: Green, is_bold: true}\n\
            file_type:\n  image: {foreground: LightGreen}\n  source: {foreground: Yellow, is_bold: true}\n\
            filenames:\n\n\
            extensions:\n  rs: {filename: {foreground: Yellow}}\n  cpp: {filename: {foreground: Blue}}\n  py: {filename: {foreground: light_yellow}}\n  c: {filename: {foreground: LightGray}}\n  h: {filename: {foreground: '#abc'}}\n";
        let r = Rules::new("", yaml, "");
        assert_eq!(r.eza("src", "di").unwrap().foreground, Some(Color::Fixed(6)));
        assert_eq!(r.eza("run.sh", "ex").unwrap().foreground, Some(Color::Fixed(2)));
        assert_eq!(r.eza("main.rs", "fi").unwrap().foreground, Some(Color::Fixed(3)));
        assert_eq!(r.eza("MAIN.RS", "fi").unwrap().foreground, Some(Color::Fixed(3)));
        assert_eq!(r.eza("app.cpp", "fi").unwrap().foreground, Some(Color::Fixed(4)));
        assert_eq!(r.eza("tool.py", "fi").unwrap().foreground, Some(Color::Fixed(11)));
        assert_eq!(r.eza("mod.c", "fi").unwrap().foreground, Some(Color::Fixed(15)));
        assert_eq!(r.eza("mod.h", "fi").unwrap().foreground, Some(Color::RGB(0xaa, 0xbb, 0xcc)));
        assert_eq!(r.eza("pic.png", "fi").unwrap().foreground, Some(Color::Fixed(10)));
        assert!(r.eza("plain.txt", "fi").is_none());
    }
}
