//! End to end on a real Windows desktop (the windows-latest runner): the real
//! backends against the Win32 fixture app and the real brain with a scripted
//! fake model. Private mode, background mode: the client reads the fixture's
//! UI Automation tree, the scripted planner types into the Name field and
//! presses the button by element number, and the fixture reports the press.
//! Also: a full-screen frame, and the hooks seeing Esc twice.
//!
//! These inject input and capture the screen, so they only run when
//! FREEFALL_WINDOWS_E2E=1 (CI sets it); elsewhere they return at once. With
//! it set, the Private-mode test needs FREEFALL_PYTHON pointing at a Python
//! with the brain installed, and fails without it rather than skipping.
#![cfg(windows)]

use std::cell::RefCell;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use freefall_client_core::backend::{Accessibility, AxAction, Capture, Frame};
use freefall_client_core::privacy::{self, AxNode, CapturePlan, CaptureScope, TargetBinding, WindowInfo};
use freefall_client_core::protocol::{AxElement, BrainEvent, DisplayInfo, Mode};
use freefall_client_core::safety::{Decision, InputArbiter};
use freefall_client_core::transport::WsTransport;
use freefall_client_core::{Client, ClientConfig};
use freefall_windows::{CLIENT_NAME, win};

const SECRET: &str = "fixture-secret-7f3a";

fn enabled() -> bool {
    if std::env::var("FREEFALL_WINDOWS_E2E").as_deref() != Ok("1") {
        eprintln!("skipped: set FREEFALL_WINDOWS_E2E=1 on a Windows desktop you can give to the test");
        return false;
    }
    true
}

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..").join("..")
}

struct Proc(Child);

