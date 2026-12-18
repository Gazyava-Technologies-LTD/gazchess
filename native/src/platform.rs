//! Windows-specific window management. All screen coordinates here are physical pixels.
use gazchess_i18n::tr_format;
use gpui::{Pixels, Size, Window, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::hash::{DefaultHasher, Hash, Hasher};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, FILETIME, GetLastError, HANDLE, HWND, LPARAM,
            LRESULT, POINT, RECT, WPARAM,
        },
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{
                ClientToScreen, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
                MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromRect,
                MonitorFromWindow,
            },
        },
        System::Threading::{
            CreateMutexW, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, w},
};

pub struct Instance(HANDLE);
pub(crate) const SHOW_FROM_SECOND_INSTANCE: u32 = WM_APP + 0x255;

#[derive(Debug, PartialEq, Eq)]
enum WakeWindow {
    Tray,
    Minimized,
    Visible,
}

fn wake_window(visible: bool, minimized: bool) -> WakeWindow {
    if !visible {
        WakeWindow::Tray
    } else if minimized {
        WakeWindow::Minimized
    } else {
        WakeWindow::Visible
    }
}

impl Instance {
    pub fn acquire() -> Option<Self> {
        unsafe {
            let handle = CreateMutexW(None, false, w!("Local\\GazChess-GPUI")).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                for _ in 0..30 {
                    if let Ok(hwnd) = FindWindowW(None, w!("GazChess")) {
                        match wake_window(IsWindowVisible(hwnd).as_bool(), IsIconic(hwnd).as_bool())
                        {
                            WakeWindow::Tray => {
                                let mut pid = 0;
                                GetWindowThreadProcessId(hwnd, Some(&mut pid));
                                if pid != 0 {
                                    let _ = AllowSetForegroundWindow(pid);
                                }
                                let _ = PostMessageW(
                                    Some(hwnd),
                                    SHOW_FROM_SECOND_INSTANCE,
                                    WPARAM(0),
                                    LPARAM(0),
                                );
                            }
                            wake => {
                                if wake == WakeWindow::Minimized {
                                    let _ = ShowWindow(hwnd, SW_RESTORE);
                                }
                                let _ = SetForegroundWindow(hwnd);
                            }
                        }
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                None
            } else {
                Some(Self(handle))
            }
        }
    }
}

#[cfg(test)]
mod instance_tests {
    use super::*;

