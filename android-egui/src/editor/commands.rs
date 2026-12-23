//! The command bar's words (micro's `commands.go`, as far as Acrux has them) and the micro
//! actions they and the hardware keys share.

use egui::Context;

use super::lines::{outdent, parse_lines, replace_all};
use super::micro::{self, MicroAction};
use super::tools::{BarKind, HELP_TITLE, Panel};
use super::{EditorMode, detect_filetype, matching_bracket_line};
use crate::{NaronApp, ViewTab};

const TEXT_COMMANDS: &[&str] = &[
    "save", "quit", "wq", "discard", "open", "diff", "goto", "find", "findnext", "findprevious", "replace", "replaceall", "set", "toggle",
    "undo", "redo", "reload", "run", "term", "hex", "help", "link",
    // Line actions: on a touchscreen these have no key of their own.
    "togglecomment", "cutline", "deleteline", "duplicateline", "movelinesup", "movelinesdown", "jumptomatchingbrace",
];

const HEX_COMMANDS: &[&str] = &[
    "save", "quit", "wq", "discard", "open", "diff", "goto", "find", "insert", "fill", "delete", "truncate", "undo", "redo", "reload",
    "run", "term", "text", "help",
];

/// Commands matching the word typed so far; none once arguments follow.
pub fn completions(input: &str, hex: bool) -> Vec<&'static str> {
    if input.contains(char::is_whitespace) {
        return Vec::new();
    }
    let names = if hex { HEX_COMMANDS } else { TEXT_COMMANDS };
    names.iter().copied().filter(|n| n.starts_with(input) && *n != input).collect()
}

/// Tab: the longest start all matches share, and a space once only one is left.
pub fn complete(input: &str, hex: bool) -> Option<String> {
    let names = completions(input, hex);
    let first = *names.first()?;
    let common = names.iter().map(|n| first.bytes().zip(n.bytes()).take_while(|(a, b)| a == b).count()).min()?;
    Some(if names.len() == 1 { format!("{first} ") } else { first[..common].to_owned() })
}

/// `name` beside `file`, unless it is already absolute or under `~`.
fn beside(file: &str, name: &str) -> String {
    let absolute = name.starts_with(['/', '~']) || name.get(1..3) == Some(":\\");
    match file.rsplit_once('/') {
        Some((folder, _)) if !absolute => format!("{folder}/{name}"),
        _ => name.to_owned(),
    }
}

impl NaronApp {
    /// Whether a message is about something that went wrong (shown in red).
    pub(super) fn is_error_message(message: &str) -> bool {
        ["Could not", "Unknown", "Usage", "No ", "Unsaved", "Only one", "Not ", "Invalid", "Past the end", "Over ", "Splits"]
            .iter()
            .any(|start| message.starts_with(start))
    }

    /// Runs what the open bar holds.
    pub(super) fn submit_bar(&mut self, ctx: &Context) {
        let Some((kind, line)) = self.editor.tools.submit() else { return };
        // As in micro, the bar closes once its line has run; `>` and `$` reopen it with history.
        self.editor.tools.bar = None;
        self.editor.tools.message = match kind {
            BarKind::Command => self.run_command(ctx, &line).unwrap_or_default(),
            BarKind::Shell => {
                self.editor.tools.message.clear();
                self.run_in_shell(&line);
                return;
            }
        };
    }

