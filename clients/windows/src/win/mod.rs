//! The real Windows backends. Compiled on Windows only; every decision they
//! make lives in the OS-neutral modules next to this one, tested on any OS.

pub mod ax;
pub mod capture;
pub mod input;
pub mod jpeg;
pub mod monitor;
pub mod probe;

use freefall_client_core::backend::Backends;
use freefall_client_core::privacy::TargetBinding;
use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};

use crate::winlist;

/// Once per session thread: per-monitor DPI awareness (every coordinate is a
/// physical pixel) and a WinRT multithreaded apartment. Tolerates repeated
/// calls and threads that already initialized an STA apartment.
pub fn init() -> Result<(), String> {
    // SAFETY: process-wide DPI setting and thread-local WinRT init.
    unsafe {
        // Fails when already set (by a manifest): fine either way.
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        match RoInitialize(RO_INIT_MULTITHREADED) {
            Ok(()) => {}
            Err(e) if e.code() == RPC_E_CHANGED_MODE => {}
            Err(e) => return Err(format!("WinRT: {e}")),
        }
    }
    Ok(())
}

/// The app instance for `--private NAME`: the process of the topmost visible
/// window whose executable is NAME.exe (a Store app's through its frame).
/// When none matches, the error lists the windows that were considered.
pub fn find_target(name: &str) -> Result<TargetBinding, String> {
    let target = winlist::find_target_in(
        &probe::raw_windows(),
        name,
        &probe::memo_start_time(),
        &probe::image_path,
        &probe::title,
    )?;
    winlist::check_elevation(probe::self_elevation(), probe::elevation(target.pid), name)?;
    Ok(target)
}

/// Enumerate connected displays locally (DPI-aware physical pixels) without
/// starting a brain, capturing frames, or installing input hooks (#26).
pub fn list_displays() -> Result<Vec<freefall_client_core::protocol::DisplayInfo>, String> {
    init()?;
    capture::list_displays()
}

/// Check Windows session, privacy consent, WGC support, and D3D11/WARP
/// availability locally without starting a brain, capturing any frame, or
/// installing input hooks (#21).
pub fn check_capture() -> Result<String, String> {
    init()?;
    capture::check_capture()
}

/// Capture, UI Automation, input and the process probe. `target` is the
/// bound instance in Private mode; None for full screen.
pub fn backends(target: Option<TargetBinding>, background: bool) -> Result<Backends, String> {
    backends_with_capture(target, background, crate::CaptureBackend::Wgc)
}

/// Like [`backends`], selecting either WGC (default) or opt-in full-screen GDI
/// fallback capture (`--capture gdi`) (#22).
pub fn backends_with_capture(
    target: Option<TargetBinding>,
    background: bool,
    capture: crate::CaptureBackend,
) -> Result<Backends, String> {
    backends_with_display(target, background, capture, None)
}

/// Like [`backends_with_capture`], optionally pinning full-screen capture to an
/// explicit 1-based display index by `HMONITOR` (#26).
pub fn backends_with_display(
    target: Option<TargetBinding>,
    background: bool,
    capture: crate::CaptureBackend,
    display: Option<u32>,
) -> Result<Backends, String> {
    let capture: Box<dyn freefall_client_core::backend::Capture> = match capture {
        crate::CaptureBackend::Wgc => Box::new(capture::WinCapture::new_with_display(target, display)?),
        crate::CaptureBackend::Gdi => Box::new(capture::GdiCapture::new_with_display(target, display)?),
    };
    Ok(Backends {
        capture,
        ax: Box::new(ax::WinAx::new(background)?),
        input: Box::new(input::WinInput::default()),
        probe: Box::new(probe::WinProbe),
    })
}