    #[test]
    fn hidden_main_window_wakes_through_the_tray() {
        assert_eq!(wake_window(false, false), WakeWindow::Tray);
        assert_eq!(wake_window(false, true), WakeWindow::Tray);
        assert_eq!(wake_window(true, true), WakeWindow::Minimized);
        assert_eq!(wake_window(true, false), WakeWindow::Visible);
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub fn handle(window: &Window) -> HWND {
    let RawWindowHandle::Win32(win) = HasWindowHandle::window_handle(window).unwrap().as_raw()
    else {
        unreachable!()
    };
    HWND(win.hwnd.get() as _)
}

pub fn pin(window: &Window, enabled: bool) {
    unsafe {
        let order = if enabled {
            HWND_TOPMOST
        } else {
            HWND_NOTOPMOST
        };
        let _ = SetWindowPos(
            handle(window),
            Some(order),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

pub fn topmost(window: &Window, area: Option<RECT>) {
    let fullscreen = area.is_some();
    let flags = if area.is_none() {
        SWP_NOMOVE | SWP_NOSIZE
    } else {
        SWP_SHOWWINDOW
    };
    let area = area.unwrap_or_default();
    unsafe {
        let _ = SetWindowPos(
            handle(window),
            Some(HWND_TOPMOST),
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            flags,
        );
        if fullscreen {
            // GPUI hides the caption, but Windows can still reserve an invisible
            // resize border. Align the actual image with the monitor pixel grid.
            let hwnd = handle(window);
            let (mut client, mut outer, mut origin) =
                (RECT::default(), RECT::default(), POINT::default());
            if GetClientRect(hwnd, &mut client).is_ok()
                && GetWindowRect(hwnd, &mut outer).is_ok()
                && ClientToScreen(hwnd, &mut origin).as_bool()
            {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    area.left + outer.left - origin.x,
                    area.top + outer.top - origin.y,
                    area.right - area.left + (outer.right - outer.left) - client.right,
                    area.bottom - area.top + (outer.bottom - outer.top) - client.bottom,
                    SWP_SHOWWINDOW,
                );
            }
        }
    }
}

fn work_area(rect: &RECT) -> Option<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let monitor = MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut info)
            .as_bool()
            .then_some(info.rcWork)
    }
}

/// GPUI hides the caption, but Windows still reserves invisible left, right
/// and bottom borders. WM_MOVING and WM_GETMINMAXINFO use the outer rectangle.
fn frame_insets(hwnd: HWND) -> RECT {
    let (mut client, mut outer, mut origin) = (RECT::default(), RECT::default(), POINT::default());
    unsafe {
        if GetWindowRect(hwnd, &mut outer).is_err()
            || GetClientRect(hwnd, &mut client).is_err()
            || !ClientToScreen(hwnd, &mut origin).as_bool()
        {
            return RECT::default();
        }
    }
    RECT {
        left: origin.x - outer.left,
        top: origin.y - outer.top,
        right: outer.right - origin.x - client.right,
        bottom: outer.bottom - origin.y - client.bottom,
    }
}

fn align(rect: &mut RECT, frame: RECT, work: RECT, distance: i32, clamp: bool) {
    use crate::sizing::snap_axis;
    let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
    rect.left = snap_axis(
        rect.left,
        width,
        work.left - frame.left,
        work.right + frame.right,
        distance,
        clamp,
    );
    rect.top = snap_axis(
        rect.top,
        height,
        work.top - frame.top,
        work.bottom + frame.bottom,
        distance,
        clamp,
    );
    rect.right = rect.left + width;
    rect.bottom = rect.top + height;
}

thread_local! {
    static MOVING: std::cell::Cell<usize> = const {std::cell::Cell::new(0)};
}

const RESIZABLE: usize = 1 << 40;
const SUBCLASS: usize = 0x47435A;

// The subclass is installed on our UI thread only. dwRefData is an immutable
// packed value, not a pointer into GPUI state. Native sizing can re-enter it.
unsafe extern "system" fn sizing_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    policy: usize,
) -> LRESULT {
    let enabled = policy & RESIZABLE != 0;
    let snap = (policy >> 32) as u8;
    unsafe {
        match message {
            WM_ENTERSIZEMOVE => MOVING.set(hwnd.0 as usize),
            WM_EXITSIZEMOVE => MOVING.set(0),
            WM_NCDESTROY => {
                if MOVING.get() == hwnd.0 as usize {
                    MOVING.set(0);
                }
                let _ = RemoveWindowSubclass(hwnd, Some(sizing_proc), id);
            }
            WM_GETMINMAXINFO if lp.0 != 0 && enabled => {
                let result = DefSubclassProc(hwnd, message, wp, lp);
                let info = &mut *(lp.0 as *mut MINMAXINFO);
                let frame = frame_insets(hwnd);
                info.ptMinTrackSize.x = i32::from(policy as u16) + frame.left + frame.right;
                info.ptMinTrackSize.y = i32::from((policy >> 16) as u16) + frame.top + frame.bottom;
                return result;
            }
            WM_MOVING if snap > 0 && lp.0 != 0 => {
                let rect = &mut *(lp.0 as *mut RECT);
                if let Some(work) = work_area(rect) {
                    let dpi = GetDpiForWindow(hwnd);
                    align(
                        rect,
                        frame_insets(hwnd),
                        work,
                        (i32::from(snap) * dpi as i32 + 48) / 96,
                        false,
                    );
                    return LRESULT(1);
                }
            }
            WM_NCHITTEST if enabled && !IsZoomed(hwnd).as_bool() => {
                let mut rect = RECT::default();
                if GetWindowRect(hwnd, &mut rect).is_ok() {
                    let frame = frame_insets(hwnd);
                    rect.left += frame.left;
                    rect.top += frame.top;
                    rect.right -= frame.right;
                    rect.bottom -= frame.bottom;
                    let x = i32::from(lp.0 as i16);
                    let y = i32::from((lp.0 >> 16) as i16);
                    if let Some(hit) = resize_hit(rect, x, y, GetDpiForWindow(hwnd)) {
                        return LRESULT(hit as isize);
                    }
                }
            }
            WM_SYSCOMMAND
                if !enabled && matches!((wp.0 & 0xfff0) as u32, SC_SIZE | SC_MAXIMIZE) =>
            {
                return LRESULT(0);
            }
            _ => {}
        }
        DefSubclassProc(hwnd, message, wp, lp)
    }
}

fn resize_hit(r: RECT, x: i32, y: i32, dpi: u32) -> Option<u32> {
    if !(r.left..r.right).contains(&x) || !(r.top..r.bottom).contains(&y) {
        return None;
    }
    let band = (dpi.max(96) as i32 + 12) / 24;
    let (l, r, t, b) = (x - r.left, r.right - 1 - x, y - r.top, r.bottom - 1 - y);
    if l.min(r).min(t).min(b) >= band {
        return None;
    }
    let corner = 2 * band;
    Some(match (l < corner, r < corner, t < corner, b < corner) {
        (true, _, true, _) => HTTOPLEFT,
        (true, _, _, true) => HTBOTTOMLEFT,
        (_, true, true, _) => HTTOPRIGHT,
        (_, true, _, true) => HTBOTTOMRIGHT,
        (true, _, _, _) => HTLEFT,
        (_, true, _, _) => HTRIGHT,
        (_, _, true, _) => HTTOP,
        _ => HTBOTTOM,
    })
}

pub(crate) fn limits(window: &Window, min: Size<Pixels>, fixed: Option<Size<Pixels>>, snap: u8) {
    let hwnd = handle(window);
    let physical = |v: Pixels| (f32::from(v) * window.scale_factor()).ceil() as u16 as usize;
    let mut policy = physical(min.width) | (physical(min.height) << 16) | (usize::from(snap) << 32);
    if fixed.is_none() {
        policy |= RESIZABLE;
    }
    unsafe {
        if !SetWindowSubclass(hwnd, Some(sizing_proc), SUBCLASS, policy).as_bool() {
            return;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        let border = WS_THICKFRAME.0 as isize;
        let next = if fixed.is_none() {
            style | border
        } else {
            style & !border
        };
        if next != style {
            SetWindowLongPtrW(hwnd, GWL_STYLE, next);
            let _ = SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE | SWP_NOZORDER | SWP_FRAMECHANGED,
            );
        }
    }
}

pub(crate) fn settle(window: &Window, distance: u8) -> Option<Size<Pixels>> {
    place(window, distance, None)
}

pub(crate) fn client_origin(window: &Window) -> gpui::Point<Pixels> {
    let mut origin = POINT::default();
    if unsafe { ClientToScreen(handle(window), &mut origin) }.as_bool() {
        let scale = window.scale_factor();
        gpui::point(px(origin.x as f32 / scale), px(origin.y as f32 / scale))
    } else {
        window.bounds().origin
    }
}

/// GPUI passes the saved point to SetWindowPlacement in workspace coordinates.
/// WM_MOVE reports the client origin in screen coordinates. Reapply that point
/// to the actual frame once, otherwise a top/left taskbar shifts every restart.
pub(crate) fn restore_client(window: &Window, origin: (i32, i32)) {
    place(window, 0, Some(origin));
}

fn place(window: &Window, distance: u8, origin: Option<(i32, i32)>) -> Option<Size<Pixels>> {
    let hwnd = handle(window);
    let scale = window.scale_factor();
    unsafe {
        if MOVING.get() == hwnd.0 as usize || IsIconic(hwnd).as_bool() || IsZoomed(hwnd).as_bool() {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(hwnd, &mut r).ok()?;
        let work = work_area(&r)?;
        let before = r;
        let frame = frame_insets(hwnd);
        if let Some((x, y)) = origin {
            let width = r.right - r.left;
            let height = r.bottom - r.top;
            r.left = ((x as f32 * scale).round() as i32).saturating_sub(frame.left);
            r.top = ((y as f32 * scale).round() as i32).saturating_sub(frame.top);
            r.right = r.left.checked_add(width)?;
            r.bottom = r.top.checked_add(height)?;
        }
        align(
            &mut r,
            frame,
            work,
            (f32::from(distance) * scale).round() as i32,
            true,
        );
        if r != before {
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
        Some(size(
            px((work.right - work.left) as f32 / scale),
            px((work.bottom - work.top) as f32 / scale),
        ))
    }
}

pub fn keep_visible(window: &Window) {
    settle(window, 0);
}

#[derive(Clone, Debug)]
pub struct Source {
    pub title: String,
    pub id: String,
    pub monitor: Monitor,
    pub window: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct WindowId {
    pid: u32,
    fingerprint: u64,
    width: usize,
    height: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub id: usize,
    pub number: u32,
    pub bounds: RECT,
    widget: usize,
    window: Option<WindowId>,
    scale: f32,
}

fn monitor_info(handle: HMONITOR) -> Option<Monitor> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    let (mut dpix, mut dpiy) = (96, 96);
    unsafe {
        if !GetMonitorInfoW(handle, &mut info.monitorInfo).as_bool() {
            return None;
        }
        let _ = GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpix, &mut dpiy);
    }
    let number = String::from_utf16_lossy(&info.szDevice)
        .trim_end_matches('\0')
        .trim_start_matches(|c: char| !c.is_ascii_digit())
        .parse()
        .ok()?;
    Some(Monitor {
        id: handle.0 as usize,
        number,
        bounds: info.monitorInfo.rcMonitor,
        widget: 0,
        window: None,
        scale: if dpix == 0 { 1. } else { dpix as f32 / 96. },
    })
}

fn window_info(hwnd: HWND) -> Option<Monitor> {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool()
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
        {
            return None;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of_val(&cloaked) as u32,
        );
        if cloaked != 0 {
            return None;
        }
        let mut bounds = RECT::default();
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut bounds).cast(),
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            GetWindowRect(hwnd, &mut bounds).ok()?;
        }
        if bounds.right <= bounds.left || bounds.bottom <= bounds.top {
            return None;
        }
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut class = [0; 256];
        let count = GetClassNameW(hwnd, &mut class);
        if count <= 0 || thread == 0 || pid == 0 {
            return None;
        }
        // Window titles can change after selection. Use the owning process
        // creation time, thread and class to detect HWND/PID reuse instead.
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut created, mut exit, mut kernel, mut user) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        let times = GetProcessTimes(process, &mut created, &mut exit, &mut kernel, &mut user);
        let _ = CloseHandle(process);
        times.ok()?;
        let mut hash = DefaultHasher::new();
        (
            thread,
            created.dwHighDateTime,
            created.dwLowDateTime,
            &class[..count as usize],
        )
            .hash(&mut hash);
        let mut target = monitor_info(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST))?;
        let dpi = GetDpiForWindow(hwnd);
        if dpi != 0 {
            target.scale = dpi as f32 / 96.;
        }
        target.id = hwnd.0 as usize;
        target.bounds = bounds;
        target.window = Some(WindowId {
            pid,
            fingerprint: hash.finish(),
            width: target.width(),
            height: target.height(),
        });
        Some(target)
    }
}