    /// Returns what to say about it, if anything.
    fn run_command(&mut self, ctx: &Context, line: &str) -> Option<String> {
        let line = line.trim_start_matches('>').trim();
        let (word, arg) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let (word, arg) = (word.to_ascii_lowercase(), arg.trim());
        let hex = self.editor.mode == EditorMode::Hex;
        let usage = |what: &str| Some(format!("Usage: {what}"));
        let action = |app: &mut Self, a| app.micro_action(ctx, a);
        match word.as_str() {
            "save" | "w" => {
                if !arg.is_empty() {
                    let target = beside(self.editor.open_path.as_deref().unwrap_or(""), arg);
                    self.save_editor_to(Some(target), false);
                    None
                } else {
                    action(self, MicroAction::Save)
                }
            }
            "discard" if arg.is_empty() => self.editor.discard(),
            "quit" | "q" | "quitall" | "qa" => action(self, MicroAction::Quit),
            "wq" => {
                if self.editor.is_dirty() {
                    // Closes once the host has confirmed the write.
                    self.save_editor_to(None, true);
                    None
                } else {
                    action(self, MicroAction::Quit)
                }
            }
            "open" | "e" if arg.is_empty() => action(self, MicroAction::OpenFile),
            "open" | "e" => {
                let target = beside(self.editor.open_path.as_deref().unwrap_or(""), arg);
                self.open_editor_file(&target, EditorMode::Visual);
                None
            }
            "vsplit" | "hsplit" => Some("Splits are not available in Naron".into()),
            "reload" => action(self, MicroAction::Reload),
            "undo" => action(self, MicroAction::Undo),
            "redo" => action(self, MicroAction::Redo),
            "help" => action(self, MicroAction::ToggleHelp),
            "term" | "terminal" | "run" | "shell" => {
                if arg.is_empty() {
                    self.editor.tools.open_bar(BarKind::Shell);
                } else {
                    self.run_in_shell(arg);
                }
                None
            }
            "hex" | "text" => {
                self.request_editor_mode(if word == "hex" { EditorMode::Hex } else { EditorMode::Visual });
                None
            }
            "diff" => {
                self.request_editor_mode(EditorMode::Diff);
                if self.editor.mode == EditorMode::Diff {
                    match arg.to_ascii_lowercase().as_str() {
                        "" => {}
                        "head" => {
                            self.editor.diff.source = super::diff::DiffSource::Auto;
                            self.editor.diff.picker_open = false;
                        }
                        "saved" => {
                            self.editor.diff.source = super::diff::DiffSource::Saved;
                            self.editor.diff.picker_open = false;
                        }
                        _ => {
                            let target = beside(self.editor.open_path.as_deref().unwrap_or(""), arg);
                            self.load_diff_compare_file(&target);
                        }
                    }
                }
                None
            }
            _ if hex && self.editor.locked() => Some("No file to change".into()),
            _ if hex => Some(self.editor.hex.command(&word, arg).unwrap_or_else(|| format!("Unknown command: {word}"))),
            "goto" => {
                let (line, col) = arg.split_once(':').unwrap_or((arg, ""));
                match line.trim().parse::<usize>() {
                    Ok(n) => {
                        self.editor.goto_line(n, col.trim().parse().unwrap_or(1));
                        None
                    }
                    Err(_) => usage("goto <line>[:col]"),
                }
            }
            "find" if arg.is_empty() => usage("find <text>"),
            "find" => {
                self.editor.find_open = true;
                self.editor.find_query = arg.to_owned();
                (!self.editor.find_first()).then(|| format!("No match: {arg}"))
            }
            "link" if !arg.is_empty() => match parse_lines(arg, self.editor.draft.split('\n').count()) {
                Some(lines) => self.link_lines_to_chat(Some(lines)),
                None => usage("link [first[-last]]"),
            },
            "findnext" => action(self, MicroAction::FindNext),
            "findprevious" | "findprev" => action(self, MicroAction::FindPrevious),
            "set" | "setlocal" => {
                let Some((key, value)) = arg.split_once(char::is_whitespace) else {
                    return usage("set <option> <value>");
                };
                let result = self.editor.tools.settings.set_option(key, value.trim());
                if key.eq_ignore_ascii_case("softwrap") {
                    self.editor.wrap = self.editor.tools.settings.softwrap.unwrap_or(self.editor.wrap);
                }
                Some(result.unwrap_or_else(|error| error))
            }
            "toggle" if arg.eq_ignore_ascii_case("softwrap") => action(self, MicroAction::ToggleSoftWrap),
            "toggle" => usage("toggle softwrap"),
            "replace" | "replaceall" => {
                let Some((from, to)) = arg.split_once(char::is_whitespace) else {
                    return usage("replace <old> <new>");
                };
                if self.editor.locked() {
                    return Some("No file to change".into());
                }
                let (text, count) = replace_all(&self.editor.draft, from, to.trim());
                self.editor.set_draft(text);
                Some(format!("Replaced {count} occurrence(s)"))
            }
            other => match MicroAction::parse(other) {
                Some(a) => action(self, a),
                None => Some(format!("Unknown command: {other}")),
            },
        }
    }

