//! Background mode for raw lines (click X Y, type, press): window messages
//! posted to the bound target only, pure. The user's pointer never moves and
//! nothing goes to the foreground app: each message is posted to a window
//! the real backend has checked belongs to the target instance (the window
//! under the point for mouse messages, the target's focused window for keys).
//!
//! Element lines (press #N, type #N, focus #N) do not come here: they go
//! through UI Automation patterns ([`crate::uia`]), which is the preferred
//! path. Posted messages do not change the keyboard state, so shortcuts with
//! modifiers (ctrl+s) are refused here: they need drive mode.

use freefall_client_core::lines::Button;
use freefall_client_core::plan::PlannedEvent;

use crate::keys::{self, Vk};

pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const WM_CHAR: u32 = 0x0102;
pub const WM_MOUSEMOVE: u32 = 0x0200;
pub const WM_LBUTTONDOWN: u32 = 0x0201;
pub const WM_LBUTTONUP: u32 = 0x0202;
pub const WM_LBUTTONDBLCLK: u32 = 0x0203;
pub const WM_RBUTTONDOWN: u32 = 0x0204;
pub const WM_RBUTTONUP: u32 = 0x0205;
pub const WM_RBUTTONDBLCLK: u32 = 0x0206;
pub const WM_MBUTTONDOWN: u32 = 0x0207;
pub const WM_MBUTTONUP: u32 = 0x0208;
pub const WM_MBUTTONDBLCLK: u32 = 0x0209;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const WM_MOUSEHWHEEL: u32 = 0x020E;
pub const MK_LBUTTON: usize = 0x0001;
pub const MK_RBUTTON: usize = 0x0002;
pub const MK_MBUTTON: usize = 0x0010;

/// One message to post. Mouse messages carry the global point; the backend
/// finds the window under it, checks its owner and converts to client
/// coordinates (wheel messages keep screen coordinates, as Windows does).
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    Mouse { msg: u32, x: f64, y: f64, wparam: usize },
    Wheel { msg: u32, x: f64, y: f64, delta: i16 },
    Key { msg: u32, vk: u16 },
    Char { unit: u16 },
    Sleep { ms: u64 },
}

fn button_msgs(b: Button) -> (u32, u32, u32, usize) {
    match b {
        Button::Left => (WM_LBUTTONDOWN, WM_LBUTTONUP, WM_LBUTTONDBLCLK, MK_LBUTTON),
        Button::Right => (WM_RBUTTONDOWN, WM_RBUTTONUP, WM_RBUTTONDBLCLK, MK_RBUTTON),
        Button::Middle => (WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MBUTTONDBLCLK, MK_MBUTTON),
    }
}

const MODIFIER_NAMES: [&str; 15] = [
    "cmd",
    "win",
    "rightcmd",
    "rightwin",
    "shift",
    "rightshift",
    "control",
    "ctrl",
    "rightcontrol",
    "rightctrl",
    "option",
    "alt",
    "rightoption",
    "rightalt",
    "fn",
];