/// Query metadata only. No GraphicsCaptureItem, capture session or pixels are
/// requested until an explicit preview or session command.
pub fn sources() -> Result<Vec<Source>, String> {
    unsafe extern "system" fn display(
        handle: HMONITOR,
        _: HDC,
        _: *mut RECT,
        param: LPARAM,
    ) -> BOOL {
        // SAFETY: EnumDisplayMonitors invokes this synchronously on the caller.
        let entries = unsafe { &mut *(param.0 as *mut Vec<Source>) };
        if let Some(monitor) = monitor_info(handle) {
            entries.push(Source {
                title: tr_format("capture.screen", &[("number", &monitor.number.to_string())]),
                id: monitor.source_id(),
                monitor,
                window: false,
            });
        }
        BOOL(1)
    }
    unsafe extern "system" fn window(hwnd: HWND, param: LPARAM) -> BOOL {
        // SAFETY: EnumWindows also invokes the callback synchronously.
        let entries = unsafe { &mut *(param.0 as *mut Vec<Source>) };
        let mut text = [0u16; 512];
        let n = unsafe { GetWindowTextW(hwnd, &mut text) };
        if n > 0
            && let Some(monitor) = window_info(hwnd)
        {
            let title = String::from_utf16_lossy(&text[..n as usize]);
            let title = title.trim().replace(char::is_control, " ");
            if !title.is_empty() {
                entries.push(Source {
                    title,
                    id: monitor.source_id(),
                    monitor,
                    window: true,
                });
            }
        }
        BOOL(1)
    }
    let mut entries: Vec<Source> = vec![];
    let param = LPARAM((&raw mut entries) as isize);
    unsafe {
        EnumDisplayMonitors(None, None, Some(display), param)
            .ok()
            .map_err(|e| e.to_string())?;
        entries.sort_by_key(|s| s.monitor.number);
        EnumWindows(Some(window), param).map_err(|e| e.to_string())?;
    }
    Ok(entries)
}

