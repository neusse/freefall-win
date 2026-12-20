//! Windows.Graphics.Capture. Full screen (the default): one capture item for
//! the chosen monitor. Private mode (opt-in): one item per top-level window of
//! the bound app instance, composited on black; no window means no frame,
//! and a failed window capture means no frame (never a fallback to the
//! monitor). D3D11 staging readback, then JPEG through WIC.
//!
//! Capture sessions stay open between frames, so Windows keeps its yellow
//! capture border around what is being shared for the whole run: the
//! system's own live indicator, next to the client's disclosure line.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use freefall_client_core::backend::{Capture, Frame};
use freefall_client_core::privacy::{CapturePlan, TargetBinding, WindowInfo};
use freefall_client_core::protocol::DisplayInfo;
use windows::Graphics::Capture::{
    Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession, IDirect3D11CaptureFramePoolStatics2,
    IGraphicsCaptureSessionStatics,
};
use windows::Graphics::DirectX::Direct3D11::IDirect3DDevice;
use windows::Graphics::DirectX::DirectXPixelFormat;
use windows::Graphics::SizeInt32;
use windows::Win32::Foundation::{ERROR_SUCCESS, HMODULE, LPARAM, RECT};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE, D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ, D3D11_MAPPED_SUBRESOURCE,
    D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING, D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext,
    ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::IDXGIDevice;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap, CreateCompatibleDC,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, EnumDisplayMonitors, GetDC, GetDIBits, GetMonitorInfoW, HBITMAP, HDC,
    HGDIOBJ, HMONITOR, MONITORINFO, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
};
use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
use windows::Win32::System::Threading::GetCurrentProcessId;
use windows::Win32::System::WinRT::Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess};
use windows::Win32::System::WinRT::Graphics::Capture::IGraphicsCaptureItemInterop;
use windows::Win32::UI::WindowsAndMessaging::MONITORINFOF_PRIMARY;
use windows::core::{BOOL, Interface, PCWSTR, w};

use super::jpeg::Jpeg;
use super::probe;
use crate::frame::{self, Bgra, Layer};
use crate::winlist;

const FORMAT: DirectXPixelFormat = DirectXPixelFormat::B8G8R8A8UIntNormalized;
const FIRST_FRAME_WAIT: Duration = Duration::from_secs(2);

fn format_winrt_err(e: windows::core::Error) -> String {
    format!("{} ({:#010x})", e.message(), e.code().0 as u32)
}

fn err(what: &'static str) -> impl Fn(windows::core::Error) -> String {
    move |e| frame::explain_winrt_capture_error(what, &format_winrt_err(e))
}

fn read_reg_sz(root: HKEY, subkey: PCWSTR, name: PCWSTR) -> Option<String> {
    let mut buf = [0u16; 64];
    let mut bytes = (buf.len() * size_of::<u16>()) as u32;
    // SAFETY: stack-allocated UTF-16 output buffer with its exact byte length.
    let status = unsafe {
        RegGetValueW(
            root,
            subkey,
            name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if status != ERROR_SUCCESS {
        return None;
    }
    let len = (bytes as usize / size_of::<u16>()).min(buf.len());
    let s = String::from_utf16_lossy(&buf[..len]);
    Some(s.trim_end_matches('\0').to_string())
}

fn read_reg_dword(root: HKEY, subkey: PCWSTR, name: PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut bytes = size_of::<u32>() as u32;
    // SAFETY: valid out pointer to a local u32 with its exact byte length.
    let status = unsafe {
        RegGetValueW(
            root,
            subkey,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut bytes),
        )
    };
    (status == ERROR_SUCCESS).then_some(value)
}

pub(super) fn read_session_id() -> Option<u32> {
    let mut session = 0u32;
    // SAFETY: a plain out-parameter call on this process's own id.
    unsafe { ProcessIdToSessionId(GetCurrentProcessId(), &mut session) }
        .ok()
        .map(|_| session)
}

pub(super) fn read_privacy_consent() -> frame::PrivacyConsent {
    const CONSENT_KEY: PCWSTR = w!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\graphicsCaptureProgrammatic"
    );
    const NONPACKAGED_KEY: PCWSTR = w!(
        "Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore\\graphicsCaptureProgrammatic\\NonPackaged"
    );
    const POLICY_KEY: PCWSTR = w!("SOFTWARE\\Policies\\Microsoft\\Windows\\AppPrivacy");

    let policy = read_reg_dword(HKEY_LOCAL_MACHINE, POLICY_KEY, w!("LetAppsGraphicsCaptureProgrammatic"));
    let hklm = read_reg_sz(HKEY_LOCAL_MACHINE, CONSENT_KEY, w!("Value"));
    let hkcu = read_reg_sz(HKEY_CURRENT_USER, CONSENT_KEY, w!("Value"));
    let hkcu_np = read_reg_sz(HKEY_CURRENT_USER, NONPACKAGED_KEY, w!("Value"));
    frame::privacy_consent(policy, hklm.as_deref(), hkcu.as_deref(), hkcu_np.as_deref())
}

