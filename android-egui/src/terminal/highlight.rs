//! Shell syntax colours for the terminal composer. A small lexer, not a parser: it only has to
//! be right about one command line while it is typed, so unfinished quotes run to the end.

use std::ops::Range;

use egui::Color32;

use crate::style::Palette;
use crate::text_field::Highlight;
use crate::theme::{Tone, mix};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Command,
    Flag,
    Text,
    Variable,
    Operator,
    Comment,
}

/// Words after which another command follows.
const PREFIXES: &[&str] = &["sudo", "doas", "env", "command", "exec", "nohup", "time", "nice", "xargs", "watch", "then", "do", "else", "if", "while", "!"];

/// The coloured parts of `line`, in order and not overlapping. What is left out is plain.
fn lex(line: &str) -> Vec<(Range<usize>, Kind)> {
    let b = line.as_bytes();
    let mut out: Vec<(Range<usize>, Kind)> = Vec::new();
    let mut i = 0;
    let mut command = true;
    let mut target = false; // the word after `>` is a file
    while i < b.len() {
        let c = b[i];
        match c {
            b' ' | b'\t' => i += 1,
            b'\n' => {
                i += 1;
                (command, target) = (true, false);
            }
            b'#' => {
                let end = line[i..].find('\n').map_or(b.len(), |n| i + n);
                out.push((i..end, Kind::Comment));
                i = end;
            }
            b'|' | b'&' | b';' | b'(' | b')' | b'<' | b'>' => {
                let start = i;
                while i < b.len() && b[i] == c {
                    i += 1;
                }
                out.push((start..i, Kind::Operator));
                target = matches!(c, b'<' | b'>');
                command = !target || command;
            }
            _ => {
                let start = i;
                let parts = out.len();
                i = word(b, i, &mut out);
                let text = &line[start..i];
                let assignment = text.split_once('=').is_some_and(|(name, _)| {
                    !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                });
                if std::mem::take(&mut target) {
                    continue;
                }
                if command && assignment {
                    let eq = text.find('=').unwrap_or(0);
                    out.insert(parts, (start..start + eq, Kind::Variable));
                } else if command {
                    // One colour for the whole word, quotes included.
                    out.truncate(parts);
                    out.push((start..i, Kind::Command));
                    command = PREFIXES.contains(&text);
                } else if text.starts_with('-') && out.len() == parts {
                    let end = text.find('=').map_or(i, |eq| start + eq);
                    out.push((start..end, Kind::Flag));
                }
            }
        }
    }
    out
}

/// Reads the word at `i`, noting its quoted text and variables; returns where it ends.
fn word(b: &[u8], mut i: usize, out: &mut Vec<(Range<usize>, Kind)>) -> usize {
    while i < b.len() {
        match b[i] {
            b' ' | b'\t' | b'\n' | b'|' | b'&' | b';' | b'(' | b')' | b'<' | b'>' => break,
            b'\\' => i = (i + 2).min(b.len()),
            b'\'' => {
                let end = b[i + 1..].iter().position(|&c| c == b'\'').map_or(b.len(), |n| i + n + 2);
                out.push((i..end, Kind::Text));
                i = end;
            }
            b'"' => {
                let mut from = i;
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    match b[i] {
                        b'\\' => i = (i + 2).min(b.len()),
                        b'$' if variable(b, i) > i + 1 => {
                            out.push((from..i, Kind::Text));
                            let end = variable(b, i);
                            out.push((i..end, Kind::Variable));
                            (i, from) = (end, end);
                        }
                        _ => i += 1,
                    }
                }
                i = (i + 1).min(b.len());
                if i > from {
                    out.push((from..i, Kind::Text));
                }
            }
            b'$' => {
                let end = variable(b, i);
                if end > i + 1 {
                    out.push((i..end, Kind::Variable));
                }
                i = end;
            }
            _ => i += 1,
        }
    }
    i
}

/// Where the `$name`, `${…}` or `$?` at `i` ends; `i + 1` for a lone `$` (or `$(`).
fn variable(b: &[u8], i: usize) -> usize {
    match b.get(i + 1) {
        Some(b'{') => b[i..].iter().position(|&c| c == b'}').map_or(b.len(), |n| i + n + 1),
        Some(c) if c.is_ascii_alphabetic() || *c == b'_' => {
            i + 1 + b[i + 1..].iter().take_while(|c| c.is_ascii_alphanumeric() || **c == b'_').count()
        }
        Some(b'0'..=b'9' | b'?' | b'!' | b'@' | b'*' | b'$' | b'#') => i + 2,
        _ => i + 1,
    }
}

/// The colours, in the terminal keys' tones.
pub(crate) fn shell(pal: &Palette) -> Highlight {
    let tone = |t: Tone| mix(pal.tone(t), 0.70, pal.text);
    let colours: [Color32; 6] = [pal.ink, tone(Tone::Search), tone(Tone::Read), tone(Tone::Edit), pal.text_secondary, pal.text_muted];
    Highlight { spans: |line| lex(line).into_iter().map(|(range, kind)| (range, kind as usize)).collect(), colours }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(line: &str) -> Vec<(&str, Kind)> {
        lex(line).into_iter().map(|(range, kind)| (&line[range], kind)).collect()
    }

    #[test]
    fn a_command_line_is_coloured_by_what_each_word_does() {
        use Kind::*;
        assert_eq!(
            parts("RUST_LOG=debug cargo test --bin=x 'a b' | sudo tee > out # done"),
            [
                ("RUST_LOG", Variable),
                ("cargo", Command),
                ("--bin", Flag),
                ("'a b'", Text),
                ("|", Operator),
                ("sudo", Command),
                ("tee", Command),
                (">", Operator),
                ("# done", Comment),
            ]
        );
        assert_eq!(parts("echo \"hi $USER!\" ${A}b $"), [("echo", Command), ("\"hi ", Text), ("$USER", Variable), ("!\"", Text), ("${A}", Variable)]);
        assert_eq!(parts("a && b"), [("a", Command), ("&&", Operator), ("b", Command)]);
        assert_eq!(parts("> log make"), [(">", Operator), ("make", Command)]);
    }

    #[test]
    fn unfinished_and_odd_text_stays_in_order_on_character_boundaries() {
        for line in ["echo 'ü", "echo \"ü $", "\\", "echo \\", "echo ${ü", "é=1 ü", "a\\é", "\"$x", "$ü", "=x", "#", "echo a#b", "((", "\"a\\"] {
            let mut at = 0;
            for (range, _) in lex(line) {
                assert!(range.start >= at && range.end > range.start, "{line:?}: {range:?}");
                assert!(line.get(range.clone()).is_some(), "{line:?}: {range:?}");
                at = range.end;
            }
        }
    }
}
