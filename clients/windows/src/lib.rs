//! Freefall client for Windows.
//!
//! The session, protocol, safety and privacy rules come from
//! `freefall-client-core`. This crate adds the Windows backends:
//!
//! - capture: Windows.Graphics.Capture. Full screen (the default): one
//!   monitor item. Private mode (opt-in): one item per top-level window of
//!   the bound process (pid plus creation time), composited on black; no
//!   window, no frame ([`frame`], [`winlist`], `win::capture`).
//! - accessibility: UI Automation, one cache request on the target's own
//!   windows; password fields are never read ([`uia`], `win::ax`).
//! - input: UIA patterns (Invoke, Toggle, Select, Value, SetFocus) for
//!   element lines and posted window messages for raw lines in background
//!   mode, never moving the pointer ([`background`]); SendInput tagged with
//!   EVENT_TAG only in drive mode, refused while a modifier is held ([`keys`]).
//! - user monitor: low-level keyboard and mouse hooks; Esc twice stops
//!   everything, user input takes over ([`hooks`], `win::monitor`).
//!
//! Everything that decides something is OS-neutral and tested on any OS.
//! The `win` module only calls the Windows APIs and is compiled on Windows
//! (checked from a Mac with `make check-windows`).

pub mod background;
pub mod brain;
pub mod frame;
pub mod hooks;
pub mod keys;
pub mod uia;
pub mod winlist;

#[cfg(windows)]
pub mod win;

use freefall_client_core::consent::Gate;
use freefall_client_core::fakes;
use freefall_client_core::runner::{self, Args, FAKE_TARGET, RunHooks};

pub const CLIENT_NAME: &str = concat!(
    "freefall-windows/",
    env!("CARGO_PKG_VERSION_MAJOR"),
    ".",
    env!("CARGO_PKG_VERSION_MINOR")
);

/// Capture backend selected for a Windows run (#22).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CaptureBackend {
    /// Windows.Graphics.Capture (default; draws Windows' yellow capture border).
    #[default]
    Wgc,
    /// Opt-in full-screen GDI BitBlt fallback for display drivers that cannot run WGC.
    /// Never allowed in Private mode; still obeys Session 0 and Windows privacy consent.
    Gdi,
}

impl CaptureBackend {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "wgc" => Some(Self::Wgc),
            "gdi" => Some(Self::Gdi),
            _ => None,
        }
    }
}

/// Shown before the first frame: what is shared, with whom, and how to stop.
pub fn disclosure(a: &Args) -> String {
    disclosure_for(a, CaptureBackend::Wgc)
}

/// Shown before the first frame, reflecting whether WGC's yellow border or the
/// opt-in GDI fallback is active (#22).
pub fn disclosure_for(a: &Args, capture: CaptureBackend) -> String {
    let what = match &a.private {
        Some(name) => format!("only the windows of {name} (Private mode)"),
        None => "your full screen (display 1)".into(),
    };
    let indicator = match capture {
        CaptureBackend::Wgc => "Windows draws a yellow border around what is shared.",
        CaptureBackend::Gdi => "GDI fallback capture is active (no Windows yellow border is drawn).",
    };
    format!(
        "Freefall is sharing {what} with the brain at {} until this run ends. \
         {indicator} Press Esc twice to stop everything. \
         Esc twice may not reach Freefall while a window running as administrator has focus; \
         click another window first, or close this terminal to stop.",
        a.brain
    )
}

/// Parsed top-level command for `freefall-windows`.
#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Standalone local capture diagnostic (`--check-capture`): checks session,
    /// OS privacy consent, WGC support, and D3D11/WARP without starting a
    /// brain, capturing any frame, or installing hooks (#21).
    CheckCapture,
    Run {
        args: Args,
        capture: CaptureBackend,
    },
}

pub fn parse_command(args: &[String]) -> Result<Command, String> {
    if args.iter().any(|a| a == "--check-capture") {
        if args.len() > 1 {
            return Err("--check-capture runs alone and cannot be combined with other flags".into());
        }
        return Ok(Command::CheckCapture);
    }
    let mut capture = CaptureBackend::Wgc;
    let mut rest = Vec::with_capacity(args.len());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if arg == "--capture" {
            let val = it.next().ok_or("--capture needs a value (wgc or gdi)")?;
            capture = CaptureBackend::parse(val).ok_or("capture backend is wgc or gdi")?;
        } else {
            rest.push(arg.clone());
        }
    }
    let parsed = runner::parse_args(&rest).map_err(|e| {
        if e == runner::USAGE {
            format!("{e} [--capture wgc|gdi]\n       --check-capture")
        } else {
            e
        }
    })?;
    if capture == CaptureBackend::Gdi && parsed.private.is_some() {
        return Err(
            "--capture gdi only supports full-screen capture; Private mode (--private) requires \
             per-window Windows.Graphics.Capture (--capture wgc)"
                .into(),
        );
    }
    Ok(Command::Run { args: parsed, capture })
}