impl Monitor {
    pub fn for_window(window: &Window, _cx: &gpui::App) -> Self {
        let hwnd = handle(window);
        let selected = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        monitor_info(selected)
            .unwrap_or(Self {
                id: 0,
                number: 0,
                bounds: RECT::default(),
                widget: 0,
                window: None,
                scale: window.scale_factor(),
            })
            .for_widget(window)
    }
    pub fn for_widget(mut self, window: &Window) -> Self {
        self.widget = handle(window).0 as usize;
        self
    }
    pub fn width(self) -> usize {
        self.bounds.right.saturating_sub(self.bounds.left).max(0) as usize
    }
    pub fn height(self) -> usize {
        self.bounds.bottom.saturating_sub(self.bounds.top).max(0) as usize
    }
    pub fn origin(self) -> (i32, i32) {
        (self.bounds.left, self.bounds.top)
    }
    pub fn scale(self) -> f32 {
        self.scale
    }
    pub fn is_window(self) -> bool {
        self.window.is_some()
    }
    pub fn source_id(self) -> String {
        match self.window {
            Some(w) => format!("window:{:x}:{}:{:x}", self.id, w.pid, w.fingerprint),
            None => format!("monitor:{}", self.number),
        }
    }

    pub fn validate(self) -> Result<(), String> {
        if self.is_window() {
            if self.id == self.widget {
                return Err("sources.widget".into());
            }
            if !window_info(HWND(self.id as _))
                .is_some_and(|m| m.window == self.window && m.scale == self.scale)
            {
                return Err("sources.window_changed".into());
            }
        } else if !monitor_info(HMONITOR(self.id as _)).is_some_and(|m| {
            m.bounds == self.bounds && m.number == self.number && m.scale == self.scale
        }) {
            return Err("sources.display_changed".into());
        }
        if self.width() == 0
            || self.height() == 0
            || self.width().saturating_mul(self.height()) > 64 * 1024 * 1024
        {
            return Err("sources.size".into());
        }
        Ok(())
    }