// Activate WinRT capture statics freshly via `windows::core::factory` instead
// of the generated static methods (`GraphicsCaptureSession::IsSupported()`,
// `Direct3D11CaptureFramePool::CreateFreeThreaded(...)`), which use windows-rs's
// process-wide `FactoryCache` and fault with 0xc0000005 when reused across
// threads under MTA. Also pin `GraphicsCapture.dll` from System32 once so
// Windows cannot unload it while its background capture worker thread is still
// active (see #19 / upstream #1512).
static PINNED_CAPTURE_DLL: std::sync::atomic::AtomicPtr<core::ffi::c_void> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

fn pin_capture_dll() -> Result<(), String> {
    use std::sync::atomic::Ordering;
    use windows::Win32::Foundation::FreeLibrary;
    use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};

    if !PINNED_CAPTURE_DLL.load(Ordering::Acquire).is_null() {
        return Ok(());
    }
    // SAFETY: static NUL-terminated DLL name searched strictly in System32.
    let module = unsafe { LoadLibraryExW(w!("GraphicsCapture.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .map_err(err("GraphicsCapture.dll"))?;
    if PINNED_CAPTURE_DLL
        .compare_exchange(std::ptr::null_mut(), module.0, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        // Another thread pinned it first; release our extra refcount.
        // SAFETY: `module` was just returned by `LoadLibraryExW` above.
        let _ = unsafe { FreeLibrary(module) };
    }
    Ok(())
}

fn is_supported() -> Result<bool, String> {
    let statics: IGraphicsCaptureSessionStatics =
        windows::core::factory::<GraphicsCaptureSession, IGraphicsCaptureSessionStatics>().map_err(format_winrt_err)?;
    let mut supported = false;
    // SAFETY: valid statics COM interface pointer and out pointer to a local bool.
    unsafe { (Interface::vtable(&statics).IsSupported)(Interface::as_raw(&statics), &mut supported) }
        .ok()
        .map_err(format_winrt_err)?;
    Ok(supported)
}

fn create_free_threaded(
    device: &IDirect3DDevice,
    format: DirectXPixelFormat,
    buffers: i32,
    size: SizeInt32,
) -> Result<Direct3D11CaptureFramePool, String> {
    let statics: IDirect3D11CaptureFramePoolStatics2 =
        windows::core::factory::<Direct3D11CaptureFramePool, IDirect3D11CaptureFramePoolStatics2>()
            .map_err(err("frame pool statics"))?;
    let mut pool: Option<Direct3D11CaptureFramePool> = None;
    // SAFETY: valid statics interface, device pointer, and out pointer to an Option.
    unsafe {
        (Interface::vtable(&statics).CreateFreeThreaded)(
            Interface::as_raw(&statics),
            Interface::as_raw(device),
            format,
            buffers,
            size,
            &mut pool as *mut _ as *mut _,
        )
    }
    .ok()
    .map_err(err("frame pool"))?;
    pool.ok_or_else(|| "capture: no frame pool".into())
}

struct D3d {
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    winrt: IDirect3DDevice,
}

impl D3d {
    fn create(driver: D3D_DRIVER_TYPE) -> Result<D3d, String> {
        let mut device: Option<ID3D11Device> = None;
        let mut context: Option<ID3D11DeviceContext> = None;
        // SAFETY: out pointers are valid for the call.
        unsafe {
            D3D11CreateDevice(
                None,
                driver,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut context),
            )
        }
        .map_err(format_winrt_err)?;
        let device = device.ok_or("no D3D11 device")?;
        let context = context.ok_or("no D3D11 context")?;
        // The frame pools are free-threaded: Windows uses this device from its
        // capture thread while ours copies and maps on the immediate context.
        // The immediate context is not thread-safe on its own.
        let guard: ID3D11Multithread = context.cast().map_err(err("D3D11 multithread"))?;
        // SAFETY: a valid context; the call only sets a flag.
        let _ = unsafe { guard.SetMultithreadProtected(true) };
        let dxgi: IDXGIDevice = device.cast().map_err(err("DXGI device"))?;
        // SAFETY: a valid DXGI device.
        let winrt: IDirect3DDevice = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&dxgi) }
            .and_then(|i| i.cast())
            .map_err(err("WinRT device"))?;
        Ok(D3d { device, context, winrt })
    }

    fn new() -> Result<(D3d, frame::D3dAdapter), String> {
        frame::try_with_warp(
            || Self::create(D3D_DRIVER_TYPE_HARDWARE),
            || Self::create(D3D_DRIVER_TYPE_WARP),
        )
    }

    fn read(&self, texture: &ID3D11Texture2D, size: SizeInt32) -> Result<Bgra, String> {
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        // SAFETY: valid out pointer; the staging texture is created, copied,
        // mapped and unmapped on this thread, and read only while mapped.
        unsafe {
            texture.GetDesc(&mut desc);
            desc.Usage = D3D11_USAGE_STAGING;
            desc.BindFlags = 0;
            desc.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
            desc.MiscFlags = 0;
            let mut staging: Option<ID3D11Texture2D> = None;
            self.device
                .CreateTexture2D(&desc, None, Some(&mut staging))
                .map_err(err("staging texture"))?;
            let staging = staging.ok_or("capture: no staging texture")?;
            self.context.CopyResource(&staging, texture);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            self.context
                .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                .map_err(err("map"))?;
            let w = (size.Width.max(1) as u32).min(desc.Width);
            let h = (size.Height.max(1) as u32).min(desc.Height);
            let pitch = mapped.RowPitch as usize;
            let row = w as usize * 4;
            // D3D11 guarantees `pitch` bytes per row except the last, which
            // may end right after its pixels: never claim more than that.
            let img = if mapped.pData.is_null() || h == 0 || row == 0 || pitch < row {
                Err("capture: short texture readback".into())
            } else {
                let len = pitch * (h as usize - 1) + row;
                let bytes = std::slice::from_raw_parts(mapped.pData as *const u8, len);
                Bgra::from_rows(w, h, pitch, bytes)
            };
            self.context.Unmap(&staging, 0);
            img
        }
    }
}