/// The messages for planned events. Mouse events need a point first (every
/// planned click starts with a move); modifier keys are refused.
pub fn messages(events: &[PlannedEvent]) -> Result<Vec<Msg>, String> {
    let mut out = Vec::new();
    let mut at: Option<(f64, f64)> = None;
    let mut buttons = 0usize;
    let mut last_up: Option<(Button, f64, f64)> = None;
    for e in events {
        match e {
            PlannedEvent::MouseMove { x, y } => {
                if at != Some((*x, *y)) {
                    last_up = None;
                }
                at = Some((*x, *y));
                out.push(Msg::Mouse {
                    msg: WM_MOUSEMOVE,
                    x: *x,
                    y: *y,
                    wparam: buttons,
                });
            }
            PlannedEvent::MouseDown { button } | PlannedEvent::MouseUp { button } => {
                let (x, y) = at.ok_or("bad_command: no point for the click")?;
                let (down, up, dblclk, mk) = button_msgs(*button);
                let msg = if matches!(e, PlannedEvent::MouseDown { .. }) {
                    buttons |= mk;
                    if last_up == Some((*button, x, y)) {
                        last_up = None;
                        dblclk
                    } else {
                        down
                    }
                } else {
                    buttons &= !mk;
                    last_up = Some((*button, x, y));
                    up
                };
                out.push(Msg::Mouse {
                    msg,
                    x,
                    y,
                    wparam: buttons,
                });
            }
            PlannedEvent::Scroll { dx, dy } => {
                let (x, y) = at.ok_or("bad_command: no point for the scroll")?;
                // Same units and signs as drive mode's SendInput records (keys::records).
                let (Some(up), Some(left)) = (keys::wheel_units(*dy), keys::wheel_units(*dx)) else {
                    return Err("scroll distance exceeds the Windows wheel range".into());
                };
                // i16::MIN has no positive twin: refused like any distance out of range.
                let right = left
                    .checked_neg()
                    .ok_or("scroll distance exceeds the Windows wheel range")?;
                for (msg, delta) in [(WM_MOUSEWHEEL, up), (WM_MOUSEHWHEEL, right)] {
                    if delta != 0 {
                        out.push(Msg::Wheel { msg, x, y, delta });
                    }
                }
            }
            PlannedEvent::KeyDown { key } | PlannedEvent::KeyUp { key } => {
                if MODIFIER_NAMES.contains(&key.to_ascii_lowercase().as_str()) {
                    return Err("bad_command: shortcuts with modifiers need drive mode on Windows".into());
                }
                let vk = match keys::virtual_key(key)? {
                    Vk::Code(vk) => vk,
                    Vk::NeedsLayout(c) => {
                        // A punctuation key in background: its character, typed.
                        if matches!(e, PlannedEvent::KeyDown { .. }) {
                            out.extend(
                                keys::utf16_units(&c.to_string())
                                    .into_iter()
                                    .map(|unit| Msg::Char { unit }),
                            );
                        }
                        continue;
                    }
                };
                let msg = if matches!(e, PlannedEvent::KeyDown { .. }) {
                    WM_KEYDOWN
                } else {
                    WM_KEYUP
                };
                out.push(Msg::Key { msg, vk });
            }
            PlannedEvent::Unicode { text } => {
                for piece in keys::typed(text) {
                    match piece {
                        keys::Typed::Key(vk) => {
                            out.push(Msg::Key { msg: WM_KEYDOWN, vk });
                            out.push(Msg::Key { msg: WM_KEYUP, vk });
                        }
                        keys::Typed::Unit(unit) => out.push(Msg::Char { unit }),
                    }
                }
            }
            PlannedEvent::Sleep { ms } => out.push(Msg::Sleep { ms: *ms }),
        }
    }
    Ok(out)
}

/// lParam of a WM_KEYDOWN or WM_KEYUP: repeat count 1, the scan code, and
/// for key up the previous-state and transition bits.
pub fn key_lparam(msg: u32, scan: u32, extended: bool) -> isize {
    let mut l = 1u32 | ((scan & 0xFF) << 16);
    if extended {
        l |= 1 << 24;
    }
    if msg == WM_KEYUP {
        l |= (1 << 30) | (1 << 31);
    }
    l as i32 as isize
}

/// One child control enumerated inside a target top-level window (#37).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildControl {
    pub hwnd: isize,
    pub class: String,
    pub visible: bool,
    pub enabled: bool,
    pub password: bool,
}

/// Whether a Win32/WinUI window class accepts typed text messages (`WM_CHAR`).
pub fn is_editable_class(class: &str) -> bool {
    let lower = class.to_ascii_lowercase();
    lower == "edit"
        || lower.starts_with("richedit")
        || lower == "scintilla"
        || lower == "notepadtextbox"
        || lower == "directuihwnd"
}

