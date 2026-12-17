//! GPUI screen coordinates are logical pixels. X11 captures root-window pixels,
//! while ScreenCaptureKit is configured to deliver display points.
use gpui::{App, Bounds, DisplayId, Pixels, Window};
#[cfg(target_os = "linux")]
use gpui::{point, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::fs::{File, OpenOptions, TryLockError};

pub struct Instance {
    _lock: Option<File>,
}

impl Instance {
    pub fn acquire() -> Option<Self> {
        // Keep the lock in a per-user directory. A read-only home should not
        // prevent the analysis board from opening.
        let file = std::env::var_os("HOME").and_then(|home| {
            let folder = std::path::PathBuf::from(home).join(if cfg!(target_os = "macos") {
                "Library/Caches/GazChess"
            } else {
                ".cache/gazchess"
            });
            std::fs::create_dir_all(&folder).ok()?;
            OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(folder.join("instance.lock"))
                .ok()
        });
        if let Some(lock) = &file
            && matches!(lock.try_lock(), Err(TryLockError::WouldBlock))
        {
            return None;
        }
        Some(Self { _lock: file })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    fn new(bounds: Bounds<Pixels>, scale: f32) -> Self {
        let convert = |p: Pixels| (f32::from(p) * scale).round() as i32;
        Self {
            x: convert(bounds.origin.x),
            y: convert(bounds.origin.y),
            width: convert(bounds.size.width),
            height: convert(bounds.size.height),
        }
    }
}

#[derive(Clone, Copy)]
pub struct Monitor {
    pub number: u32,
    pub display: DisplayId,
    pub bounds: Bounds<Pixels>,
    pub rect: Rect,
    widget: Rect,
}

impl Monitor {
    pub fn for_window(window: &Window, cx: &App) -> Self {
        let display = window.display(cx).or_else(|| cx.primary_display());
        let id = display
            .as_ref()
            .map(|d| d.id())
            .unwrap_or(DisplayId::new(0));
        let bounds = display.map(|d| d.bounds()).unwrap_or_default();
        #[cfg(target_os = "macos")]
        {
            let number = cx.displays().iter().position(|d| d.id() == id).unwrap_or(0) as u32 + 1;
            Self {
                number,
                display: id,
                bounds,
                rect: Rect::new(bounds, 1.),
                widget: Rect::new(window.bounds(), 1.),
            }
        }
        #[cfg(target_os = "linux")]
        {
            // GPUI exposes an X screen, which may span several RandR monitors.
            let scale = window.scale_factor();
            let fallback = (
                1,
                Rect::new(bounds, scale),
                Rect::new(window.bounds(), scale),
            );
            let (number, rect, widget) = x11::geometry(window).unwrap_or(fallback);
            let logical = |n: i32| px(n as f32 / scale);
            let bounds = Bounds::new(
                point(logical(rect.x), logical(rect.y)),
                size(logical(rect.width), logical(rect.height)),
            );
            Self {
                number,
                display: id,
                bounds,
                rect,
                widget,
            }
        }
    }

    pub fn width(self) -> usize {
        self.rect.width.max(0) as usize
    }
    pub fn height(self) -> usize {
        self.rect.height.max(0) as usize
    }

    pub fn mask_widget(self, pixels: &mut [u8]) {
        let (w, h) = (self.width(), self.height());
        if w == 0 || pixels.len() != w * h * 4 {
            return;
        }
        let x = self.widget.x - self.rect.x;
        let y = self.widget.y - self.rect.y;
        let left = x.clamp(0, self.rect.width) as usize;
        let right = (x + self.widget.width).clamp(0, self.rect.width) as usize;
        for row in y.max(0)..(y + self.widget.height).min(self.rect.height) {
            let start = (row as usize * w + left) * 4;
            pixels[start..start + 4 * (right - left)].fill(0);
        }
    }
}

#[cfg(target_os = "linux")]
pub use x11::{keep_visible, topmost};

#[cfg(target_os = "linux")]
mod x11 {
    use super::*;
    use x11rb::{
        connection::Connection,
        protocol::{
            randr::ConnectionExt as _,
            xproto::{
                ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, EventMask, InputFocus,
                StackMode,
            },
        },
        rust_connection::RustConnection,
    };

    fn xid(window: &Window) -> Option<u32> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Xcb(h) => Some(h.window.get()),
            RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
            _ => None,
        }
    }

    fn from_connection(conn: &RustConnection, win: u32) -> Option<(u32, Rect, Rect)> {
        let geometry = conn.get_geometry(win).ok()?.reply().ok()?;
        let root = geometry.root;
        let pos = conn
            .translate_coordinates(win, root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        let widget = Rect {
            x: pos.dst_x.into(),
            y: pos.dst_y.into(),
            width: geometry.width.into(),
            height: geometry.height.into(),
        };
        let monitors = conn
            .randr_get_monitors(root, true)
            .ok()?
            .reply()
            .ok()?
            .monitors;
        let (i, area) = monitors
            .iter()
            .enumerate()
            .map(|(i, m)| {
                (
                    i,
                    Rect {
                        x: m.x.into(),
                        y: m.y.into(),
                        width: m.width.into(),
                        height: m.height.into(),
                    },
                )
            })
            .max_by_key(|(_, m)| {
                let width = (m.x + m.width).min(widget.x + widget.width) - m.x.max(widget.x);
                let height = (m.y + m.height).min(widget.y + widget.height) - m.y.max(widget.y);
                width.max(0) * height.max(0)
            })?;
        Some((i as u32 + 1, area, widget))
    }

    pub(super) fn geometry(window: &Window) -> Option<(u32, Rect, Rect)> {
        from_connection(&x11rb::connect(None).ok()?.0, xid(window)?)
    }

    pub fn topmost(window: &Window, area: Option<Bounds<Pixels>>) {
        let Some(win) = xid(window) else { return };
        let Ok((conn, _)) = x11rb::connect(None) else {
            return;
        };
        if let Some(bounds) = area {
            // The picker is override-redirect, so a window manager won't
            // place it or give it focus for Escape.
            let r = Rect::new(bounds, window.scale_factor());
            let _ = conn.configure_window(
                win,
                &ConfigureWindowAux::new()
                    .x(r.x)
                    .y(r.y)
                    .width(r.width as u32)
                    .height(r.height as u32)
                    .stack_mode(StackMode::ABOVE),
            );
            let _ = conn.set_input_focus(InputFocus::PARENT, win, x11rb::CURRENT_TIME);
        } else {
            let atom = |name: &[u8]| {
                conn.intern_atom(false, name)
                    .ok()?
                    .reply()
                    .ok()
                    .map(|r| r.atom)
            };
            if let (Some(state), Some(above), Some(root)) = (
                atom(b"_NET_WM_STATE"),
                atom(b"_NET_WM_STATE_ABOVE"),
                conn.get_geometry(win)
                    .ok()
                    .and_then(|r| r.reply().ok())
                    .map(|g| g.root),
            ) {
                let event = ClientMessageEvent::new(32, win, state, [1, above, 0, 1, 0]);
                let _ = conn.send_event(
                    false,
                    root,
                    EventMask::SUBSTRUCTURE_NOTIFY | EventMask::SUBSTRUCTURE_REDIRECT,
                    event,
                );
            }
        }
        let _ = conn.flush();
    }

    pub fn keep_visible(window: &Window) {
        let Some(win) = xid(window) else { return };
        let Ok((conn, _)) = x11rb::connect(None) else {
            return;
        };
        let Some((_, monitor, widget)) = from_connection(&conn, win) else {
            return;
        };
        let x = widget
            .x
            .min(monitor.x + monitor.width - widget.width)
            .max(monitor.x);
        let y = widget
            .y
            .min(monitor.y + monitor.height - widget.height)
            .max(monitor.y);
        if x != widget.x || y != widget.y {
            let _ = conn.configure_window(win, &ConfigureWindowAux::new().x(x).y(y));
            let _ = conn.flush();
        }
    }
}

#[cfg(target_os = "macos")]
pub use macos::{keep_visible, topmost};

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use objc2_app_kit::{NSFloatingWindowLevel, NSPopUpMenuWindowLevel, NSView, NSWindow};

    fn on_window(window: &Window, f: impl FnOnce(&NSWindow)) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::AppKit(raw) = handle.as_raw() else {
            return;
        };
        // GPUI's AppKit handle points at the live content view. All access
        // stays on the UI thread and within the borrow of the GPUI window.
        let view = unsafe { raw.ns_view.cast::<NSView>().as_ref() };
        if let Some(native) = view.window() {
            f(&native);
        }
    }

    pub fn topmost(window: &Window, area: Option<Bounds<Pixels>>) {
        on_window(window, |native| {
            if area.is_some() {
                native.setLevel(NSPopUpMenuWindowLevel);
                if let Some(screen) = native.screen() {
                    native.setFrame_display(screen.frame(), true);
                }
            } else {
                native.setLevel(NSFloatingWindowLevel);
            }
        });
    }

    pub fn keep_visible(window: &Window) {
        on_window(window, |native| {
            if let Some(screen) = native.screen() {
                let work = screen.visibleFrame();
                let mut frame = native.frame();
                frame.origin.x = frame
                    .origin
                    .x
                    .min(work.origin.x + work.size.width - frame.size.width)
                    .max(work.origin.x);
                frame.origin.y = frame
                    .origin
                    .y
                    .min(work.origin.y + work.size.height - frame.size.height)
                    .max(work.origin.y);
                native.setFrameOrigin(frame.origin);
            }
        });
    }
}