fn wgc_frame_instant(system_relative_100ns: i64) -> Instant {
    let now = Instant::now();
    let (mut qpc_now, mut qpc_freq) = (0i64, 0i64);
    // SAFETY: valid out pointers for QPC reads.
    let ok =
        unsafe { QueryPerformanceCounter(&mut qpc_now).is_ok() && QueryPerformanceFrequency(&mut qpc_freq).is_ok() };
    if ok {
        frame::qpc_time_to_instant(now, qpc_now, qpc_freq, system_relative_100ns).unwrap_or(now)
    } else {
        now
    }
}

/// One open capture: an item (monitor or window), its frame pool and session,
/// and the last frame plus its acquisition instant (Windows only sends a frame
/// when something changed; reusing the last frame preserves its earlier
/// acquisition time, #23).
struct Stream {
    item: GraphicsCaptureItem,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    size: SizeInt32,
    last: Option<(Bgra, Instant)>,
}

impl Stream {
    fn open(d3d: &D3d, item: GraphicsCaptureItem) -> Result<Stream, String> {
        let size = item.Size().map_err(err("item size"))?;
        let pool = create_free_threaded(&d3d.winrt, FORMAT, 2, size)?;
        let session = pool.CreateCaptureSession(&item).map_err(err("session"))?;
        session.StartCapture().map_err(err("start"))?;
        Ok(Stream {
            item,
            pool,
            session,
            size,
            last: None,
        })
    }

    /// Replace the pool and capture session at `size`, starting the new
    /// session before closing the old one so Windows keeps its capture border
    /// continuous and immediately delivers a fresh full-sized frame even if
    /// the resized window is now static (#20).
    fn reopen(&mut self, d3d: &D3d, size: SizeInt32) -> Result<(), String> {
        let pool = create_free_threaded(&d3d.winrt, FORMAT, 2, size)?;
        let session = pool.CreateCaptureSession(&self.item).map_err(err("session"))?;
        session.StartCapture().map_err(err("start"))?;
        let old_session = std::mem::replace(&mut self.session, session);
        let old_pool = std::mem::replace(&mut self.pool, pool);
        let _ = old_session.Close();
        let _ = old_pool.Close();
        self.size = size;
        Ok(())
    }