/// Choose the child HWND to receive Background text typing (`WM_CHAR`) (#37).
/// Priority: non-password `focus` (skipping a non-editable top-level container)
/// → non-password `caret` → `last_clicked` editable child → unique visible
/// enabled non-password editable child. Never routes text to a password control
/// or silently drops text onto a non-editable container.
pub fn select_text_target(
    focus: isize,
    caret: isize,
    last_clicked: Option<isize>,
    top_hwnd: isize,
    top_class: &str,
    children: &[ChildControl],
) -> Result<isize, String> {
    let is_password = |h: isize| children.iter().any(|c| c.hwnd == h && c.password);
    let check_candidate = |h: isize| -> Result<Option<isize>, String> {
        if h == 0 {
            return Ok(None);
        }
        if is_password(h) {
            return Err("bad_command: password fields cannot be typed in Background mode".into());
        }
        if h == top_hwnd && !is_editable_class(top_class) {
            return Ok(None);
        }
        Ok(Some(h))
    };

    if let Some(h) = check_candidate(focus)? {
        return Ok(h);
    }
    if let Some(h) = check_candidate(caret)? {
        return Ok(h);
    }
    if let Some(clicked) = last_clicked {
        if is_password(clicked) {
            return Err("bad_command: password fields cannot be typed in Background mode".into());
        }
        if let Some(c) = children
            .iter()
            .find(|c| c.hwnd == clicked && c.visible && c.enabled && is_editable_class(&c.class))
        {
            return Ok(c.hwnd);
        }
    }
    let editable: Vec<isize> = children
        .iter()
        .filter(|c| c.visible && c.enabled && !c.password && is_editable_class(&c.class))
        .map(|c| c.hwnd)
        .collect();
    match editable.as_slice() {
        [only] => Ok(*only),
        [] if is_editable_class(top_class) => Ok(top_hwnd),
        [] => Err(
            "no_editable_control: no editable text control found in target window; use type #N or Drive mode".into(),
        ),
        _ => Err(
            "no_editable_control: multiple text fields exist in target window; click a field first or use type #N"
                .into(),
        ),
    }
}

/// lParam with a point: x in the low word, y in the high word, both signed.
pub fn point_lparam(x: i32, y: i32) -> isize {
    (((y as u16 as u32) << 16) | (x as u16 as u32)) as i32 as isize
}

fn up_msg_for_down(msg: u32) -> Option<u32> {
    match msg {
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => Some(WM_LBUTTONUP),
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => Some(WM_RBUTTONUP),
        WM_MBUTTONDOWN | WM_MBUTTONDBLCLK => Some(WM_MBUTTONUP),
        _ => None,
    }
}