    /// Adds `lines` of the open file (else the selected ones) to the chat draft. Returns what is in
    /// the way, if anything: the agent reads the file from disk, so unsaved edits would shift them.
    pub(super) fn link_lines_to_chat(&mut self, lines: Option<(usize, usize)>) -> Option<String> {
        if self.editor.locked() {
            return Some("No file to link".into());
        }
        if self.editor.is_dirty() {
            return Some("Unsaved changes: save the file before linking its lines".into());
        }
        let path = self.editor.open_path.clone()?;
        let lines = lines.unwrap_or_else(|| self.editor.selected_lines());
        self.link_to_chat(&path, Some(lines));
        None
    }

    /// One micro action, from a key or the command bar.
    pub(crate) fn micro_action(&mut self, ctx: &Context, action: MicroAction) -> Option<String> {
        use MicroAction as A;
        let hex = self.editor.mode == EditorMode::Hex;
        let read_only_mode = matches!(self.editor.mode, EditorMode::Preview | EditorMode::Diff);
        let edits = matches!(
            action,
            A::Undo | A::Redo | A::CutLine | A::DuplicateLine | A::DeleteLine | A::MoveLinesUp | A::MoveLinesDown
                | A::IndentLine | A::OutdentLine | A::ToggleComment
        );
        if edits && (self.editor.locked() || read_only_mode || (hex && !matches!(action, A::Undo | A::Redo))) {
            return Some("Not available here".into());
        }
        let line = self.editor.active_line.max(1);
        let filetype = detect_filetype(self.editor.open_path.as_deref().unwrap_or(""));
        match action {
            A::Save => {
                if self.editor.is_dirty() {
                    self.save_editor_file();
                }
            }
            // Unsaved changes are never dropped by a key or a command.
            A::Quit if self.editor.protected() => return Some("Save or use > discard first".into()),
            A::Quit => {
                self.leave_field(ctx);
                self.editor.close_file();
            }
            A::OpenFile => {
                self.leave_field(ctx);
                self.active_tab = ViewTab::Files;
            }
            A::Reload if self.editor.protected() => return Some("Save or use > discard first".into()),
            A::Reload => self.reload_editor_file(),
            A::Undo => self.editor.undo(),
            A::Redo => self.editor.redo(),
            A::CutLine => {
                if let Some(text) = self.editor.remove_line(line) {
                    ctx.copy_text(format!("{text}\n"));
                }
            }
            A::DeleteLine => {
                self.editor.remove_line(line);
            }
            A::DuplicateLine => self.editor.duplicate_line(line),
            A::MoveLinesUp => self.editor.move_line(line, false),
            A::MoveLinesDown => self.editor.move_line(line, true),
            A::IndentLine => {
                let unit = self.editor.tools.settings.indent_unit(&filetype);
                self.editor.change_line(line, |text| format!("{unit}{text}"));
            }
            A::OutdentLine => {
                let width = self.editor.tools.settings.tabsize_for(&filetype);
                self.editor.change_line(line, |text| outdent(text, width).to_owned());
            }
            A::ToggleComment => {
                let text = super::comments::toggle(&self.editor.draft, &[line], &filetype);
                self.editor.set_draft(text);
            }
            A::Find => self.editor.toggle_find(),
            A::FindNext | A::FindPrevious => self.editor.step_match(action == A::FindNext),
            A::JumpLine => {
                self.editor.tools.open_bar(BarKind::Command);
                if let Some(bar) = self.editor.tools.bar.as_mut() {
                    bar.input = "goto ".into();
                }
            }
            A::JumpToMatchingBrace => match matching_bracket_line(&self.editor.draft, line) {
                Some((_, other)) => self.editor.goto_line(other, 1),
                None => return Some("No bracket on this line".into()),
            },
            A::CommandMode => self.editor.tools.open_bar(BarKind::Command),
            A::ShellMode => self.editor.tools.open_bar(BarKind::Shell),
            A::ToggleHelp => {
                self.editor.tools.panel = (!self.editor.tools.help_open()).then(|| help_panel(hex));
            }
            A::LinkLines if hex => return Some("Not available here".into()),
            A::LinkLines => return self.link_lines_to_chat(None),
            A::ToggleSoftWrap => self.editor.wrap = !self.editor.wrap,
            A::ZoomIn => self.editor.zoom_by(1.0),
            A::ZoomOut => self.editor.zoom_by(-1.0),
            A::ResetZoom => self.editor.reset_zoom(),
        }
        ctx.request_repaint();
        None
    }
}

