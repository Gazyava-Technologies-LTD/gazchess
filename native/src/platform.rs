//! Windows-specific window management. All screen coordinates here are physical pixels.
use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, POINT, RECT},
        Graphics::Gdi::{
            ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MONITORINFOEXW,
            MonitorFromWindow,
        },
        System::Threading::CreateMutexW,
        UI::WindowsAndMessaging::*,
    },
    core::w,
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

#[derive(Clone, Copy)]
pub struct Monitor {
    pub id: usize,
    pub number: u32,
    pub bounds: RECT,
    pub widget: usize,
}
impl Monitor {
    pub fn for_window(window: &Window, _cx: &gpui::App) -> Self {
        unsafe {
            let hwnd = handle(window);
            let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            let _ = GetMonitorInfoW(monitor, &mut info.monitorInfo);
            let name = String::from_utf16_lossy(&info.szDevice);
            let number = name
                .trim_end_matches('\0')
                .trim_start_matches(|c: char| !c.is_ascii_digit())
                .parse()
                .unwrap_or(1);
            Self {
                id: monitor.0 as usize,
                number,
                bounds: info.monitorInfo.rcMonitor,
                widget: hwnd.0 as usize,
            }
        }
    }
    pub fn width(self) -> usize {
        (self.bounds.right - self.bounds.left) as usize
    }
    pub fn height(self) -> usize {
        (self.bounds.bottom - self.bounds.top) as usize
    }
    pub fn mask_widget(self, pixels: &mut [u8]) {
        let mut widget = RECT::default();
        unsafe {
            if GetWindowRect(HWND(self.widget as _), &mut widget).is_err() {
                return;
            }
        }
        let x = (widget.left - self.bounds.left).clamp(0, self.width() as i32) as usize;
        let end = (widget.right - self.bounds.left).clamp(0, self.width() as i32) as usize;
        for y in (widget.top - self.bounds.top).max(0)
            ..(widget.bottom - self.bounds.top).min(self.height() as i32)
        {
            let offset = y as usize * self.width();
            pixels[(offset + x) * 4..(offset + end) * 4].fill(0);
        }
    }
}
