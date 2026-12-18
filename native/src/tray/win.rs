//! Windows notification area. Keep shell callbacks independent of GPUI's
//! entity borrow. A restarted Explorer makes us reveal the hidden window.
use super::{Action, App, Area, ITEMS, Window, tr};
use crate::platform;
use std::cell::Cell;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
        UI::{
            HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi},
            Shell::{
                DefSubclassProc, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE,
                NOTIFYICONDATAW, RemoveWindowSubclass, SetWindowSubclass, Shell_NotifyIconW,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, PCWSTR, w},
};

const CALLBACK: u32 = WM_APP + 0x254;
const SUBCLASS: usize = 0x47435452;
thread_local! {
    static PENDING:Cell<Option<Action>> = const {Cell::new(None)};
    static MENU_OPEN: Cell<bool> = const {Cell::new(false)};
}
fn request_show() {
    PENDING.with(|pending| {
        if pending.get().is_none() {
            pending.set(Some(Action::Show));
        }
    });
}
pub(super) struct Icon(NOTIFYICONDATAW);
impl Icon {
    pub(super) fn new(w: &Window) -> Option<Self> {
        let hwnd = platform::handle(w);
        unsafe {
            let restart = RegisterWindowMessageW(w!("TaskbarCreated"));
            if restart == 0 {
                return None;
            }
            let edge = GetSystemMetricsForDpi(SM_CXSMICON, GetDpiForWindow(hwnd)).max(16);
            let image = CreateIconFromResourceEx(
                crate::ui::crown_png(edge as f32),
                true,
                0x30000,
                edge,
                edge,
                LR_DEFAULTCOLOR,
            )
            .ok()?;
            let mut data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: CALLBACK,
                hIcon: image,
                ..Default::default()
            };
            for (dst, ch) in data.szTip.iter_mut().zip("GazChess".encode_utf16()) {
                *dst = ch;
            }
            PENDING.set(None);
            let icon = Self(data);
            if !SetWindowSubclass(hwnd, Some(dispatch), SUBCLASS, restart as usize).as_bool()
                || !Shell_NotifyIconW(NIM_ADD, &icon.0).as_bool()
            {
                return None;
            }
            let _ = ShowWindow(hwnd, SW_HIDE);
            Some(icon)
        }
    }
    pub(super) fn poll(&mut self, _: &mut App) -> Option<Action> {
        PENDING.take().or_else(|| unsafe {
            IsWindowVisible(self.0.hWnd)
                .as_bool()
                .then_some(Action::Show)
        })
    }
    pub(super) fn restore(&self, w: &Window) {
        unsafe {
            let _ = ShowWindow(self.0.hWnd, SW_RESTORE);
            let _ = SetForegroundWindow(self.0.hWnd);
        }
        w.activate_window();
    }
}
impl Drop for Icon {
    fn drop(&mut self) {
        unsafe {
            let _ = RemoveWindowSubclass(self.0.hWnd, Some(dispatch), SUBCLASS);
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.0);
            let _ = DestroyIcon(self.0.hIcon);
        }
    }
}

unsafe extern "system" fn dispatch(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    restart: usize,
) -> LRESULT {
    if msg == platform::SHOW_FROM_SECOND_INSTANCE {
        request_show();
        return LRESULT(0);
    }
    if msg == CALLBACK && wp.0 == 1 {
        match lp.0 as u32 {
            WM_LBUTTONUP => PENDING.set(Some(Action::Show)),
            WM_RBUTTONUP | WM_CONTEXTMENU if !MENU_OPEN.replace(true) => {
                if let Some(action) = menu(hwnd) {
                    PENDING.set(Some(action));
                }
                MENU_OPEN.set(false);
            }
            _ => {}
        }
        return LRESULT(0);
    }
    if msg as usize == restart {
        PENDING.set(Some(Action::Show));
    }
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}

fn menu(hwnd: HWND) -> Option<Action> {
    unsafe {
        let mut pos = POINT::default();
        GetCursorPos(&mut pos).ok()?;
        let menu = CreatePopupMenu().ok()?;
        let result = (|| {
            for (i, (_, key)) in ITEMS.iter().enumerate() {
                if i == ITEMS.len() - 1 {
                    AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()).ok()?;
                }
                let label: Vec<_> = tr(key).encode_utf16().chain([0]).collect();
                AppendMenuW(menu, MF_STRING, i + 1, PCWSTR(label.as_ptr())).ok()?;
            }
            let _ = SetForegroundWindow(hwnd);
            let selected = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_NONOTIFY,
                pos.x,
                pos.y,
                None,
                hwnd,
                None,
            )
            .0;
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            ITEMS
                .get((selected as usize).checked_sub(1)?)
                .map(|row| row.0)
        })();
        let _ = DestroyMenu(menu);
        result
    }
}

pub(super) fn desktop(w: &Window) {
    let hwnd = platform::handle(w);
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let flags = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        SetWindowLongPtrW(
            hwnd,
            GWL_EXSTYLE,
            (style | flags.0 as isize) & !(WS_EX_APPWINDOW.0 as isize),
        );
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

fn area(r: RECT) -> Area {
    Area {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
    }
}

struct Check {
    target: Area,
    answer: Option<bool>,
}
unsafe extern "system" fn check_window(hwnd: HWND, param: LPARAM) -> BOOL {
    // EnumWindows calls this synchronously for the lifetime of Check.
    let check = unsafe { &mut *(param.0 as *mut Check) };
    unsafe {
        if check.answer == Some(true)
            || !IsWindowVisible(hwnd).as_bool()
            || IsIconic(hwnd).as_bool()
        {
            return BOOL(1);
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid == std::process::id() {
            return BOOL(1);
        }
        let mut rect = RECT::default();
        if GetWindowRect(hwnd, &mut rect).is_err() {
            check.answer = None;
            return BOOL(1);
        }
        if !area(rect).covers(check.target) {
            return BOOL(1);
        }
        let mut class = [0; 128];
        let count = GetClassNameW(hwnd, &mut class);
        if matches!(
            String::from_utf16_lossy(&class[..count as usize]).as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) {
            return BOOL(1);
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
        .is_ok()
            && cloaked != 0
        {
            return BOOL(1);
        }
        // DWM omits the invisible resize margins of maximized windows.
        let mut visible = rect;
        if DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut visible).cast(),
            size_of::<RECT>() as u32,
        )
        .is_err()
        {
            check.answer = None;
        } else if area(visible).covers(check.target) {
            check.answer = Some(true);
        }
    }
    BOOL(1)
}

pub(super) fn fullscreen(w: &Window, cx: &App) -> Option<bool> {
    let screen = platform::Monitor::for_window(w, cx);
    if screen.width() == 0 || screen.height() == 0 {
        return None;
    }
    let mut check = Check {
        target: area(screen.bounds),
        answer: Some(false),
    };
    unsafe {
        EnumWindows(Some(check_window), LPARAM((&raw mut check) as isize)).ok()?;
    }
    check.answer
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn second_instance_wake_requests_the_existing_restore_action() {
        PENDING.set(None);
        unsafe {
            dispatch(
                HWND::default(),
                platform::SHOW_FROM_SECOND_INSTANCE,
                WPARAM(0),
                LPARAM(0),
                SUBCLASS,
                0,
            );
        }
        assert_eq!(PENDING.take(), Some(Action::Show));
        assert_eq!(PENDING.take(), None);
        PENDING.set(Some(Action::Settings));
        request_show();
        assert_eq!(PENDING.take(), Some(Action::Settings));
    }
}