fn help_panel(hex: bool) -> Panel {
    let commands = if hex { HEX_COMMANDS } else { TEXT_COMMANDS };
    let keys = micro::with_bindings(|b| {
        b.help().map(|(key, what)| format!("{key:<14}{what}")).collect::<Vec<_>>().join("\n")
    });
    Panel {
        title: HELP_TITLE.into(),
        text: format!("Commands (>)\n{}\n\nHardware keys\n{keys}", commands.join("  ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_extends_to_the_shared_start() {
        assert_eq!(complete("re", false).as_deref(), Some("re"));
        assert_eq!(complete("repl", false).as_deref(), Some("replace"));
        assert_eq!(complete("go", false).as_deref(), Some("goto "));
        assert_eq!(complete("li", false).as_deref(), Some("link "));
        assert_eq!(complete("ins", true).as_deref(), Some("insert "));
        assert_eq!(complete("zz", false), None);
        assert!(completions("goto 1", false).is_empty());
    }

    #[test]
    fn linking_lines_writes_the_draft_and_waits_for_a_save() {
        let mut app = NaronApp::for_tests();
        app.editor.demo_open("/p/a.rs", EditorMode::Visual, "a\nb\nc\nd");
        app.active_tab = ViewTab::Editor;
        app.editor.active_line = 2;
        app.editor.selection = (2, 3);
        assert_eq!(app.link_lines_to_chat(None), None);
        assert_eq!(app.composer.draft, "File: \"/p/a.rs\" (lines 2-3)\n");
        assert_eq!(app.active_tab, ViewTab::Chat);
        // The app moved the caret: the old selection no longer counts.
        app.editor.goto_line(4, 1);
        assert_eq!(app.editor.selected_lines(), (4, 4));
        let ctx = Context::default();
        assert_eq!(app.run_command(&ctx, "link 1-2"), None);
        assert!(app.composer.draft.ends_with("(lines 1-2)\n"));
        assert!(app.run_command(&ctx, "link 9").is_some_and(|m| m.starts_with("Usage")));
        app.editor.set_draft("changed".into());
        assert!(app.link_lines_to_chat(None).is_some_and(|m| NaronApp::is_error_message(&m)));
    }

    #[test]
    fn names_are_beside_the_open_file() {
        assert_eq!(beside("/a/b/c.rs", "d.rs"), "/a/b/d.rs");
        assert_eq!(beside("/a/b/c.rs", "~/d.rs"), "~/d.rs");
        assert_eq!(beside("/a/b/c.rs", "/d.rs"), "/d.rs");
        assert_eq!(beside("", "d.rs"), "d.rs");
    }
}