    /// The newest frame and its acquisition instant: drain what Windows queued,
    /// keep the last, read it back. Waits for the first frame; later, an
    /// unchanged screen reuses the previous frame and its original earlier
    /// timestamp (#23). When the captured window grows past the current frame
    /// pool, drops the clipped frame, reopens the pool/session at the new
    /// dimensions, and waits for an unclipped frame (#20).
    fn latest(&mut self, d3d: &D3d) -> Result<(&Bgra, Instant), String> {
        let mut waiting = self.last.is_none();
        let mut deadline = Instant::now() + if waiting { FIRST_FRAME_WAIT } else { Duration::ZERO };
        let mut resize_deadline: Option<Instant> = None;
        loop {
            let mut newest = None;
            while let Ok(f) = self.pool.TryGetNextFrame() {
                if let Some(old) = newest.replace(f) {
                    let _ = old.Close();
                }
            }
            if let Some(f) = newest {
                let content = f.ContentSize().map_err(err("content size"))?;
                if !frame::has_pixels(content.Width, content.Height) {
                    // A minimized or mid-resize window sends an empty frame:
                    // skip it (Recreate would fail with E_INVALIDARG) and keep
                    // the last frame, as for an unchanged screen.
                    let _ = f.Close();
                } else {
                    match frame::pool_resize([self.size.Width, self.size.Height], [content.Width, content.Height]) {
                        frame::PoolResize::Grew => {
                            // The frame's texture was allocated at the smaller
                            // pool size and clips the grown area. Drop it,
                            // reopen at the new size so DWM sends a fresh
                            // unclipped frame even on a static window, and wait.
                            let _ = f.Close();
                            self.reopen(d3d, content)?;
                            waiting = true;
                            let limit = *resize_deadline.get_or_insert_with(|| Instant::now() + FIRST_FRAME_WAIT);
                            if limit > deadline {
                                deadline = limit;
                            }
                        }
                        resize => {
                            let acquired = f
                                .SystemRelativeTime()
                                .map(|t| wgc_frame_instant(t.Duration))
                                .unwrap_or_else(|_| Instant::now());
                            let surface = f.Surface().map_err(err("surface"))?;
                            let access: IDirect3DDxgiInterfaceAccess = surface.cast().map_err(err("surface access"))?;
                            // SAFETY: the surface wraps a D3D11 texture on our device.
                            let texture: ID3D11Texture2D = unsafe { access.GetInterface() }.map_err(err("texture"))?;
                            let img = d3d.read(&texture, content);
                            let _ = f.Close();
                            if resize == frame::PoolResize::Shrank {
                                // The frame fits in the current buffer; shrink
                                // the pool for subsequent frames.
                                self.pool
                                    .Recreate(&d3d.winrt, FORMAT, 2, content)
                                    .map_err(err("recreate"))?;
                                self.size = content;
                            }
                            self.last = Some((img?, acquired));
                            waiting = false;
                        }
                    }
                }
            }
            if (!waiting && self.last.is_some()) || Instant::now() >= deadline {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        self.last
            .as_ref()
            .map(|(img, ts)| (img, *ts))
            .ok_or_else(|| "capture: Windows.Graphics.Capture sent no frame".into())
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        let _ = self.session.Close();
        let _ = self.pool.Close();
    }
}

type MonitorEntry = (isize, [i32; 4]);

struct MonitorEnum {
    found: Vec<(isize, bool, RECT)>,
    incomplete: bool,
}

unsafe extern "system" fn collect_monitor(m: HMONITOR, _: HDC, _: *mut RECT, lparam: LPARAM) -> BOOL {
    // SAFETY: lparam is the &mut MonitorEnum passed below.
    let state = unsafe { &mut *(lparam.0 as *mut MonitorEnum) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: valid monitor handle from the enumeration and a sized struct.
    if unsafe { GetMonitorInfoW(m, &mut info) }.as_bool() {
        state
            .found
            .push((m.0 as isize, info.dwFlags & MONITORINFOF_PRIMARY != 0, info.rcMonitor));
        BOOL(1)
    } else {
        // Reject incomplete enumerations instead of silently shifting monitor slots (#25).
        state.incomplete = true;
        BOOL(0)
    }
}

/// Complete monitor enumeration (primary first, then left-to-right / top-to-bottom).
/// Returns `None` if `EnumDisplayMonitors` failed, any `GetMonitorInfoW` failed,
/// or zero monitors were returned (#25).
pub(super) fn monitors_checked() -> Option<Vec<(isize, [i32; 4])>> {
    let mut state = MonitorEnum {
        found: Vec::new(),
        incomplete: false,
    };
    // SAFETY: the callback only mutates `state`, which outlives the call.
    let ok = unsafe { EnumDisplayMonitors(None, None, Some(collect_monitor), LPARAM(&mut state as *mut _ as isize)) }
        .as_bool();
    if !ok || state.incomplete || state.found.is_empty() {
        return None;
    }
    state.found.sort_by_key(|(_, primary, r)| (!primary, r.left, r.top));
    Some(
        state
            .found
            .into_iter()
            .map(|(handle, _, r)| (handle, [r.left, r.top, r.right, r.bottom]))
            .collect(),
    )
}

fn display_infos(monitors: &[(isize, [i32; 4])]) -> Vec<DisplayInfo> {
    // Per-monitor DPI aware: points are physical pixels on Windows.
    monitors
        .iter()
        .enumerate()
        .map(|(i, (_, rect))| DisplayInfo {
            id: i as u32 + 1,
            width_pt: (rect[2] - rect[0]) as f64,
            height_pt: (rect[3] - rect[1]) as f64,
            scale: 1.0,
            origin: [rect[0] as f64, rect[1] as f64],
        })
        .collect()
}

pub struct WinCapture {
    d3d: D3d,
    jpeg: Jpeg,
    layout: winlist::MonitorLayout,
    /// Open streams: monitors keyed by -(display id), windows by HWND.
    streams: HashMap<isize, Stream>,
    /// Private mode: the bound app instance. None: full screen only.
    target: Option<TargetBinding>,
}

/// Enumerate connected displays locally without starting capture (#26).
pub fn list_displays() -> Result<Vec<DisplayInfo>, String> {
    let monitors = monitors_checked().ok_or("capture: no monitor")?;
    Ok(display_infos(&monitors))
}

/// Verify session, Windows privacy consent, WGC support, displays, D3D11
/// (hardware or WARP), and WIC JPEG locally without capturing any frame (#21).
pub fn check_capture() -> Result<String, String> {
    pin_capture_dll()?;
    let session = read_session_id();
    let consent = read_privacy_consent();
    let supported = is_supported();
    if let Some(why) = frame::capture_preflight(session, consent, supported) {
        return Err(why);
    }
    let monitors = monitors_checked().ok_or("capture: no monitor")?;
    let (_d3d, adapter) = D3d::new()?;
    let _jpeg = Jpeg::new()?;
    let n = monitors.len();
    let s = if n == 1 { "" } else { "s" };
    let session_str = session.map_or_else(|| "unknown".into(), |id| id.to_string());
    Ok(format!(
        "capture ok: Windows.Graphics.Capture supported (session {session_str}, D3D11 {}, {n} display{s})",
        adapter.label()
    ))
}

impl WinCapture {
    pub fn new(target: Option<TargetBinding>) -> Result<WinCapture, String> {
        Self::new_with_display(target, None)
    }

    pub fn new_with_display(target: Option<TargetBinding>, display: Option<u32>) -> Result<WinCapture, String> {
        pin_capture_dll()?;
        let session = read_session_id();
        let consent = read_privacy_consent();
        let supported = is_supported();
        if let Some(why) = frame::capture_preflight(session, consent, supported) {
            return Err(why);
        }
        let monitors = monitors_checked().ok_or("capture: no monitor")?;
        let mut layout = winlist::MonitorLayout::new(monitors);
        // Pin Private mode to its startup monitor HMONITOR (#25), or pin an
        // explicitly chosen full-screen --display N to its HMONITOR (#26).
        if let Some(binding) = target {
            let infos = display_infos(layout.monitors());
            let pin_id = match infos.as_slice() {
                [only] => Some(only.id),
                more => {
                    let windows: Vec<WindowInfo> = probe::windows().into_iter().map(|(_, w)| w).collect();
                    freefall_client_core::privacy::private_display(binding, more, &windows)
                }
            };
            if let Some(id) = pin_id {
                layout.pin_display(id);
            }
        } else if let Some(id) = display {
            crate::validate_display_index(id, layout.monitors().len())?;
            layout.pin_display(id);
        }
        let (d3d, _adapter) = D3d::new()?;
        Ok(WinCapture {
            d3d,
            jpeg: Jpeg::new()?,
            layout,
            streams: HashMap::new(),
            target,
        })
    }

    fn interop() -> Result<IGraphicsCaptureItemInterop, String> {
        windows::core::factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>().map_err(err("interop"))
    }

    /// Re-enumerate monitors once at the top of each capture cycle (#748, #25).
    /// Failed/incomplete enumerations clear live layout rather than reusing
    /// stale startup bounds, and invalidated monitor streams are dropped.
    fn refresh_layout(&mut self) {
        let fresh = monitors_checked().unwrap_or_default();
        for key in self.layout.update(fresh) {
            self.streams.remove(&key);
        }
    }

    fn monitor_stream(&mut self, display: u32) -> Result<(&Bgra, Instant, MonitorEntry), String> {
        // Use the single planned snapshot from the top of this capture cycle (no mid-grab refresh, #25).
        let (handle, rect) = self.layout.resolve(display).ok_or("capture: unknown display")?;
        let key = -(display as isize);
        if !self.streams.contains_key(&key) {
            // SAFETY: a monitor handle from EnumDisplayMonitors.
            let item: GraphicsCaptureItem = unsafe { Self::interop()?.CreateForMonitor(HMONITOR(handle as *mut _)) }
                .map_err(err("monitor item"))?;
            self.streams.insert(key, Stream::open(&self.d3d, item)?);
        }
        let d3d = &self.d3d;
        let (img, acquired) = self.streams.get_mut(&key).unwrap().latest(d3d)?;
        Ok((img, acquired, (handle, rect)))
    }

    fn window_image(&mut self, hwnd: isize) -> Result<(&Bgra, Instant), String> {
        if !self.streams.contains_key(&hwnd) {
            // SAFETY: a top-level window handle of the bound target, checked by the caller.
            let item: GraphicsCaptureItem =
                unsafe { Self::interop()?.CreateForWindow(probe::hwnd(hwnd)) }.map_err(err("window item"))?;
            self.streams.insert(hwnd, Stream::open(&self.d3d, item)?);
        }
        let d3d = &self.d3d;
        self.streams.get_mut(&hwnd).unwrap().latest(d3d)
    }

    fn encode(&self, img: Bgra, owner: Option<TargetBinding>, captured_at: Option<Instant>) -> Result<Frame, String> {
        let img = frame::fit(img, frame::MAX_EDGE);
        Ok(Frame {
            jpeg: self.jpeg.encode(&img)?,
            width: img.width,
            height: img.height,
            owner,
            captured_at,
        })
    }
}

fn intersect(a: [f64; 4], b: [f64; 4]) -> Option<[f64; 4]> {
    let x1 = a[0].max(b[0]);
    let y1 = a[1].max(b[1]);
    let x2 = (a[0] + a[2]).min(b[0] + b[2]);
    let y2 = (a[1] + a[3]).min(b[1] + b[3]);
    (x2 > x1 && y2 > y1).then_some([x1, y1, x2 - x1, y2 - y1])
}

impl Capture for WinCapture {
    fn refresh(&mut self) {
        self.refresh_layout();
    }

    fn displays(&self) -> Vec<DisplayInfo> {
        display_infos(self.layout.monitors())
    }

    fn display_bounds(&self, display: u32) -> Option<[f64; 4]> {
        // Layout is refreshed by the session (refresh()) before this read
        // each capture cycle; pinned displays resolve by HMONITOR (#25).
        let (_, rect) = self.layout.resolve(display)?;
        Some([
            rect[0] as f64,
            rect[1] as f64,
            (rect[2] - rect[0]) as f64,
            (rect[3] - rect[1]) as f64,
        ])
    }

    fn windows(&self) -> Vec<WindowInfo> {
        probe::windows().into_iter().map(|(_, w)| w).collect()
    }

    fn grab(&mut self, display: u32, plan: &CapturePlan) -> Result<Frame, String> {
        let Some(keep) = &plan.keep else {
            // Full screen: the monitor from the cycle's planned snapshot, cropped to plan.region.
            let (img, acquired, expected) = self.monitor_stream(display)?;
            let img = frame::crop(img, [expected.1[0] as f64, expected.1[1] as f64], plan.region)?;
            // Discard the frame if the monitor handle or bounds changed mid-grab (#25).
            let live = monitors_checked().unwrap_or_default();
            if !self.layout.matches_live(display, expected, &live) {
                return Err("capture: display layout changed during grab".into());
            }
            return self.encode(img, None, Some(acquired));
        };
        // Private mode: only the bound instance's own windows, each from its
        // own capture item. Anything missing fails closed.
        let target = self.target.ok_or("capture: Private mode without a bound target")?;
        let expected = self.layout.resolve(display).ok_or("capture: unknown display")?;
        let windows = probe::windows();
        let order = winlist::paint_order(&windows, target);
        let mut wanted: Vec<(isize, [f64; 4], [f64; 4])> = Vec::new();
        for (hwnd, rect) in order {
            // The app the window belongs to (a Store app frame: the app, not the frame host).
            let (pid, _) = probe::owner_of(probe::hwnd(hwnd));
            if pid != target.pid || probe::start_time(pid) != Some(target.start_time) {
                return Err("capture: a window changed owner".into());
            }
            for k in keep {
                if let Some(part) = intersect(rect, *k) {
                    wanted.push((hwnd, rect, part));
                }
            }
        }
        if wanted.is_empty() {
            return Err("capture: no window of the target app on screen".into());
        }
        // Close streams of windows that are gone; the monitor streams stay.
        let live: Vec<isize> = wanted.iter().map(|(h, _, _)| *h).collect();
        self.streams.retain(|k, _| *k < 0 || live.contains(k));
        let mut images: Vec<(Bgra, Instant, [f64; 4], [f64; 4])> = Vec::new();
        for (hwnd, rect, part) in wanted {
            let (img, acquired) = self.window_image(hwnd)?;
            let img = img.clone();
            // Checked again after the read: a Store frame can be handed to
            // another app between the check above and the capture. Its pixels
            // are dropped, never composited.
            let (pid, _) = probe::owner_of(probe::hwnd(hwnd));
            if pid != target.pid || probe::start_time(pid) != Some(target.start_time) {
                self.streams.remove(&hwnd);
                continue;
            }
            images.push((img, acquired, rect, part));
        }
        if images.is_empty() {
            return Err("capture: no window of the target app on screen".into());
        }
        // Discard the frame if the pinned monitor handle or bounds changed mid-grab (#25).
        let live_monitors = monitors_checked().unwrap_or_default();
        if !self.layout.matches_live(display, expected, &live_monitors) {
            return Err("capture: display layout changed during grab".into());
        }
        let oldest = frame::oldest_timestamp(images.iter().map(|(_, ts, _, _)| *ts));
        let layers: Vec<Layer> = images
            .iter()
            .map(|(image, _, rect, part)| Layer {
                image,
                origin: [rect[0], rect[1]],
                keep: *part,
            })
            .collect();
        let img = frame::composite(plan.region, &layers);
        self.encode(img, Some(target), oldest)
    }
}

/// Opt-in full-screen GDI fallback capture (`--capture gdi`) for display
/// drivers that cannot run Windows.Graphics.Capture (#22). Never allowed in
/// Private mode, Session 0, or when Windows privacy consent denies capture.
pub struct GdiCapture {
    jpeg: Jpeg,
    layout: winlist::MonitorLayout,
}

struct ScreenDc(HDC);
impl Drop for ScreenDc {
    fn drop(&mut self) {
        // SAFETY: DC came from GetDC(None).
        unsafe {
            let _ = ReleaseDC(None, self.0);
        }
    }
}

struct MemDc(HDC);
impl Drop for MemDc {
    fn drop(&mut self) {
        // SAFETY: DC came from CreateCompatibleDC.
        unsafe {
            let _ = DeleteDC(self.0);
        }
    }
}

struct Bitmap(HBITMAP);
impl Drop for Bitmap {
    fn drop(&mut self) {
        // SAFETY: bitmap came from CreateCompatibleBitmap and is deselected before drop.
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.0.0));
        }
    }
}