impl Drop for Proc {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn lines(child: &mut Child) -> Receiver<String> {
    let (tx, rx) = channel();
    let out = child.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    rx
}

/// The real brain with the scripted fake model, reading its replies from `script`.
/// Only called once `enabled()`: with FREEFALL_WINDOWS_E2E=1 a missing
/// FREEFALL_PYTHON fails the test, so a CI step without it cannot pass by
/// skipping.
fn brain(script: &PathBuf) -> (Proc, String) {
    let python = std::env::var("FREEFALL_PYTHON")
        .expect("FREEFALL_WINDOWS_E2E=1 needs FREEFALL_PYTHON: a Python with the brain installed");
    let root = repo();
    let data = root.join(".scratch").join("fake-brain-windows");
    std::fs::create_dir_all(&data).unwrap();
    let mut child = Command::new(python)
        .arg(root.join("clients").join("scripts").join("fake_brain.py"))
        .args(["--provider", "fake:scripted", "--data-dir"])
        .arg(&data)
        .current_dir(&root)
        .env("FREEFALL_FAKE_SCRIPT_FILE", script)
        .env_remove("OPENAI_API_KEY")
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("GEMINI_API_KEY")
        .env_remove("OPENROUTER_API_KEY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("start the fake brain");
    let rx = lines(&mut child);
    let line = rx
        .recv_timeout(Duration::from_secs(30))
        .expect("fake brain printed no port");
    let port = line
        .trim()
        .strip_prefix("PORT ")
        .unwrap_or_else(|| panic!("fake brain said {line:?}"))
        .to_string();
    (Proc(child), format!("ws://127.0.0.1:{port}/v1/session"))
}

struct Fixture {
    _proc: Proc,
    pid: u32,
    out: Receiver<String>,
}

fn fixture() -> Fixture {
    let mut child = Command::new(env!("CARGO_BIN_EXE_freefall-fixture"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("start the fixture");
    let out = lines(&mut child);
    let ready = out.recv_timeout(Duration::from_secs(10)).expect("fixture not ready");
    let pid = ready
        .strip_prefix("ready pid=")
        .and_then(|p| p.parse().ok())
        .unwrap_or_else(|| panic!("{ready:?}"));
    Fixture {
        _proc: Proc(child),
        pid,
        out,
    }
}

/// Records every tree the real backend returns.
struct RecordingAx {
    inner: Box<dyn Accessibility>,
    trees: Rc<RefCell<Vec<Vec<AxNode>>>>,
    reads: Rc<RefCell<Vec<TargetBinding>>>,
}

impl Accessibility for RecordingAx {
    fn tree(&mut self, target: TargetBinding, region: [f64; 4], frame: [u32; 2]) -> Result<Vec<AxNode>, String> {
        self.reads.borrow_mut().push(target);
        let t = self.inner.tree(target, region, frame)?;
        self.trees.borrow_mut().push(t.clone());
        Ok(t)
    }
    fn act(&mut self, target: TargetBinding, element: &AxElement, action: &AxAction) -> Result<&'static str, String> {
        self.inner.act(target, element, action)
    }
}

/// Owner, width and height of one captured frame.
type FrameRecord = (Option<TargetBinding>, u32, u32);

/// Records the owner and size of every frame.
struct RecordingCapture {
    inner: Box<dyn Capture>,
    frames: Rc<RefCell<Vec<FrameRecord>>>,
}

impl Capture for RecordingCapture {
    fn displays(&self) -> Vec<DisplayInfo> {
        self.inner.displays()
    }
    fn display_bounds(&self, display: u32) -> Option<[f64; 4]> {
        self.inner.display_bounds(display)
    }
    fn windows(&self) -> Vec<WindowInfo> {
        self.inner.windows()
    }
    fn grab(&mut self, display: u32, plan: &CapturePlan) -> Result<Frame, String> {
        let f = self.inner.grab(display, plan)?;
        assert_eq!(&f.jpeg[..2], &[0xFF, 0xD8], "a JPEG");
        self.frames.borrow_mut().push((f.owner, f.width, f.height));
        Ok(f)
    }
}

fn values(nodes: &[AxNode], out: &mut Vec<String>) {
    for n in nodes {
        out.extend(n.value.clone());
        out.extend(n.title.clone());
        out.extend(n.label.clone());
        values(&n.children, out);
    }
}

#[test]
fn private_background_session_types_and_presses_through_ui_automation() {
    if !enabled() {
        return;
    }
    let script = repo().join(".scratch").join("windows-e2e-script.txt");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(&script, "done \"nothing yet\"\n").unwrap();
    let (_brain, url) = brain(&script);
    win::init().unwrap();
    let fx = fixture();

    let deadline = Instant::now() + Duration::from_secs(10);
    let target = loop {
        match win::find_target("freefall-fixture") {
            Ok(t) => break t,
            Err(e) if Instant::now() > deadline => panic!("{e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    assert_eq!(target.pid, fx.pid);

    // A Background session: focus-stealing UIA actions are refused (#747);
    // typing (SetValue) and pressing (Invoke) still run.
    let mut b = win::backends(Some(target), true).unwrap();
    let trees = Rc::new(RefCell::new(Vec::new()));
    let reads = Rc::new(RefCell::new(Vec::new()));
    let frames = Rc::new(RefCell::new(Vec::new()));
    b.ax = Box::new(RecordingAx {
        inner: b.ax,
        trees: trees.clone(),
        reads: reads.clone(),
    });
    b.capture = Box::new(RecordingCapture {
        inner: b.capture,
        frames: frames.clone(),
    });

    let mut cfg = ClientConfig::new(CLIENT_NAME);
    cfg.mode = Mode::Background;
    cfg.scope = CaptureScope::Private {
        display: 1,
        binding: target,
        name: "freefall-fixture".into(),
    };
    assert_eq!(cfg.platform.as_deref(), Some("windows"));
    let t = WsTransport::connect(&url, Duration::from_secs(5)).unwrap();
    let mut c = Client::new(cfg, t, b);
    c.start(Duration::from_secs(10)).unwrap();
    assert!(c.capture_once().unwrap(), "first Private-mode frame: {:?}", c.log);

    // Number the elements exactly as the client did, then script the planner.
    let (owner, w, h) = *frames.borrow().last().unwrap();
    assert_eq!(owner, Some(target), "Private-mode frames come from the target only");
    let tree = trees.borrow().last().unwrap().clone();
    let (table, _) = privacy::element_table(&tree, target, [w, h]);
    let field = table
        .iter()
        .find(|e| e.role == "field")
        .unwrap_or_else(|| panic!("no field in {table:?}"));
    let button = table
        .iter()
        .find(|e| e.title.as_deref() == Some("Press me"))
        .unwrap_or_else(|| panic!("no button in {table:?}"));
    assert_eq!(
        table.iter().filter(|e| e.role == "field").count(),
        1,
        "the password field is never listed: {table:?}"
    );
    std::fs::write(
        &script,
        format!(
            "type #{} \"hello from freefall\"\npress #{}\ndone \"typed and pressed\"\n",
            field.n.unwrap(),
            button.n.unwrap()
        ),
    )
    .unwrap();

    c.send_text("fill in the name and press the button").unwrap();
    let deadline = Instant::now() + Duration::from_secs(40);
    let mut last = Instant::now();
    loop {
        assert!(
            Instant::now() < deadline,
            "task did not finish: {:?} {:?}",
            c.results,
            c.log
        );
        if let Some(BrainEvent::TaskUpdated(t)) = c.pump(Duration::from_millis(100)).unwrap()
            && t.state == "done"
        {
            break;
        }
        if last.elapsed() > Duration::from_millis(500) {
            c.capture_once().unwrap();
            last = Instant::now();
        }
    }
    let via: Vec<String> = c
        .results
        .iter()
        .map(|r| r.observed.as_ref().map(|o| o["via"].to_string()).unwrap_or_default())
        .collect();
    assert!(c.results.iter().all(|r| r.ok), "{:?}", c.results);
    assert!(via.iter().any(|v| v.contains("ax-value")), "{via:?}");
    assert!(via.iter().any(|v| v.contains("ax-press")), "{via:?}");
    let pressed = fx
        .out
        .recv_timeout(Duration::from_secs(5))
        .expect("the fixture saw no press");
    assert_eq!(pressed, "pressed name=hello from freefall");

    // Privacy: the secret never left the client, nothing else was read.
    let mut seen = Vec::new();
    for t in trees.borrow().iter() {
        values(t, &mut seen);
    }
    assert!(
        !seen.iter().any(|v| v.contains(SECRET)),
        "the password field was read: {seen:?}"
    );
    assert!(reads.borrow().iter().all(|r| *r == target));
    assert!(frames.borrow().iter().all(|(o, _, _)| *o == Some(target)));
}

#[test]
fn full_screen_capture_sends_the_primary_display() {
    if !enabled() {
        return;
    }
    // Each step is logged first, so a crash in native code names its call.
    eprintln!("capture e2e: backends");
    win::init().unwrap();
    let mut b = win::backends(None, false).unwrap();
    let bounds = b.capture.display_bounds(1).unwrap();
    eprintln!("capture e2e: display 1 is {bounds:?}, grabbing");
    let plan = privacy::plan_capture(&CaptureScope::FullScreen { display: 1 }, bounds, &[]).unwrap();
    let f = b.capture.grab(1, &plan).unwrap();
    eprintln!("capture e2e: frame {}x{}", f.width, f.height);
    assert_eq!(&f.jpeg[..2], &[0xFF, 0xD8]);
    assert_eq!(f.owner, None);
    let ts = f.captured_at.expect("WGC frame carries acquisition timestamp");
    assert!(ts <= Instant::now());
    assert!(f.width as f64 <= bounds[2] && f.width <= 1920 && f.height > 0);
}

/// Regression (#19): opening and grabbing Windows Graphics Capture across two
/// separate threads (and tearing down the first session before opening the
/// second) must not fault with 0xc0000005.
#[test]
fn capture_opens_on_a_second_thread() {
    if !enabled() {
        return;
    }
    let open_and_grab = || {
        std::thread::spawn(|| {
            win::init().unwrap();
            let mut b = win::backends(None, false).unwrap();
            let bounds = b.capture.display_bounds(1).unwrap();
            let plan = privacy::plan_capture(&CaptureScope::FullScreen { display: 1 }, bounds, &[]).unwrap();
            let f = b.capture.grab(1, &plan).unwrap();
            assert_eq!(&f.jpeg[..2], &[0xFF, 0xD8]);
        })
    };
    open_and_grab().join().unwrap();
    open_and_grab().join().unwrap();
}

/// Regression (#19): win::init() must succeed idempotently on repeated calls
/// and on a thread that already initialized a single-threaded apartment (STA).
#[test]
fn win_init_tolerates_repeat_and_existing_sta_apartment() {
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

    std::thread::spawn(|| {
        win::init().unwrap();
        win::init().unwrap();
    })
    .join()
    .unwrap();

    std::thread::spawn(|| {
        // SAFETY: balanced with CoUninitialize below on this fresh thread.
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        }
        let res = win::init();
        unsafe { CoUninitialize() };
        res.unwrap();
    })
    .join()
    .unwrap();
}

/// Decode a JPEG byte slice to `(width, height, packed 24-bit BGR)` via WIC.
fn decode_jpeg_bgr24(jpeg: &[u8]) -> (u32, u32, Vec<u8>) {
    use windows::Win32::Graphics::Imaging::{
        CLSID_WICImagingFactory, GUID_WICPixelFormat24bppBGR, IWICImagingFactory, WICBitmapDitherTypeNone,
        WICBitmapPaletteTypeCustom, WICDecodeMetadataCacheOnLoad,
    };
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};

    // SAFETY: COM is initialized on this thread by win::init(); all pointers are valid for the call.
    unsafe {
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).unwrap();
        let stream = factory.CreateStream().unwrap();
        stream.InitializeFromMemory(jpeg).unwrap();
        let decoder = factory
            .CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnLoad)
            .unwrap();
        let frame = decoder.GetFrame(0).unwrap();
        let (mut w, mut h) = (0u32, 0u32);
        frame.GetSize(&mut w, &mut h).unwrap();
        let converter = factory.CreateFormatConverter().unwrap();
        converter
            .Initialize(
                &frame,
                &GUID_WICPixelFormat24bppBGR,
                WICBitmapDitherTypeNone,
                None,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .unwrap();
        let stride = (w * 3).div_ceil(4) * 4;
        let mut buf = vec![0u8; (stride * h) as usize];
        converter.CopyPixels(std::ptr::null(), stride, &mut buf).unwrap();
        let mut packed = Vec::with_capacity((w * h * 3) as usize);
        for y in 0..h as usize {
            let row = &buf[y * stride as usize..y * stride as usize + (w * 3) as usize];
            packed.extend_from_slice(row);
        }
        (w, h, packed)
    }
}

/// Regression (#20): growing a captured window in Private mode beyond its
/// initial WGC frame pool size must immediately recreate the pool and return
/// an unclipped frame at the full new dimensions rather than black padding.
#[test]
fn grown_window_is_captured_without_clipping() {
    if !enabled() {
        return;
    }
    use windows::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos};

    win::init().unwrap();
    let fx = fixture();
    let deadline = Instant::now() + Duration::from_secs(10);
    let target = loop {
        match win::find_target("freefall-fixture") {
            Ok(t) => break t,
            Err(e) if Instant::now() > deadline => panic!("{e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    assert_eq!(target.pid, fx.pid);

    let mut b = win::backends(Some(target), true).unwrap();
    let scope = CaptureScope::Private {
        display: 1,
        binding: target,
        name: "freefall-fixture".into(),
    };
    let bounds = b.capture.display_bounds(1).unwrap();
    let (hwnd, orig_rect) = win::probe::windows()
        .into_iter()
        .find(|(_, w)| w.owner.pid == target.pid)
        .map(|(h, w)| (win::probe::hwnd(h), w.rect))
        .expect("fixture window");
    let plan1 = privacy::plan_capture(&scope, bounds, &b.capture.windows()).unwrap();
    let f1 = b.capture.grab(1, &plan1).unwrap();
    assert!(f1.width > 0 && f1.height > 0);

    // Grow the fixture window well past its initial frame pool in both axes.
    let target_w = orig_rect[2].round() as i32 + 260;
    let target_h = orig_rect[3].round() as i32 + 180;
    // SAFETY: resizing our own fixture window on the desktop.
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            orig_rect[0].round() as i32,
            orig_rect[1].round() as i32,
            target_w,
            target_h,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
    }
    // Wait for DWM to produce a frame at the new size into the existing pool.
    std::thread::sleep(Duration::from_millis(200));

    let windows2 = b.capture.windows();
    let grown_rect = windows2
        .iter()
        .find(|w| w.owner.pid == target.pid)
        .expect("grown fixture window")
        .rect;
    assert!(
        grown_rect[2] > orig_rect[2] + 100.0 && grown_rect[3] > orig_rect[3] + 100.0,
        "fixture did not grow: orig={orig_rect:?} grown={grown_rect:?}"
    );

    let plan2 = privacy::plan_capture(&scope, bounds, &windows2).unwrap();
    let f2 = b.capture.grab(1, &plan2).unwrap();
    assert!(
        f2.width > f1.width && f2.height > f1.height,
        "grown frame should be larger than initial: f1={}x{} f2={}x{}",
        f1.width,
        f1.height,
        f2.width,
        f2.height
    );

    let (w, h, bgr) = decode_jpeg_bgr24(&f2.jpeg);
    assert_eq!((w, h), (f2.width, f2.height));
    let px_at_global = |gx: f64, gy: f64| -> [u8; 3] {
        let fx = ((gx - plan2.region[0]) * w as f64 / plan2.region[2]).floor() as u32;
        let fy = ((gy - plan2.region[1]) * h as f64 / plan2.region[3]).floor() as u32;
        let i = ((fy * w + fx) * 3) as usize;
        [bgr[i], bgr[i + 1], bgr[i + 2]]
    };
    let orig_pt = px_at_global(orig_rect[0] + orig_rect[2] * 0.7, orig_rect[1] + orig_rect[3] * 0.8);
    let right_x = orig_rect[0] + orig_rect[2] + (grown_rect[2] - orig_rect[2]) * 0.5;
    let bottom_y = orig_rect[1] + orig_rect[3] + (grown_rect[3] - orig_rect[3]) * 0.5;
    let right_grown = px_at_global(right_x, orig_rect[1] + orig_rect[3] * 0.5);
    let bottom_grown = px_at_global(orig_rect[0] + orig_rect[2] * 0.5, bottom_y);
    let corner_grown = px_at_global(right_x, bottom_y);
    assert!(
        orig_pt.iter().any(|&c| c > 100),
        "original window area should be painted: {orig_pt:?}"
    );
    assert!(
        right_grown.iter().any(|&c| c > 100),
        "grown right strip was clipped to black: {right_grown:?} (orig={orig_pt:?})"
    );
    assert!(
        bottom_grown.iter().any(|&c| c > 100),
        "grown bottom strip was clipped to black: {bottom_grown:?} (orig={orig_pt:?})"
    );
    assert!(
        corner_grown.iter().any(|&c| c > 100),
        "grown corner was clipped to black: {corner_grown:?} (orig={orig_pt:?})"
    );

    // Shrinking back down must continue to capture cleanly without failing pool recreation.
    // SAFETY: resizing our own fixture window back to its initial size.
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            orig_rect[0].round() as i32,
            orig_rect[1].round() as i32,
            orig_rect[2].round() as i32,
            orig_rect[3].round() as i32,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
        .unwrap();
    }
    std::thread::sleep(Duration::from_millis(150));
    let windows3 = b.capture.windows();
    let plan3 = privacy::plan_capture(&scope, bounds, &windows3).unwrap();
    let f3 = b.capture.grab(1, &plan3).unwrap();
    assert!(
        f3.width < f2.width && f3.height < f2.height,
        "shrunk frame should be smaller than grown: f2={}x{} f3={}x{}",
        f2.width,
        f2.height,
        f3.width,
        f3.height
    );
}

/// Regression (#21): `freefall-windows --check-capture` verifies WGC/D3D11
/// locally without starting a brain or hooks, exiting 0 alone and 2 with other flags.
#[test]
fn check_capture_cli_exits_zero_alone_and_two_with_other_flags() {
    if !enabled() {
        return;
    }
    let ok = Command::new(env!("CARGO_BIN_EXE_freefall-windows"))
        .arg("--check-capture")
        .output()
        .expect("run freefall-windows --check-capture");
    let stdout = String::from_utf8_lossy(&ok.stdout);
    let stderr = String::from_utf8_lossy(&ok.stderr);
    assert_eq!(ok.status.code(), Some(0), "stdout={stdout:?} stderr={stderr:?}");
    assert!(
        stdout.contains("capture ok:") && stdout.contains("D3D11"),
        "unexpected stdout: {stdout:?}"
    );
    assert!(stderr.trim().is_empty(), "unexpected stderr: {stderr:?}");

    let bad = Command::new(env!("CARGO_BIN_EXE_freefall-windows"))
        .args(["--check-capture", "--fake"])
        .output()
        .expect("run freefall-windows --check-capture --fake");
    assert_eq!(bad.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&bad.stderr).contains("cannot be combined"),
        "stderr={:?}",
        String::from_utf8_lossy(&bad.stderr)
    );
}

/// Regression (#22): `--capture gdi` captures a valid full-screen JPEG frame
/// matching the same contract as WGC, while refusing Private mode in both the
/// backend and the CLI (exit code 2).
#[test]
fn gdi_full_screen_capture_produces_valid_jpeg_and_refuses_private_mode() {
    if !enabled() {
        return;
    }
    win::init().unwrap();
    let mut b = win::backends_with_capture(None, false, freefall_windows::CaptureBackend::Gdi).unwrap();
    let bounds = b.capture.display_bounds(1).unwrap();
    let plan = privacy::plan_capture(&CaptureScope::FullScreen { display: 1 }, bounds, &[]).unwrap();
    let f = b.capture.grab(1, &plan).unwrap();
    assert_eq!(&f.jpeg[..2], &[0xFF, 0xD8]);
    assert_eq!(f.owner, None);
    assert!(f.width as f64 <= bounds[2] && f.width <= 1920 && f.height > 0);
    let (w, h, bgr) = decode_jpeg_bgr24(&f.jpeg);
    assert_eq!((w, h), (f.width, f.height));
    assert_eq!(bgr.len(), (w * h * 3) as usize);

    // Backend-level fail-closed check for Private mode.
    let target = TargetBinding { pid: 1, start_time: 1 };
    let err = win::backends_with_capture(Some(target), false, freefall_windows::CaptureBackend::Gdi)
        .err()
        .expect("GDI must refuse Private mode");
    assert!(err.contains("Private mode"), "{err}");

    // CLI-level refusal: exit code 2.
    let cli = Command::new(env!("CARGO_BIN_EXE_freefall-windows"))
        .args(["--capture", "gdi", "--private", "notepad"])
        .output()
        .expect("run freefall-windows --capture gdi --private notepad");
    assert_eq!(cli.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&cli.stderr);
    assert!(
        stderr.contains("--capture gdi") && stderr.contains("Private mode"),
        "{stderr:?}"
    );
}

/// Regression (#26): `--list-displays` prints local displays without starting
/// a brain or hooks (exit 0 alone, exit 2 combined), and `--display` rejects
/// 0, `--private`, and out-of-range indices before starting a brain.
#[test]
fn list_displays_and_display_selection_cli() {
    if !enabled() {
        return;
    }
    let list = Command::new(env!("CARGO_BIN_EXE_freefall-windows"))
        .arg("--list-displays")
        .output()
        .expect("run freefall-windows --list-displays");
    let stdout = String::from_utf8_lossy(&list.stdout);
    let stderr = String::from_utf8_lossy(&list.stderr);
    assert_eq!(list.status.code(), Some(0), "stdout={stdout:?} stderr={stderr:?}");
    assert!(
        stdout.contains("1:") && stdout.contains("(primary)"),
        "unexpected --list-displays output: {stdout:?}"
    );
    assert!(stderr.trim().is_empty(), "unexpected stderr: {stderr:?}");

    let bad_combo = Command::new(env!("CARGO_BIN_EXE_freefall-windows"))
        .args(["--list-displays", "--fake"])
        .output()
        .expect("run --list-displays --fake");
    assert_eq!(bad_combo.status.code(), Some(2));

    let bad_zero = Command::new(env!("CARGO_BIN_EXE_freefall-windows"))
        .args(["--display", "0"])
        .output()
        .expect("run --display 0");
    assert_eq!(bad_zero.status.code(), Some(2));

    let bad_private = Command::new(env!("CARGO_BIN_EXE_freefall-windows"))
        .args(["--display", "2", "--private", "notepad"])
        .output()
        .expect("run --display 2 --private notepad");
    assert_eq!(bad_private.status.code(), Some(2));

    let oob = Command::new(env!("CARGO_BIN_EXE_freefall-windows"))
        .args(["--display", "99", "--text", "hi"])
        .output()
        .expect("run --display 99");
    assert_eq!(oob.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&oob.stderr).contains("display 99 not found"),
        "stderr={:?}",
        String::from_utf8_lossy(&oob.stderr)
    );
}

/// Regression (#35): Background clicks must reach a bound target window even
/// when another foreground window covers it (never relying on WindowFromPoint).
#[test]
fn background_click_reaches_occluded_fixture_button() {
    if !enabled() {
        return;
    }
    use freefall_client_core::lines::Button;
    use freefall_client_core::plan::PlannedEvent;
    use windows::Win32::Foundation::{HWND, POINT};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, SW_SHOWNA, ShowWindow, WINDOW_STYLE, WS_EX_TOPMOST, WS_POPUP, WS_VISIBLE,
        WindowFromPoint,
    };
    use windows::core::w;