pub fn run_check_capture(
    check: impl FnOnce() -> Result<String, String>,
    mut out: impl FnMut(String),
    mut err: impl FnMut(String),
) -> i32 {
    match check() {
        Ok(line) => {
            out(line);
            0
        }
        Err(e) => {
            err(format!("error: {e}"));
            1
        }
    }
}

#[cfg(windows)]
fn check_capture_local() -> Result<String, String> {
    win::check_capture()
}

#[cfg(not(windows))]
fn check_capture_local() -> Result<String, String> {
    Err("--check-capture runs on Windows only".into())
}

/// The binary: `--check-capture` checks capture support locally; `--fake` runs
/// the fake backends on any OS; otherwise the real Windows backends.
pub fn main() -> i32 {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = match parse_command(&args) {
        Ok(cmd) => cmd,
        Err(e) => {
            eprintln!("{e}");
            return 2;
        }
    };
    let (a, capture) = match cmd {
        Command::CheckCapture => {
            return run_check_capture(check_capture_local, |l| println!("{l}"), |l| eprintln!("{l}"));
        }
        Command::Run { args, capture } => (args, capture),
    };
    let print = |line: String| println!("{line}");
    let result = if a.fake {
        // --fake never starts a brain: it is the Start menu entry's check
        // for one that already answers.
        let backends = fakes::backends(a.private.as_ref().map(|_| FAKE_TARGET)).0;
        runner::run_with_output(CLIENT_NAME, &a, backends, RunHooks::fake(), print).map_err(explain)
    } else {
        run_real(&a, capture, print)
    };
    runner::exit_code(result)
}

/// A real run, with the bundled brain started first when none listens
/// (public #1213), before anything is shared.
fn run_real(a: &Args, capture: CaptureBackend, print: impl FnMut(String)) -> Result<(), String> {
    let exe = std::env::current_exe().unwrap_or_default();
    let ensured = brain::ensure(&a.brain, &exe, brain::START_WAIT)?;
    let mut started = ensured.started;
    if let Some(b) = &started {
        for note in b.notes() {
            eprintln!("brain: {note}");
        }
    }
    // The brain may listen on the next free port (another program held the asked one).
    let a = &Args {
        brain: ensured.url,
        ..a.clone()
    };
    let owner_token = ensured.owner_token;
    // A run without --text only checks the connection: no capture backend,
    // no input hooks; the fake ones stand in and no frame is sent. It still
    // proves the token of the brain this run started.
    let result = if a.text.is_none() {
        let backends = fakes::backends(None).0;
        let hooks = RunHooks {
            owner_token,
            ..RunHooks::fake()
        };
        runner::run_with_output(CLIENT_NAME, a, backends, hooks, print)
    } else {
        real(a, capture, owner_token, print)
    };
    match &mut started {
        // The brain this run started: if it died, its own output says why.
        Some(b) => result.map_err(|e| match b.exited() {
            Some(why) => format!("{e}\n{why}"),
            None => e,
        }),
        None => result.map_err(explain),
    }
}

/// "cannot reach the brain" alone does not say what to do: add how to start
/// one. Only for a brain this run did not start.
pub fn explain(error: String) -> String {
    if error.starts_with("cannot reach the brain:") {
        format!("{error}\n{}", brain::START_HINT)
    } else {
        error
    }
}

#[cfg(windows)]
fn real(
    a: &Args,
    capture: CaptureBackend,
    owner_token: Option<String>,
    output: impl FnMut(String),
) -> Result<(), String> {
    win::init()?;
    let target = a.private.as_deref().map(win::find_target).transpose()?;
    let backends = win::backends_with_capture(
        target,
        a.mode == freefall_client_core::protocol::Mode::Background,
        capture,
    )?;
    let monitor = win::monitor::Monitor::start()?;
    let hooks = RunHooks {
        // Unused without --private (full screen binds nothing).
        target: target.unwrap_or(FAKE_TARGET),
        // The session owns the monitor; the hooks come off when it ends.
        user_events: Box::new(move || monitor.drain()),
        // What is shared, printed once the user said yes.
        consent: Some(Gate::terminal(a.yes).sharing(disclosure_for(a, capture))),
        owner_token,
    };
    runner::run_with_output(CLIENT_NAME, a, backends, hooks, output)
}