    fn widget_rect(self) -> Option<RECT> {
        if self.widget == 0 || self.is_window() {
            return None;
        }
        let mut rect = RECT::default();
        let widget = HWND(self.widget as _);
        unsafe {
            if !IsWindowVisible(widget).as_bool() || IsIconic(widget).as_bool() {
                return None;
            }
            GetWindowRect(widget, &mut rect).ok()?;
        }
        overlap(self.bounds, rect)
    }

    pub(crate) fn covered(self, x: usize, y: usize, side: usize) -> bool {
        self.widget_rect().is_some_and(|r| {
            x < r.right as usize
                && y < r.bottom as usize
                && x.saturating_add(side) > r.left as usize
                && y.saturating_add(side) > r.top as usize
        })
    }

    pub fn mask_widget(self, pixels: &mut [u8]) {
        if let Some(region) = self.widget_rect() {
            mask(pixels, self.width(), self.height(), region);
        }
    }
}

/// Convert physical desktop coordinates, including negative monitor origins,
/// into a nonempty half-open rectangle relative to the selected display.
fn overlap(display: RECT, widget: RECT) -> Option<RECT> {
    let (left, top) = (display.left.max(widget.left), display.top.max(widget.top));
    let (right, bottom) = (
        display.right.min(widget.right),
        display.bottom.min(widget.bottom),
    );
    (left < right && top < bottom).then(|| RECT {
        left: left - display.left,
        top: top - display.top,
        right: right - display.left,
        bottom: bottom - display.top,
    })
}