/// Pre-validate every pointer coordinate in `msgs` before posting the first
/// message so an off-target drag end never leaves a partial `WM_LBUTTONDOWN`,
/// and post matching button-up cleanup if a mid-batch post fails (#36).
pub fn dispatch_messages<H: Copy + Default>(
    msgs: &[Msg],
    resolve_point: &mut dyn FnMut(f64, f64) -> Result<H, String>,
    post_msg: &mut dyn FnMut(H, &Msg) -> Result<(), String>,
    sleep: &mut dyn FnMut(u64),
) -> Result<(), String> {
    let mut targets: Vec<H> = Vec::with_capacity(msgs.len());
    for m in msgs {
        match *m {
            Msg::Mouse { x, y, .. } | Msg::Wheel { x, y, .. } => targets.push(resolve_point(x, y)?),
            Msg::Key { .. } | Msg::Char { .. } | Msg::Sleep { .. } => targets.push(H::default()),
        }
    }
    let mut held_buttons: Vec<(u32, H, f64, f64)> = Vec::new();
    for (m, h) in msgs.iter().zip(targets) {
        if let Msg::Sleep { ms } = *m {
            sleep(ms);
            continue;
        }
        if let Err(e) = post_msg(h, m) {
            for (up_msg, btn_h, x, y) in held_buttons.drain(..).rev() {
                let _ = post_msg(
                    btn_h,
                    &Msg::Mouse {
                        msg: up_msg,
                        x,
                        y,
                        wparam: 0,
                    },
                );
            }
            return Err(e);
        }
        if let Msg::Mouse { msg, x, y, .. } = *m {
            if let Some(up) = up_msg_for_down(msg) {
                if !held_buttons.iter().any(|(u, _, _, _)| *u == up) {
                    held_buttons.push((up, h, x, y));
                }
            } else if matches!(msg, WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP) {
                held_buttons.retain(|(u, _, _, _)| *u != msg);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_is_down_and_up_at_the_planned_point() {
        let ev = [
            PlannedEvent::MouseMove { x: 120.5, y: 40.5 },
            PlannedEvent::MouseDown { button: Button::Left },
            PlannedEvent::MouseUp { button: Button::Left },
        ];
        assert_eq!(
            messages(&ev).unwrap(),
            vec![
                Msg::Mouse {
                    msg: WM_MOUSEMOVE,
                    x: 120.5,
                    y: 40.5,
                    wparam: 0
                },
                Msg::Mouse {
                    msg: WM_LBUTTONDOWN,
                    x: 120.5,
                    y: 40.5,
                    wparam: MK_LBUTTON
                },
                Msg::Mouse {
                    msg: WM_LBUTTONUP,
                    x: 120.5,
                    y: 40.5,
                    wparam: 0
                },
            ]
        );
        assert!(
            messages(&[PlannedEvent::MouseDown { button: Button::Left }]).is_err(),
            "no point"
        );
    }

    #[test]
    fn text_is_chars_and_named_keys_are_key_messages() {
        let ev = [
            PlannedEvent::Unicode { text: "é😀".into() },
            PlannedEvent::KeyDown { key: "return".into() },
            PlannedEvent::KeyUp { key: "return".into() },
            PlannedEvent::KeyDown { key: ";".into() },
            PlannedEvent::KeyUp { key: ";".into() },
        ];
        let m = messages(&ev).unwrap();
        assert_eq!(m.len(), 3 + 2 + 1);
        assert_eq!(
            m[3],
            Msg::Key {
                msg: WM_KEYDOWN,
                vk: 0x0D
            }
        );
        assert_eq!(m[5], Msg::Char { unit: ';' as u16 });
    }

    #[test]
    fn modifier_shortcuts_are_refused_in_background() {
        let ev = [
            PlannedEvent::KeyDown { key: "control".into() },
            PlannedEvent::KeyDown { key: "s".into() },
        ];
        assert!(messages(&ev).unwrap_err().contains("drive mode"));
    }

    #[test]
    fn wheel_deltas_match_drive_mode() {
        let ev = [
            PlannedEvent::MouseMove { x: 1.0, y: 2.0 },
            PlannedEvent::Scroll { dx: -1, dy: -2 },
        ];
        // Lines, positive up and left: 2 lines down, 1 line right.
        assert_eq!(
            messages(&ev).unwrap(),
            vec![
                Msg::Mouse {
                    msg: WM_MOUSEMOVE,
                    x: 1.0,
                    y: 2.0,
                    wparam: 0
                },
                Msg::Wheel {
                    msg: WM_MOUSEWHEEL,
                    x: 1.0,
                    y: 2.0,
                    delta: -80
                },
                Msg::Wheel {
                    msg: WM_MOUSEHWHEEL,
                    x: 1.0,
                    y: 2.0,
                    delta: 40
                },
            ]
        );
        // The same numbers drive mode sends through SendInput.
        let drive = keys::records(&ev, [0, 0, 100, 100]).unwrap();
        assert_eq!(
            drive[1],
            keys::Record::Mouse {
                dx: 0,
                dy: 0,
                data: -80,
                flags: keys::MOUSEEVENTF_WHEEL
            }
        );
        assert_eq!(
            drive[2],
            keys::Record::Mouse {
                dx: 0,
                dy: 0,
                data: 40,
                flags: keys::MOUSEEVENTF_HWHEEL
            }
        );
    }

    #[test]
    fn lparams_pack_like_win32() {
        assert_eq!(point_lparam(10, 20), 0x0014_000A);
        assert_eq!(point_lparam(-1, 0), 0x0000_FFFF);
        assert_eq!(key_lparam(WM_KEYDOWN, 0x1C, false), 0x001C_0001);
        assert_eq!(key_lparam(WM_KEYUP, 0x1C, false) as u32, 0xC01C_0001);
    }

    #[test]
    fn unicode_newlines_and_tabs_emit_key_messages() {
        let got = messages(&[PlannedEvent::Unicode {
            text: "a\r\nb\tc".into(),
        }])
        .unwrap();
        let key = |msg, vk| Msg::Key { msg, vk };
        assert_eq!(
            got,
            vec![
                Msg::Char { unit: b'a' as u16 },
                key(WM_KEYDOWN, keys::VK_RETURN),
                key(WM_KEYUP, keys::VK_RETURN),
                Msg::Char { unit: b'b' as u16 },
                key(WM_KEYDOWN, keys::VK_TAB),
                key(WM_KEYUP, keys::VK_TAB),
                Msg::Char { unit: b'c' as u16 },
            ]
        );
    }

    #[test]
    fn moves_and_drags_emit_wm_mousemove_with_button_mask() {
        let standalone = messages(&[PlannedEvent::MouseMove { x: 10.5, y: 20.5 }]).unwrap();
        assert_eq!(
            standalone,
            vec![Msg::Mouse {
                msg: WM_MOUSEMOVE,
                x: 10.5,
                y: 20.5,
                wparam: 0,
            }]
        );

        let drag = messages(&[
            PlannedEvent::MouseMove { x: 10.0, y: 20.0 },
            PlannedEvent::MouseDown { button: Button::Left },
            PlannedEvent::MouseMove { x: 50.0, y: 60.0 },
            PlannedEvent::MouseUp { button: Button::Left },
        ])
        .unwrap();
        assert_eq!(
            drag,
            vec![
                Msg::Mouse {
                    msg: WM_MOUSEMOVE,
                    x: 10.0,
                    y: 20.0,
                    wparam: 0,
                },
                Msg::Mouse {
                    msg: WM_LBUTTONDOWN,
                    x: 10.0,
                    y: 20.0,
                    wparam: MK_LBUTTON,
                },
                Msg::Mouse {
                    msg: WM_MOUSEMOVE,
                    x: 50.0,
                    y: 60.0,
                    wparam: MK_LBUTTON,
                },
                Msg::Mouse {
                    msg: WM_LBUTTONUP,
                    x: 50.0,
                    y: 60.0,
                    wparam: 0,
                },
            ]
        );
    }

    #[test]
    fn double_click_emits_dblclk_on_second_down() {
        let dbl = messages(&[
            PlannedEvent::MouseMove { x: 10.0, y: 20.0 },
            PlannedEvent::MouseDown { button: Button::Left },
            PlannedEvent::MouseUp { button: Button::Left },
            PlannedEvent::MouseDown { button: Button::Left },
            PlannedEvent::MouseUp { button: Button::Left },
        ])
        .unwrap();
        assert_eq!(
            dbl.iter()
                .map(|m| match m {
                    Msg::Mouse { msg, .. } => *msg,
                    other => panic!("unexpected {other:?}"),
                })
                .collect::<Vec<_>>(),
            vec![
                WM_MOUSEMOVE,
                WM_LBUTTONDOWN,
                WM_LBUTTONUP,
                WM_LBUTTONDBLCLK,
                WM_LBUTTONUP,
            ]
        );

        // Moving to a different point between clicks resets double-click tracking.
        let two_separate = messages(&[
            PlannedEvent::MouseMove { x: 10.0, y: 20.0 },
            PlannedEvent::MouseDown { button: Button::Left },
            PlannedEvent::MouseUp { button: Button::Left },
            PlannedEvent::MouseMove { x: 80.0, y: 90.0 },
            PlannedEvent::MouseDown { button: Button::Left },
            PlannedEvent::MouseUp { button: Button::Left },
        ])
        .unwrap();
        assert_eq!(
            two_separate
                .iter()
                .map(|m| match m {
                    Msg::Mouse { msg, .. } => *msg,
                    other => panic!("unexpected {other:?}"),
                })
                .collect::<Vec<_>>(),
            vec![
                WM_MOUSEMOVE,
                WM_LBUTTONDOWN,
                WM_LBUTTONUP,
                WM_MOUSEMOVE,
                WM_LBUTTONDOWN,
                WM_LBUTTONUP,
            ]
        );
    }

    #[test]
    fn dispatch_prevalidates_all_points_and_releases_held_button_on_mid_batch_error() {
        // Case A: drag ending off-target must refuse before posting a single message.
        let drag_off = messages(&[
            PlannedEvent::MouseMove { x: 10.0, y: 20.0 },
            PlannedEvent::MouseDown { button: Button::Left },
            PlannedEvent::MouseMove { x: 999.0, y: 999.0 },
            PlannedEvent::MouseUp { button: Button::Left },
        ])
        .unwrap();
        let mut posted: Vec<(isize, u32)> = Vec::new();
        let res = dispatch_messages(
            &drag_off,
            &mut |x, y| {
                if x < 100.0 && y < 100.0 {
                    Ok(1isize)
                } else {
                    Err("off_target_window".into())
                }
            },
            &mut |h, m| {
                if let Msg::Mouse { msg, .. } = *m {
                    posted.push((h, msg));
                }
                Ok(())
            },
            &mut |_| {},
        );
        assert_eq!(res.unwrap_err(), "off_target_window");
        assert!(posted.is_empty(), "partial drag posted before failing: {posted:?}");

        // Case B: mid-batch post failure while Left is down must post WM_LBUTTONUP cleanup.
        let drag_ok = messages(&[
            PlannedEvent::MouseMove { x: 10.0, y: 20.0 },
            PlannedEvent::MouseDown { button: Button::Left },
            PlannedEvent::MouseMove { x: 50.0, y: 60.0 },
            PlannedEvent::MouseUp { button: Button::Left },
        ])
        .unwrap();
        let mut posted: Vec<(isize, u32)> = Vec::new();
        let mut count = 0usize;
        let res = dispatch_messages(
            &drag_ok,
            &mut |_, _| Ok(7isize),
            &mut |h, m| {
                if let Msg::Mouse { msg, .. } = *m {
                    count += 1;
                    if count == 3 {
                        return Err("input: post: failed".into());
                    }
                    posted.push((h, msg));
                }
                Ok(())
            },
            &mut |_| {},
        );
        assert!(res.unwrap_err().contains("failed"));
        assert_eq!(
            posted,
            vec![(7, WM_MOUSEMOVE), (7, WM_LBUTTONDOWN), (7, WM_LBUTTONUP)],
            "cleanup WM_LBUTTONUP must be posted after mid-drag failure"
        );
    }

    #[test]
    fn select_text_target_routes_to_editable_child_skips_passwords_and_fails_closed() {
        let edit = |hwnd, class: &str, password| ChildControl {
            hwnd,
            class: class.into(),
            visible: true,
            enabled: true,
            password,
        };
        let fixture_children = vec![
            edit(10, "Static", false),
            edit(11, "Edit", false),
            edit(12, "Edit", true), // password field: never typed into
            edit(13, "Button", false),
        ];

        // Unfocused & unclicked: automatically routes to the single non-password Edit (11).
        assert_eq!(
            select_text_target(0, 0, None, 1, "FreefallFixture", &fixture_children),
            Ok(11)
        );
        // Even if top-level container has focus (focus == top_hwnd), routes to the Edit child.
        assert_eq!(
            select_text_target(1, 0, None, 1, "FreefallFixture", &fixture_children),
            Ok(11)
        );
        // Explicit hwndFocus / hwndCaret on a non-password child wins.
        assert_eq!(
            select_text_target(11, 0, None, 1, "FreefallFixture", &fixture_children),
            Ok(11)
        );
        assert_eq!(
            select_text_target(0, 11, None, 1, "FreefallFixture", &fixture_children),
            Ok(11)
        );

        // Focus, caret, or last-clicked on a password field must fail closed.
        assert!(
            select_text_target(12, 0, None, 1, "FreefallFixture", &fixture_children)
                .unwrap_err()
                .contains("password")
        );
        assert!(
            select_text_target(0, 0, Some(12), 1, "FreefallFixture", &fixture_children)
                .unwrap_err()
                .contains("password")
        );

        // Multiple editable children: last_clicked disambiguates; otherwise fails closed.
        let two_edits = vec![edit(21, "Edit", false), edit(22, "RichEditD2DPT", false)];
        assert_eq!(select_text_target(0, 0, Some(22), 2, "Notepad", &two_edits), Ok(22));
        assert!(
            select_text_target(0, 0, None, 2, "Notepad", &two_edits)
                .unwrap_err()
                .contains("no_editable_control")
        );

        // Container with zero editable children fails closed instead of silent ok=true.
        let no_edits = vec![edit(31, "Button", false), edit(32, "Static", false)];
        assert!(
            select_text_target(0, 0, None, 3, "Dialog", &no_edits)
                .unwrap_err()
                .contains("no_editable_control")
        );
    }
}