    struct Cover(HWND);
    impl Drop for Cover {
        fn drop(&mut self) {
            // SAFETY: our own cover window created below.
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }

    win::init().unwrap();
    let fx = fixture();
    let deadline = Instant::now() + Duration::from_secs(10);
    let target = loop {
        match win::find_target("freefall-fixture") {
            Ok(t) => break t,
            Err(e) if Instant::now() > deadline => panic!("{e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    assert_eq!(target.pid, fx.pid);

    let mut b = win::backends(Some(target), true).unwrap();
    let rect = win::probe::windows()
        .into_iter()
        .find(|(_, w)| w.owner.pid == target.pid)
        .expect("fixture window")
        .1
        .rect;
    // Locate the "Press me" button in physical screen coordinates via UIA.
    let frame = [rect[2].round() as u32, rect[3].round() as u32];
    let tree = b.ax.tree(target, rect, frame).unwrap();
    let (table, _) = privacy::element_table(&tree, target, frame);
    let button = table
        .iter()
        .find(|e| e.title.as_deref() == Some("Press me"))
        .unwrap_or_else(|| panic!("no Press me button in {table:?}"));
    let btn_x = rect[0] + button.x as f64 + button.w as f64 / 2.0;
    let btn_y = rect[1] + button.y as f64 + button.h as f64 / 2.0;

    // Place an opaque foreign topmost window right on top of the fixture.
    let cover = unsafe {
        let inst = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST,
            w!("STATIC"),
            w!("Occluder"),
            // SS_NOTIFY (0x0100) makes STATIC opaque to WM_NCHITTEST / WindowFromPoint.
            WS_POPUP | WS_VISIBLE | WINDOW_STYLE(0x0100),
            rect[0].round() as i32 - 20,
            rect[1].round() as i32 - 20,
            rect[2].round() as i32 + 40,
            rect[3].round() as i32 + 40,
            None,
            None,
            Some(inst.into()),
            None,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOWNA);
        Cover(hwnd)
    };
    std::thread::sleep(Duration::from_millis(100));

    // Confirm the button point is genuinely covered by our foreign window.
    let top_at_pt = unsafe {
        WindowFromPoint(POINT {
            x: btn_x.floor() as i32,
            y: btn_y.floor() as i32,
        })
    };
    assert_eq!(
        win::probe::pid_of(top_at_pt),
        std::process::id(),
        "cover window should occlude the fixture button"
    );

    let click = [
        PlannedEvent::MouseMove { x: btn_x, y: btn_y },
        PlannedEvent::MouseDown { button: Button::Left },
        PlannedEvent::MouseUp { button: Button::Left },
    ];
    let via = b.input.post(&click, Mode::Background, Some(target)).unwrap();
    assert_eq!(via, "pid-events");
    let pressed = fx
        .out
        .recv_timeout(Duration::from_secs(3))
        .expect("occluded fixture button saw no click");
    assert_eq!(pressed, "pressed name=");

    // A point outside the fixture (even inside the cover window) is still refused.
    let outside = [
        PlannedEvent::MouseMove {
            x: rect[0] - 10.0,
            y: rect[1] - 10.0,
        },
        PlannedEvent::MouseDown { button: Button::Left },
        PlannedEvent::MouseUp { button: Button::Left },
    ];
    assert_eq!(
        b.input.post(&outside, Mode::Background, Some(target)).unwrap_err(),
        "off_target_window"
    );
    drop(cover);
}

/// Regression (#37): Background typing into an unfocused Win32 window must
/// route WM_CHAR to the editable child control rather than silently dropping
/// text on the top-level container window.
#[test]
fn background_typing_delivers_text_to_unfocused_fixture_edit_control() {
    if !enabled() {
        return;
    }
    use freefall_client_core::lines::Button;
    use freefall_client_core::plan::PlannedEvent;

    win::init().unwrap();
    let fx = fixture();
    let deadline = Instant::now() + Duration::from_secs(10);
    let target = loop {
        match win::find_target("freefall-fixture") {
            Ok(t) => break t,
            Err(e) if Instant::now() > deadline => panic!("{e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    assert_eq!(target.pid, fx.pid);

    let mut b = win::backends(Some(target), true).unwrap();
    let rect = win::probe::windows()
        .into_iter()
        .find(|(_, w)| w.owner.pid == target.pid)
        .expect("fixture window")
        .1
        .rect;

    // Type directly in Background mode without clicking or focusing the Name field first.
    let typed = b
        .input
        .post(
            &[PlannedEvent::Unicode {
                text: "bg-typed-ok".into(),
            }],
            Mode::Background,
            Some(target),
        )
        .unwrap();
    assert_eq!(typed, "pid-events");
    std::thread::sleep(Duration::from_millis(50));

    // Press the "Press me" button in Background mode and confirm the Name Edit received the text.
    let frame = [rect[2].round() as u32, rect[3].round() as u32];
    let tree = b.ax.tree(target, rect, frame).unwrap();
    let (table, _) = privacy::element_table(&tree, target, frame);
    let button = table
        .iter()
        .find(|e| e.title.as_deref() == Some("Press me"))
        .unwrap_or_else(|| panic!("no Press me button in {table:?}"));
    let btn_x = rect[0] + button.x as f64 + button.w as f64 / 2.0;
    let btn_y = rect[1] + button.y as f64 + button.h as f64 / 2.0;
    b.input
        .post(
            &[
                PlannedEvent::MouseMove { x: btn_x, y: btn_y },
                PlannedEvent::MouseDown { button: Button::Left },
                PlannedEvent::MouseUp { button: Button::Left },
            ],
            Mode::Background,
            Some(target),
        )
        .unwrap();

    let pressed = fx
        .out
        .recv_timeout(Duration::from_secs(3))
        .expect("fixture saw no button press");
    assert_eq!(pressed, "pressed name=bg-typed-ok");
}

/// Regression (#38): Background UIA SetValue and Invoke must not steal
/// foreground focus from another window.
#[test]
fn background_uia_actions_do_not_steal_foreground_focus() {
    if !enabled() {
        return;
    }
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowThreadProcessId, SW_SHOW, SetForegroundWindow,
        ShowWindow, WINDOW_EX_STYLE, WS_POPUP, WS_VISIBLE,
    };
    use windows::core::w;

    struct ForegroundGuard(HWND);
    impl Drop for ForegroundGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }

    win::init().unwrap();
    let fx = fixture();
    let deadline = Instant::now() + Duration::from_secs(10);
    let target = loop {
        match win::find_target("freefall-fixture") {
            Ok(t) => break t,
            Err(e) if Instant::now() > deadline => panic!("{e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    assert_eq!(target.pid, fx.pid);

    // Create and activate a non-target foreground window off to the side.
    let _fg_window = unsafe {
        let inst = GetModuleHandleW(None).unwrap();
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("Foreground"),
            WS_POPUP | WS_VISIBLE,
            20,
            20,
            80,
            40,
            None,
            None,
            Some(inst.into()),
            None,
        )
        .unwrap();
        let _ = ShowWindow(hwnd, SW_SHOW);
        let cur_fg = GetForegroundWindow();
        let fg_tid = if !cur_fg.0.is_null() {
            GetWindowThreadProcessId(cur_fg, None)
        } else {
            0
        };
        let my_tid = GetCurrentThreadId();
        let attached = fg_tid != 0 && fg_tid != my_tid && AttachThreadInput(my_tid, fg_tid, true).as_bool();
        let _ = SetForegroundWindow(hwnd);
        if attached {
            let _ = AttachThreadInput(my_tid, fg_tid, false);
        }
        ForegroundGuard(hwnd)
    };
    std::thread::sleep(Duration::from_millis(100));
    let before_fg = unsafe { GetForegroundWindow() };
    assert_ne!(
        win::probe::pid_of(before_fg),
        target.pid,
        "fixture should not hold foreground focus before Background UIA actions"
    );

    let mut b = win::backends(Some(target), true).unwrap();
    let rect = win::probe::windows()
        .into_iter()
        .find(|(_, w)| w.owner.pid == target.pid)
        .expect("fixture window")
        .1
        .rect;
    let frame = [rect[2].round() as u32, rect[3].round() as u32];
    let tree = b.ax.tree(target, rect, frame).unwrap();
    let (table, _) = privacy::element_table(&tree, target, frame);
    let field = table.iter().find(|e| e.role == "field").expect("Name field");
    let button = table
        .iter()
        .find(|e| e.title.as_deref() == Some("Press me"))
        .expect("Press me button");

    assert_eq!(
        b.ax.act(target, field, &AxAction::Insert("no-steal".into())).unwrap(),
        "ax-value"
    );
    assert_eq!(b.ax.act(target, button, &AxAction::Press).unwrap(), "ax-press");

    let pressed = fx
        .out
        .recv_timeout(Duration::from_secs(3))
        .expect("fixture saw no press");
    assert_eq!(pressed, "pressed name=no-steal");

    let after_fg = unsafe { GetForegroundWindow() };
    assert_ne!(
        win::probe::pid_of(after_fg),
        target.pid,
        "Background UIA actions stole foreground focus onto the fixture"
    );
}

#[test]
fn the_hooks_see_the_users_escape_twice_and_ignore_the_agents() {
    if !enabled() {
        return;
    }
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_ESCAPE,
    };
    let monitor = win::monitor::Monitor::start().unwrap();
    let esc = |extra: usize| {
        let key = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_ESCAPE,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: extra,
                },
            },
        };
        let inputs = [key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)];
        // SAFETY: two initialized keyboard records.
        unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
        std::thread::sleep(Duration::from_millis(50));
    };
    // The agent's own Esc (tagged) twice: ignored.
    esc(freefall_windows::keys::EXTRA_INFO);
    esc(freefall_windows::keys::EXTRA_INFO);
    std::thread::sleep(Duration::from_millis(200));
    let mut a = InputArbiter::new();
    let decisions: Vec<Decision> = monitor.drain().into_iter().map(|e| a.observe(e, true)).collect();
    assert!(!decisions.is_empty(), "the hooks saw nothing");
    assert!(decisions.iter().all(|d| *d == Decision::Ignore), "{decisions:?}");
    // The same keys untagged (as if the user pressed them): Esc twice stops everything.
    esc(0);
    esc(0);
    std::thread::sleep(Duration::from_millis(200));
    let decisions: Vec<Decision> = monitor.drain().into_iter().map(|e| a.observe(e, true)).collect();
    assert!(decisions.contains(&Decision::KillAll), "{decisions:?}");
}

/// Drive mode is not reachable from the binary yet (runner.rs refuses it);
/// this drives the real input backend directly on the runner's desktop.
#[test]
fn drive_holds_are_tracked_released_and_kept_on_the_target() {
    if !enabled() {
        return;
    }
    use freefall_client_core::plan::PlannedEvent;
    use windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState;
    win::init().unwrap();
    let fx = fixture();
    let deadline = Instant::now() + Duration::from_secs(10);
    let target = loop {
        match win::find_target("freefall-fixture") {
            Ok(t) => break t,
            Err(e) if Instant::now() > deadline => panic!("{e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    assert_eq!(target.pid, fx.pid);
    let mut b = win::backends(Some(target), false).unwrap();
    // SAFETY: reads key state only.
    let lshift_down = || unsafe { GetAsyncKeyState(0xA0) } < 0;

    // Full screen drive: hold shift, then a second post is not blocked by
    // the agent's own shift (the modifier guard leaves it out).
    let hold = [PlannedEvent::KeyDown { key: "shift".into() }];
    assert_eq!(b.input.post(&hold, Mode::Drive, None).unwrap(), "hid-events");
    assert!(lshift_down());
    assert_eq!(b.input.held(), ["shift"]);
    assert!(
        b.input
            .post(&[PlannedEvent::Sleep { ms: 1 }], Mode::Drive, None)
            .is_ok(),
        "own hold is not the user's"
    );
    // Esc twice, takeover and exit all go through release_all.
    assert_eq!(b.input.release_all().unwrap(), ["shift"]);
    assert!(!lshift_down(), "shift is up again");
    assert!(b.input.held().is_empty());

    // Private mode drive: a point far outside the fixture's window is refused
    // before anything is sent (the fixture sits at 120,120, 440x200).
    let away = [
        PlannedEvent::MouseMove { x: 5.0, y: 5.0 },
        PlannedEvent::MouseDown {
            button: freefall_client_core::lines::Button::Left,
        },
    ];
    assert!(
        b.input
            .post(&away, Mode::Drive, Some(target))
            .unwrap_err()
            .contains("off_target_window")
    );
    assert!(b.input.held().is_empty(), "nothing went down");
}

#[test]
fn private_pid_target_and_pre_brain_validation_cli() {
    if !enabled() {
        return;
    }
    let bin = env!("CARGO_BIN_EXE_freefall-windows");

    // Invalid pid:0 fails locally before ever attempting to reach or spawn a brain.
    let bad_pid = Command::new(bin)
        .args(["--brain", "ws://127.0.0.1:1", "--private", "pid:0", "--text", "hi"])
        .output()
        .unwrap();
    assert!(!bad_pid.status.success());
    let stderr = String::from_utf8_lossy(&bad_pid.stderr);
    assert!(stderr.contains("positive numeric"), "stderr={stderr}");
    assert!(!stderr.contains("cannot reach the brain"), "stderr={stderr}");

    // Missing app fails locally before ever attempting to reach or spawn a brain.
    let missing = Command::new(bin)
        .args([
            "--brain",
            "ws://127.0.0.1:1",
            "--private",
            "FreefallMissingApp99999",
            "--text",
            "hi",
        ])
        .output()
        .unwrap();
    assert!(!missing.status.success());
    let stderr = String::from_utf8_lossy(&missing.stderr);
    assert!(stderr.contains("no visible window"), "stderr={stderr}");
    assert!(!stderr.contains("cannot reach the brain"), "stderr={stderr}");

    // Real running fixture binds cleanly by exact pid:N.
    win::init().unwrap();
    let fx = fixture();
    let spec = format!("pid:{}", fx.pid);
    let deadline = Instant::now() + Duration::from_secs(10);
    let target = loop {
        match win::find_target(&spec) {
            Ok(t) => break t,
            Err(e) if Instant::now() > deadline => panic!("{e}"),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
    };
    assert_eq!(target.pid, fx.pid);
}

#[test]
fn monitor_restarts_cleanly_after_drop_joining_hook_thread() {
    if !enabled() {
        return;
    }
    for _ in 0..3 {
        let m = win::monitor::Monitor::start().unwrap();
        assert_ne!(win::monitor::user_input_count(), u64::MAX);
        assert!(m.drain().is_empty());
        drop(m);
    }
}