struct SelectedObj {
    dc: HDC,
    prev: HGDIOBJ,
}
impl Drop for SelectedObj {
    fn drop(&mut self) {
        // SAFETY: restores the previous GDI object before bitmap and memory DC drop.
        unsafe {
            let _ = SelectObject(self.dc, self.prev);
        }
    }
}

fn gdi_grab_rect(rect: [i32; 4]) -> Result<Bgra, String> {
    let w = rect[2] - rect[0];
    let h = rect[3] - rect[1];
    if w <= 0 || h <= 0 {
        return Err("capture: empty monitor bounds".into());
    }
    // SAFETY: every GDI handle is validated non-null and released via RAII guards
    // in reverse order (SelectedObj -> Bitmap -> MemDc -> ScreenDc).
    unsafe {
        let raw_screen = GetDC(None);
        if raw_screen.is_invalid() {
            return Err("capture: GDI GetDC failed".into());
        }
        let screen = ScreenDc(raw_screen);
        let raw_mem = CreateCompatibleDC(Some(screen.0));
        if raw_mem.is_invalid() {
            return Err("capture: GDI CreateCompatibleDC failed".into());
        }
        let mem = MemDc(raw_mem);
        let raw_bmp = CreateCompatibleBitmap(screen.0, w, h);
        if raw_bmp.is_invalid() {
            return Err("capture: GDI CreateCompatibleBitmap failed".into());
        }
        let bmp = Bitmap(raw_bmp);
        let prev = SelectObject(mem.0, HGDIOBJ(bmp.0.0));
        if prev.is_invalid() {
            return Err("capture: GDI SelectObject failed".into());
        }
        let _selected = SelectedObj { dc: mem.0, prev };
        BitBlt(
            mem.0,
            0,
            0,
            w,
            h,
            Some(screen.0),
            rect[0],
            rect[1],
            SRCCOPY | CAPTUREBLT,
        )
        .map_err(err("GDI BitBlt"))?;

        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h, // top-down DIB
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut buf = vec![0u8; w as usize * h as usize * 4];
        let lines = GetDIBits(
            mem.0,
            bmp.0,
            0,
            h as u32,
            Some(buf.as_mut_ptr().cast()),
            &mut bmi,
            DIB_RGB_COLORS,
        );
        if lines == 0 {
            return Err("capture: GDI GetDIBits failed".into());
        }
        Bgra::from_gdi_bgra(w as u32, h as u32, buf)
    }
}

