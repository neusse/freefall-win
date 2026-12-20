//! The command lines the brain sends in `computer.commands`, delegated to the
//! workspace `freefall-lines` crate so the client and brain share one canonical
//! parser (#47):
//!
//! ```text
//! move X Y            click X Y [left|right|middle] [xN]    double X Y
//! drag X1 Y1 X2 Y2    scroll X Y DX DY                       type "text"
//! press KEY[+KEY]     hold KEY | release KEY                 wait MS
//! press #N            type #N "text"                         focus #N
//! open "App or folder"
//! inspect/say/done/note/task/point ...   (no input: acknowledged as noop)
//! ```
//!
//! Windows drive and UNC paths inside quoted `type` / `type #N` / `open`
//! arguments preserve literal backslashes so `\n` and `\t` in filenames
//! (e.g. `C:\work\notes.txt`, `C:\temp\report.txt`) never inject Return or
//! Tab.
//!
//! TODO(draw): drawing on screen (box, circle, arrow, step, label, card, pen,
//! marker, erase, clear, answer; `x-draw` in protocol/freefall-protocol.v1.json
//! and docs/draw.md) is not implemented on Windows yet. This client does not
//! send the `draw` capability, so the brain sends only `point` and the v1 ink
//! lines; an overlay per display, the checks and `draw.event` come later.

use std::borrow::Cow;
use std::collections::BTreeMap;

use freefall_lines::commands::{self, Command, Elements, Parsed, parse_line};
use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
    Middle,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Move {
        x: i64,
        y: i64,
    },
    Click {
        x: i64,
        y: i64,
        button: Button,
        count: u32,
    },
    Double {
        x: i64,
        y: i64,
    },
    Drag {
        x1: i64,
        y1: i64,
        x2: i64,
        y2: i64,
    },
    Scroll {
        x: i64,
        y: i64,
        dx: i64,
        dy: i64,
    },
    Type {
        text: String,
    },
    Press {
        keys: Vec<String>,
    },
    Hold {
        key: String,
    },
    Release {
        key: String,
    },
    Wait {
        ms: u64,
    },
    PressElement {
        n: u32,
    },
    TypeElement {
        n: u32,
        text: String,
    },
    FocusElement {
        n: u32,
    },
    /// Open or bring forward an app, or open a folder, by name. Posts no input
    /// events, but it acts.
    Open {
        target: String,
    },
    /// say, done, note, task, inspect, point: nothing is posted.
    NoInput {
        verb: String,
    },
}

pub const MAX_TYPE_CHARS: usize = commands::MAX_TYPE_CHARS;
pub const MAX_WAIT_MS: u64 = commands::MAX_WAIT_MS as u64;
pub const MAX_OPEN_CHARS: usize = commands::MAX_OPEN_CHARS;

impl Line {
    pub fn is_element(&self) -> bool {
        matches!(
            self,
            Line::PressElement { .. } | Line::TypeElement { .. } | Line::FocusElement { .. }
        )
    }
    /// The frame-pixel point a pointer line acts on (first point for drag).
    pub fn point(&self) -> Option<(i64, i64)> {
        match *self {
            Line::Move { x, y } | Line::Click { x, y, .. } | Line::Double { x, y } | Line::Scroll { x, y, .. } => {
                Some((x, y))
            }
            Line::Drag { x1, y1, .. } => Some((x1, y1)),
            _ => None,
        }
    }
    pub fn posts_input(&self) -> bool {
        !matches!(self, Line::NoInput { .. } | Line::Wait { .. })
    }
}

/// True when `inner` (the body inside quotes) looks like a Windows drive path
/// (`C:\...`) or UNC path (`\\server\share...`, including doubled `\\\\server\\...`).
fn looks_like_windows_path(inner: &str) -> bool {
    let b = inner.as_bytes();
    if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\' {
        return true;
    }
    if let Some(rest) = inner.strip_prefix(r"\\\\").or_else(|| inner.strip_prefix(r"\\"))
        && let Some(sep) = rest.find('\\')
    {
        let host = &rest[..sep];
        return !host.is_empty() && !host.chars().any(|c| c.is_whitespace() || c == '"' || c == '\'');
    }
    false
}

