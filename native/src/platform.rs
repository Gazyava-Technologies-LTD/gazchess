//! Windows-specific window management. All screen coordinates here are physical pixels.
use gazchess_i18n::tr_format;
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::hash::{DefaultHasher, Hash, Hasher};
use windows::{
    Win32::{
        Foundation::{
            CloseHandle, ERROR_ALREADY_EXISTS, FILETIME, GetLastError, HANDLE, HWND, LPARAM, POINT,
            RECT,
        },
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{
                ClientToScreen, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
                MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW, MonitorFromWindow,
            },
        },
        System::Threading::{
            CreateMutexW, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        },
        UI::{
            HiDpi::{GetDpiForMonitor, GetDpiForWindow, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, w},
};

pub struct Instance(HANDLE);
impl Instance {
    pub fn acquire() -> Option<Self> {
        unsafe {
            let handle = CreateMutexW(None, false, w!("Local\\GazChess-GPUI")).ok()?;
            if GetLastError() == ERROR_ALREADY_EXISTS {
                let _ = CloseHandle(handle);
                for _ in 0..30 {
                    if let Ok(hwnd) = FindWindowW(None, w!("GazChess")) {
                        if IsIconic(hwnd).as_bool() {
                            let _ = ShowWindow(hwnd, SW_RESTORE);
                        }
                        let _ = SetForegroundWindow(hwnd);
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

/// A compact widget near the right or bottom edge can expand out of reach.
/// Move it only as far as needed to fit the monitor's work area.
pub fn keep_visible(window: &Window) {
    unsafe {
        let hwnd = handle(window);
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut r = RECT::default();
        if !GetMonitorInfoW(monitor, &mut info).as_bool() || GetWindowRect(hwnd, &mut r).is_err() {
            return;
        }
        let work = info.rcWork;
        let x = r.left.min(work.right - (r.right - r.left)).max(work.left);
        let y = r.top.min(work.bottom - (r.bottom - r.top)).max(work.top);
        let _ = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            0,
            0,
            SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOZORDER,
        );
    }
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

#[cfg(test)]
mod tests {
    use super::{RECT, mask, overlap};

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