#[cfg(not(windows))]
fn real(a: &Args, _capture: CaptureBackend, owner_token: Option<String>, _: impl FnMut(String)) -> Result<(), String> {
    let _ = RunHooks {
        target: FAKE_TARGET,
        user_events: Box::new(Vec::new),
        consent: Some(Gate::terminal(a.yes)),
        owner_token,
    };
    Err("the real Windows backends run on Windows only; use --fake here".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_name_reports_the_package_release() {
        let release = CLIENT_NAME.strip_prefix("freefall-windows/").unwrap();
        assert!(release.split('.').eq(env!("CARGO_PKG_VERSION").split('.').take(2)));
    }

    #[test]
    fn the_disclosure_names_what_is_shared() {
        let full = runner::parse_args(&["--fake".to_string()]).unwrap();
        assert!(disclosure(&full).contains("full screen"));
        assert!(disclosure(&full).contains("Esc twice"));
        assert!(
            disclosure(&full).contains("running as administrator has focus"),
            "the hooks' known gap is said"
        );
        let private = runner::parse_args(&["--private".to_string(), "notepad".to_string()]).unwrap();
        assert!(disclosure(&private).contains("only the windows of notepad"));
    }

    #[test]
    fn a_refused_brain_says_how_to_start_one() {
        let refused = "cannot reach the brain: connection refused (os error 10061)".to_string();
        let explained = explain(refused.clone());
        assert!(explained.starts_with(&refused));
        assert!(explained.contains("freefall-brain.cmd"), "{explained}");
        assert!(explained.contains("--port"), "{explained}");
        let other = "handshake failed: bad response".to_string();
        assert_eq!(explain(other.clone()), other);
    }

    #[test]
    fn real_backends_say_where_they_run() {
        #[cfg(not(windows))]
        assert!(
            real(&runner::parse_args(&[]).unwrap(), CaptureBackend::Wgc, None, |_| {})
                .unwrap_err()
                .contains("Windows only")
        );
    }

    #[test]
    fn capture_flag_defaults_to_wgc_accepts_gdi_and_rejects_invalid_or_private() {
        let s = |v: &[&str]| -> Vec<String> { v.iter().map(|x| x.to_string()).collect() };
        match parse_command(&s(&["--fake"])).unwrap() {
            Command::Run { capture, .. } => assert_eq!(capture, CaptureBackend::Wgc),
            other => panic!("unexpected {other:?}"),
        }
        match parse_command(&s(&["--capture", "wgc", "--private", "notepad"])).unwrap() {
            Command::Run { capture, args } => {
                assert_eq!(capture, CaptureBackend::Wgc);
                assert_eq!(args.private.as_deref(), Some("notepad"));
            }
            other => panic!("unexpected {other:?}"),
        }
        match parse_command(&s(&["--capture", "gdi"])).unwrap() {
            Command::Run { capture, args } => {
                assert_eq!(capture, CaptureBackend::Gdi);
                assert_eq!(args.private, None);
            }
            other => panic!("unexpected {other:?}"),
        }
        assert!(
            parse_command(&s(&["--capture"]))
                .unwrap_err()
                .contains("--capture needs a value")
        );
        assert!(
            parse_command(&s(&["--capture", "dxgi"]))
                .unwrap_err()
                .contains("wgc or gdi")
        );
        let priv_err = parse_command(&s(&["--capture", "gdi", "--private", "notepad"])).unwrap_err();
        assert!(
            priv_err.contains("--capture gdi") && priv_err.contains("Private mode"),
            "{priv_err}"
        );
        assert!(
            parse_command(&s(&["--check-capture", "--capture", "gdi"]))
                .unwrap_err()
                .contains("cannot be combined")
        );
        let usage = parse_command(&s(&["--help"])).unwrap_err();
        assert!(usage.contains("--capture wgc|gdi"), "{usage}");
    }

    #[test]
    fn disclosure_reflects_wgc_border_vs_gdi_fallback() {
        let full = runner::parse_args(&["--fake".to_string()]).unwrap();
        let wgc = disclosure_for(&full, CaptureBackend::Wgc);
        assert!(wgc.contains("yellow border around what is shared"), "{wgc}");
        let gdi = disclosure_for(&full, CaptureBackend::Gdi);
        assert!(
            gdi.contains("GDI fallback") && gdi.contains("no Windows yellow border"),
            "{gdi}"
        );
    }

    #[test]
    fn check_capture_parses_standalone_and_rejects_other_flags() {
        let s = |v: &[&str]| -> Vec<String> { v.iter().map(|x| x.to_string()).collect() };
        assert_eq!(parse_command(&s(&["--check-capture"])), Ok(Command::CheckCapture));
        assert!(
            parse_command(&s(&["--check-capture", "--fake"]))
                .unwrap_err()
                .contains("cannot be combined")
        );
        assert!(
            parse_command(&s(&["--private", "notepad", "--check-capture"]))
                .unwrap_err()
                .contains("cannot be combined")
        );
        assert!(
            parse_command(&s(&["--check-capture", "--check-capture"]))
                .unwrap_err()
                .contains("cannot be combined")
        );
        let usage = parse_command(&s(&["--help"])).unwrap_err();
        assert!(usage.contains("--check-capture"), "{usage}");
    }

    #[test]
    fn check_capture_reports_zero_on_ok_and_one_on_diagnostics_failure() {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run_check_capture(
            || Ok("capture ok: Windows.Graphics.Capture supported".into()),
            |l| out.push(l),
            |l| err.push(l),
        );
        assert_eq!(code, 0);
        assert_eq!(out, ["capture ok: Windows.Graphics.Capture supported"]);
        assert!(err.is_empty());

        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run_check_capture(|| Err("capture: session 0".into()), |l| out.push(l), |l| err.push(l));
        assert_eq!(code, 1);
        assert!(out.is_empty());
        assert_eq!(err, ["error: capture: session 0"]);
    }
}