fn mask(pixels: &mut [u8], w: usize, h: usize, region: RECT) {
    if w == 0 || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(pixels.len()) {
        return;
    }
    for y in region.top as usize..region.bottom as usize {
        pixels[(y * w + region.left as usize) * 4..(y * w + region.right as usize) * 4].fill(0);
    }
}

/// Only change the affinity of a top-level window owned by this process.
pub(crate) fn capture_affinity(window: &Window, enabled: bool) -> windows::core::Result<()> {
    let affinity = if enabled {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    // SAFETY: GPUI keeps the HWND alive for the duration of this UI callback.
    unsafe { SetWindowDisplayAffinity(handle(window), affinity) }
}

#[cfg(test)]
mod tests {
    use super::{RECT, mask, overlap, resize_hit};
    use windows::Win32::UI::WindowsAndMessaging::{
        HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
    };

    #[test]
    fn resizing_uses_all_edges_and_corners_across_dpi() {
        let rect = RECT {
            left: -800,
            top: 100,
            right: -400,
            bottom: 400,
        };
        for (x, y, hit) in [
            (-800, 100, HTTOPLEFT),
            (-799, 220, HTLEFT),
            (-800, 399, HTBOTTOMLEFT),
            (-600, 399, HTBOTTOM),
            (-401, 399, HTBOTTOMRIGHT),
            (-402, 220, HTRIGHT),
            (-401, 100, HTTOPRIGHT),
            (-600, 101, HTTOP),
        ] {
            assert_eq!(resize_hit(rect, x, y, 96), Some(hit));
        }
        assert_eq!(resize_hit(rect, -794, 200, 96), None);
        assert_eq!(resize_hit(rect, -794, 200, 192), Some(HTLEFT));
        assert_eq!(resize_hit(rect, -400, 200, 144), None);
        assert_eq!(resize_hit(rect, -450, 150, 144), None);
    }

    #[test]
    fn only_intersection_on_secondary_monitor_is_masked() {
        let display = RECT {
            left: -6,
            top: -1,
            right: 0,
            bottom: 3,
        };
        let unrelated = RECT {
            left: 10,
            top: 1,
            right: 80,
            bottom: 90,
        };
        assert_eq!(overlap(display, unrelated), None);
        let widget = RECT {
            left: -2,
            top: 1,
            right: 100,
            bottom: 100,
        };
        let region = overlap(display, widget).unwrap();
        assert_eq!(
            region,
            RECT {
                left: 4,
                top: 2,
                right: 6,
                bottom: 4
            }
        );
        let mut pixels = [255u8; 6 * 4 * 4];
        mask(&mut pixels, 6, 4, region);
        assert_eq!(pixels.iter().filter(|&&c| c == 0).count(), 16);
        assert!(pixels[..(2 * 6 + 4) * 4].iter().all(|&c| c == 255));
    }
}