impl GdiCapture {
    pub fn new(target: Option<TargetBinding>) -> Result<GdiCapture, String> {
        Self::new_with_display(target, None)
    }

    pub fn new_with_display(target: Option<TargetBinding>, display: Option<u32>) -> Result<GdiCapture, String> {
        let session = read_session_id();
        let consent = read_privacy_consent();
        if let Some(why) = frame::gdi_capture_unavailable(session, consent, target.is_some()) {
            return Err(why);
        }
        let monitors = monitors_checked().ok_or("capture: no monitor")?;
        let mut layout = winlist::MonitorLayout::new(monitors);
        if let Some(id) = display {
            crate::validate_display_index(id, layout.monitors().len())?;
            layout.pin_display(id);
        }
        Ok(GdiCapture {
            jpeg: Jpeg::new()?,
            layout,
        })
    }

    fn refresh_layout(&mut self) {
        let fresh = monitors_checked().unwrap_or_default();
        self.layout.update(fresh);
    }
}

impl Capture for GdiCapture {
    fn refresh(&mut self) {
        self.refresh_layout();
    }

    fn displays(&self) -> Vec<DisplayInfo> {
        display_infos(self.layout.monitors())
    }

    fn display_bounds(&self, display: u32) -> Option<[f64; 4]> {
        let (_, rect) = self.layout.resolve(display)?;
        Some([
            rect[0] as f64,
            rect[1] as f64,
            (rect[2] - rect[0]) as f64,
            (rect[3] - rect[1]) as f64,
        ])
    }