/// If `line` ends with a quoted Windows drive or UNC path whose backslashes are
/// single (not already escaped as `\\`), double those backslashes so
/// `freefall-lines` unquotes them back to literal backslashes instead of
/// interpreting `\n` or `\t` in filenames as Return or Tab (#47).
fn preserve_windows_path_escapes(line: &str) -> Cow<'_, str> {
    let trimmed = line.trim();
    let Some(quote) = trimmed.chars().last().filter(|c| matches!(c, '"' | '\'')) else {
        return Cow::Borrowed(line);
    };
    let end_idx = trimmed.len() - quote.len_utf8();
    let Some(start_idx) = trimmed[..end_idx].find(quote) else {
        return Cow::Borrowed(line);
    };
    let inner = &trimmed[start_idx + quote.len_utf8()..end_idx];
    if !looks_like_windows_path(inner) {
        return Cow::Borrowed(line);
    }
    let doubled = inner.starts_with(r"\\\\")
        || (inner.len() >= 4 && inner.as_bytes()[1] == b':' && inner[2..].starts_with(r"\\"));
    let mut escaped = String::with_capacity(inner.len() + 8);
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            escaped.push(c);
            continue;
        }
        match chars.next() {
            Some(q @ ('"' | '\'')) => {
                escaped.push('\\');
                escaped.push(q);
            }
            Some('\\') if doubled => escaped.push_str(r"\\"),
            Some('\\') => escaped.push_str(r"\\\\"),
            Some(other) => {
                escaped.push_str(r"\\");
                escaped.push(other);
            }
            None => escaped.push_str(r"\\"),
        }
    }
    let mut out = String::with_capacity(trimmed.len() + escaped.len());
    out.push_str(&trimmed[..start_idx + quote.len_utf8()]);
    out.push_str(&escaped);
    out.push(quote);
    Cow::Owned(out)
}

/// Build a synthetic 1-element table if `line` references `#N` (1..=100_000) so
/// `freefall-lines` validates element syntax without needing the brain's table.
fn synthetic_elements(line: &str) -> Option<Elements> {
    let hash = line.find('#')?;
    let digits = &line[hash + 1..];
    let end = digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len());
    let n: i64 = digits[..end].parse().ok()?;
    if !(1..=commands::MAX_ELEMENT_ID).contains(&n) {
        return None;
    }
    Some(Elements {
        table: Value::Null,
        items: BTreeMap::from([(n, json!({}))]),
    })
}

fn parse_button(name: &str) -> Result<Button, String> {
    match name {
        "left" => Ok(Button::Left),
        "right" => Ok(Button::Right),
        "middle" => Ok(Button::Middle),
        other => Err(format!("unknown mouse button {other:?}")),
    }
}

fn str_arg<'a>(cmd: &'a Command, key: &str) -> Result<&'a str, String> {
    cmd.args
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing {key} in {}", cmd.verb))
}

fn u32_arg(cmd: &Command, key: &str) -> Result<u32, String> {
    cmd.args
        .get(key)
        .and_then(Value::as_u64)
        .and_then(|v| u32::try_from(v).ok())
        .ok_or_else(|| format!("invalid {key} in {}", cmd.verb))
}