    fn windows(&self) -> Vec<WindowInfo> {
        probe::windows().into_iter().map(|(_, w)| w).collect()
    }

    fn grab(&mut self, display: u32, plan: &CapturePlan) -> Result<Frame, String> {
        if plan.keep.is_some() {
            return Err(
                "capture: GDI fallback only supports full-screen capture; Private mode requires \
                 per-window Windows.Graphics.Capture"
                    .into(),
            );
        }
        // Use the single planned snapshot from the top of this capture cycle (no mid-grab refresh, #25).
        let expected = self.layout.resolve(display).ok_or("capture: unknown display")?;
        let captured_at = Instant::now();
        let raw = gdi_grab_rect(expected.1)?;
        let live = monitors_checked().unwrap_or_default();
        if !self.layout.matches_live(display, expected, &live) {
            return Err("capture: display layout changed during grab".into());
        }
        let cropped = frame::crop(&raw, [expected.1[0] as f64, expected.1[1] as f64], plan.region)?;
        let fitted = frame::fit(cropped, frame::MAX_EDGE);
        Ok(Frame {
            jpeg: self.jpeg.encode(&fitted)?,
            width: fitted.width,
            height: fitted.height,
            owner: None,
            captured_at: Some(captured_at),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warp_d3d11_device_initializes_on_windows() {
        crate::win::init().unwrap();
        let d3d = D3d::create(D3D_DRIVER_TYPE_WARP).expect("WARP D3D11 device");
        drop(d3d);
    }
}