pub fn parse(line: &str) -> Result<Line, String> {
    let prepared = preserve_windows_path_escapes(line);
    let elems = synthetic_elements(&prepared);
    let parsed = parse_line(&prepared, None, None, 0, elems.as_ref(), true)
        .ok_or_else(|| format!("unrecognized command line: {}", line.trim()))?;
    let cmd = match parsed {
        Parsed::Command(c) => c,
        Parsed::Rejected(r) => return Err(r.reason),
    };
    Ok(match cmd.verb.as_str() {
        "move" => Line::Move {
            x: cmd.int("x"),
            y: cmd.int("y"),
        },
        "click" => Line::Click {
            x: cmd.int("x"),
            y: cmd.int("y"),
            button: parse_button(str_arg(&cmd, "button")?)?,
            count: u32_arg(&cmd, "count")?,
        },
        "double" => Line::Double {
            x: cmd.int("x"),
            y: cmd.int("y"),
        },
        "drag" => Line::Drag {
            x1: cmd.int("x1"),
            y1: cmd.int("y1"),
            x2: cmd.int("x2"),
            y2: cmd.int("y2"),
        },
        "scroll" => Line::Scroll {
            x: cmd.int("x"),
            y: cmd.int("y"),
            dx: cmd.int("dx"),
            dy: cmd.int("dy"),
        },
        "type" => Line::Type {
            text: str_arg(&cmd, "text")?.to_string(),
        },
        "press" => {
            let keys = cmd
                .args
                .get("keys")
                .and_then(Value::as_array)
                .ok_or("missing keys in press")?
                .iter()
                .map(|v| v.as_str().map(String::from).ok_or("non-string key"))
                .collect::<Result<Vec<_>, _>>()?;
            Line::Press { keys }
        }
        "hold" | "release" => {
            let raw_key = str_arg(&cmd, "key")?;
            let key = if raw_key == "mouse" {
                let button = str_arg(&cmd, "button")?;
                format!("mouse_{button}")
            } else {
                raw_key.to_string()
            };
            if cmd.verb == "hold" {
                Line::Hold { key }
            } else {
                Line::Release { key }
            }
        }
        "wait" => Line::Wait {
            ms: cmd.args.get("ms").and_then(Value::as_u64).ok_or("wait out of range")?,
        },
        "el_press" => Line::PressElement {
            n: u32_arg(&cmd, "el")?,
        },
        "el_type" => Line::TypeElement {
            n: u32_arg(&cmd, "el")?,
            text: str_arg(&cmd, "text")?.to_string(),
        },
        "el_focus" => Line::FocusElement {
            n: u32_arg(&cmd, "el")?,
        },
        "open" => Line::Open {
            target: str_arg(&cmd, "text")?.to_string(),
        },
        "inspect" | "say" | "done" | "note" | "task" | "point" | "point_at" | "el_point" => {
            Line::NoInput { verb: cmd.verb }
        }
        other => return Err(format!("unsupported client command verb {other}")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_demo_script_and_elements() {
        assert_eq!(parse("move 640 360").unwrap(), Line::Move { x: 640, y: 360 });
        assert_eq!(
            parse("click 640 360 right x2").unwrap(),
            Line::Click {
                x: 640,
                y: 360,
                button: Button::Right,
                count: 2
            }
        );
        assert_eq!(
            parse(r#"type "hello \"you\"\n""#).unwrap(),
            Line::Type {
                text: "hello \"you\"\n".into()
            }
        );
        assert_eq!(
            parse("press cmd+Space").unwrap(),
            Line::Press {
                keys: vec!["cmd".into(), "space".into()]
            }
        );
        assert_eq!(parse("press #3").unwrap(), Line::PressElement { n: 3 });
        assert_eq!(parse("click #3").unwrap(), Line::PressElement { n: 3 });
        assert_eq!(
            parse(r#"type #2 "Jev""#).unwrap(),
            Line::TypeElement {
                n: 2,
                text: "Jev".into()
            }
        );
        assert_eq!(parse("focus #9").unwrap(), Line::FocusElement { n: 9 });
        assert_eq!(
            parse(r#"say "This is a dry run.""#).unwrap(),
            Line::NoInput { verb: "say".into() }
        );
        assert_eq!(parse("drag 1 2 3 4").unwrap().point(), Some((1, 2)));
        assert_eq!(parse("hold Control").unwrap(), Line::Hold { key: "control".into() });
        assert_eq!(
            parse("hold mouse").unwrap(),
            Line::Hold {
                key: "mouse_left".into()
            }
        );
        assert_eq!(
            parse("hold mouse right").unwrap(),
            Line::Hold {
                key: "mouse_right".into()
            }
        );
        assert_eq!(
            parse("release mouse").unwrap(),
            Line::Release {
                key: "mouse_left".into()
            }
        );
        assert_eq!(parse("release all").unwrap(), Line::Release { key: "all".into() });
        assert!(parse("hold mouse sideways").is_err());
    }

    /// Lines the Python parser accepts and sends on unchanged.
    #[test]
    fn reads_lines_as_models_write_them() {
        let click = |x, y, button| Line::Click { x, y, button, count: 1 };
        assert_eq!(parse("CLICK 10, 20").unwrap(), click(10, 20, Button::Left));
        assert_eq!(parse("click 10.6 20.5").unwrap(), click(11, 20, Button::Left)); // half to even
        assert_eq!(parse("right_click 3 4").unwrap(), click(3, 4, Button::Right));
        assert_eq!(parse("double_click 3 4").unwrap(), Line::Double { x: 3, y: 4 });
        assert_eq!(parse("hover 3 4").unwrap(), Line::Move { x: 3, y: 4 });
        assert_eq!(parse("sleep 250 ms").unwrap(), Line::Wait { ms: 250 });
        for (line, keys) in [
            ("hotkey ctrl + t", ["control", "t"]),
            ("press cmd++", ["cmd", "+"]),
            ("press cmd+,", ["cmd", ","]),
        ] {
            assert_eq!(
                parse(line).unwrap(),
                Line::Press {
                    keys: keys.map(String::from).into()
                },
                "{line}"
            );
        }
        for (line, text) in [
            ("type hello", "hello"),
            ("write 'hi'", "hi"),
            (r#"type: "a""#, "a"),
            (r#"type "it\'s""#, "it's"),
            (r#"type "C:\dir""#, r"C:\dir"),
            (r#"type "a" b"#, r#""a" b"#),
        ] {
            assert_eq!(parse(line).unwrap(), Line::Type { text: text.into() }, "{line}");
        }
    }

    #[test]
    fn parses_open() {
        let open = parse(r#"open "Notepad""#).unwrap();
        assert_eq!(
            open,
            Line::Open {
                target: "Notepad".into()
            }
        );
        assert!(open.posts_input(), "open acts, so the mode gate applies");
    }

    #[test]
    fn rejects_malformed_lines() {
        for bad in [
            "",
            "click",
            "click 1",
            "click 1 2 sideways",
            "click 1 2 x9",
            "click 1e3 2",
            "click1 2",
            r#"type "cut off"#,
            r#"type """#,
            "press",
            "press a++b",
            "press +",
            "focus 3",
            "press #0",
            "press #3 x2",
            "right_click #3",
            "type #2 hello",
            "hold mouse sideways",
            "wait 99999",
            "scroll 0 0 0 2147483648",
            r#"open """#,
            "open \"a\nb\"",
            "rm -rf /",
        ] {
            assert!(parse(bad).is_err(), "{bad}");
        }
        let long = format!("type \"{}\"", "a".repeat(MAX_TYPE_CHARS + 1));
        assert!(parse(&long).is_err());
    }

    #[test]
    fn preserves_windows_paths_without_injecting_return_or_tab() {
        for (line, expected) in [
            (r#"type "C:\work\notes.txt""#, r"C:\work\notes.txt"),
            (
                r#"type "C:\temp\new_folder\report.txt""#,
                r"C:\temp\new_folder\report.txt",
            ),
            (r#"type "C:\\work\\notes.txt""#, r"C:\work\notes.txt"),
            (
                r#"type "\\server\share\new\table.txt""#,
                r"\\server\share\new\table.txt",
            ),
            (
                r#"type "\\\\server\\share\\new\\table.txt""#,
                r"\\server\share\new\table.txt",
            ),
            (r#"type "line1\nline2""#, "line1\nline2"),
            (r#"type "col1\tcol2""#, "col1\tcol2"),
            (r#"type "\\n""#, r"\n"),
        ] {
            assert_eq!(parse(line).unwrap(), Line::Type { text: expected.into() }, "{line}");
        }
        assert_eq!(
            parse(r#"type #2 "C:\work\notes.txt""#).unwrap(),
            Line::TypeElement {
                n: 2,
                text: r"C:\work\notes.txt".into(),
            }
        );
        assert_eq!(
            parse(r#"open "\\server\share\new""#).unwrap(),
            Line::Open {
                target: r"\\server\share\new".into(),
            }
        );
        // `open` enforces freefall-lines's link scheme policy (plain names / http / https / mailto only).
        assert!(
            parse(r#"open "C:\work\notes.txt""#)
                .unwrap_err()
                .contains("open_scheme_refused")
        );
    }

    #[test]
    fn delegates_to_freefall_lines_for_canonical_keys_and_syntax() {
        assert_eq!(
            parse("click(10, 20)").unwrap(),
            Line::Click {
                x: 10,
                y: 20,
                button: Button::Left,
                count: 1,
            }
        );
        assert_eq!(
            parse("- click 10, 20").unwrap(),
            Line::Click {
                x: 10,
                y: 20,
                button: Button::Left,
                count: 1,
            }
        );
        assert_eq!(
            parse("type \u{201c}hello\u{201d}").unwrap(),
            Line::Type { text: "hello".into() }
        );
        assert_eq!(
            parse("press rightctrl+rightalt+del").unwrap(),
            Line::Press {
                keys: vec!["rightcontrol".into(), "rightoption".into(), "forwarddelete".into()],
            }
        );
        assert_eq!(
            parse("press delete").unwrap(),
            Line::Press {
                keys: vec!["forwarddelete".into()],
            }
        );
        assert_eq!(
            parse("press backspace").unwrap(),
            Line::Press {
                keys: vec!["delete".into()],
            }
        );
        assert_eq!(parse("hold ctrl").unwrap(), Line::Hold { key: "control".into() });
    }
}
