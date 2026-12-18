//! GPUI screen coordinates are logical pixels. X11 captures root-window pixels.
use gazchess_i18n::tr_format;
use gpui::{App, Bounds, DisplayId, Pixels, Size, Window, point, px, size};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::fs::{File, OpenOptions, TryLockError};
use x11rb::rust_connection::RustConnection;

pub struct Instance {
    _lock: Option<File>,
}

impl Instance {
    pub fn acquire() -> Option<Self> {
        // Keep the lock in a per-user directory. A read-only home should not
        // prevent the analysis board from opening.
        let file = std::env::var_os("HOME").and_then(|home| {
            let folder = std::path::PathBuf::from(home).join(".cache/gazchess");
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

impl Rect {
    fn bounds(self, scale: f32) -> Bounds<Pixels> {
        let logical = |n: i32| px(n as f32 / scale);
        Bounds::new(
            point(logical(self.x), logical(self.y)),
            size(logical(self.width), logical(self.height)),
        )
    }

    fn overlap(self, other: Self) -> Option<Self> {
        let (x, y) = (self.x.max(other.x), self.y.max(other.y));
        let width = (self.x + self.width).min(other.x + other.width) - x;
        let height = (self.y + self.height).min(other.y + other.height) - y;
        (width > 0 && height > 0).then_some(Self {
            x: x - self.x,
            y: y - self.y,
            width,
            height,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Rect, px};
    #[test]
    fn secondary_display_uses_physical_clipping_and_logical_picker_bounds() {
        let display = Rect {
            x: -1800,
            y: 200,
            width: 1800,
            height: 900,
        };
        let widget = Rect {
            x: -180,
            y: 180,
            width: 350,
            height: 640,
        };
        assert_eq!(
            display.overlap(widget),
            Some(Rect {
                x: 1620,
                y: 0,
                width: 180,
                height: 620
            })
        );
        assert_eq!(display.overlap(Rect { x: 0, ..widget }), None);
        let bounds = display.bounds(1.5);
        assert_eq!(bounds.origin.x, px(-1200.));
        assert_eq!(bounds.size.width, px(1200.));
    }
}

#[derive(Clone, Debug)]
pub struct Source {
    pub title: String,
    pub id: String,
    pub monitor: Monitor,
    pub window: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct WindowId {
    xid: u32,
    pid: u32,
    fingerprint: u64,
}

#[derive(Clone, Copy, Debug)]
pub struct Monitor {
    pub number: u32,
    pub display: DisplayId,
    pub bounds: Bounds<Pixels>,
    pub rect: Rect,
    pub(crate) root: u32,
    atom: u32,
    stable_id: u64,
    scale: f32,
    widget: Option<u32>,
    window: Option<WindowId>,
}

impl Monitor {
    pub fn for_window(window: &Window, cx: &App) -> Self {
        if let Some(selected) = x11::selected(window) {
            return selected.for_widget(window);
        }
        // Never widen a missing RandR selection into a root-window capture.
        // An invalid source fails validation before reading the first pixel.
        let display = window.display(cx).or_else(|| cx.primary_display());
        Self {
            number: 0,
            root: 0,
            atom: 0,
            stable_id: 0,
            scale: window.scale_factor(),
            display: display
                .as_ref()
                .map(|d| d.id())
                .unwrap_or(DisplayId::new(0)),
            bounds: Bounds::default(),
            rect: Rect {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
            },
            widget: x11::xid(window),
            window: None,
        }
    }

    pub fn for_widget(mut self, window: &Window) -> Self {
        self.widget = x11::xid(window);
        // GPUI X11 uses one logical scale across an X screen.
        self.scale = window.scale_factor();
        self.bounds = self.rect.bounds(self.scale);
        self
    }

    pub fn width(self) -> usize {
        self.rect.width.max(0) as usize
    }
    pub fn height(self) -> usize {
        self.rect.height.max(0) as usize
    }
    pub fn origin(self) -> (i32, i32) {
        (self.rect.x, self.rect.y)
    }
    pub fn scale(self) -> f32 {
        self.scale
    }
    pub fn is_window(self) -> bool {
        self.window.is_some()
    }
    pub(crate) fn xid(self) -> Option<u32> {
        self.window.map(|w| w.xid)
    }
    pub fn source_id(self) -> String {
        match self.window {
            Some(w) => format!("window:{:x}:{}:{:x}", w.xid, w.pid, w.fingerprint),
            None => format!("monitor:{}", self.stable_id),
        }
    }

    pub fn validate(self) -> Result<(), String> {
        self.validate_on(&connect()?)
    }

    pub(crate) fn validate_on(self, conn: &RustConnection) -> Result<(), String> {
        if let Some(w) = self.window {
            if Some(w.xid) == self.widget {
                return Err("sources.widget".into());
            }
            if !x11::window_info(conn, self.root, w.xid).is_some_and(|(id, r)| {
                id == w && (r.width, r.height) == (self.rect.width, self.rect.height)
            }) {
                return Err("sources.window_changed".into());
            }
        } else if !x11::areas(conn, self.root)
            .iter()
            .any(|&(atom, rect)| atom == self.atom && rect == self.rect)
        {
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

    fn widget_rect(self, conn: &RustConnection) -> Option<Rect> {
        if self.is_window() {
            return None;
        }
        self.rect
            .overlap(x11::rectangle(conn, self.root, self.widget?)?)
    }

    pub(crate) fn covered(self, conn: &RustConnection, x: usize, y: usize, side: usize) -> bool {
        self.widget_rect(conn).is_some_and(|r| {
            x < (r.x + r.width) as usize
                && y < (r.y + r.height) as usize
                && x.saturating_add(side) > r.x as usize
                && y.saturating_add(side) > r.y as usize
        })
    }

    pub fn mask_widget(self, pixels: &mut [u8]) {
        if self.is_window() || self.widget.is_none() {
            return;
        }
        let (w, h) = (self.width(), self.height());
        if w == 0 || w.checked_mul(h).and_then(|n| n.checked_mul(4)) != Some(pixels.len()) {
            return;
        }
        let Some(r) = connect().ok().and_then(|conn| self.widget_rect(&conn)) else {
            return;
        };
        for y in r.y..r.y + r.height {
            let start = (y as usize * w + r.x as usize) * 4;
            pixels[start..start + r.width as usize * 4].fill(0);
        }
    }
}

pub(crate) fn connect() -> Result<RustConnection, String> {
    if std::env::var("XDG_SESSION_TYPE").is_ok_and(|s| s.eq_ignore_ascii_case("wayland")) {
        return Err("sources.x11".into());
    }
    x11rb::connect(None)
        .map(|pair| pair.0)
        .map_err(|_| "sources.x11".into())
}

pub use x11::{keep_visible, pin, sources, topmost};
pub(crate) use x11::{limits, settle};

pub(crate) fn notification_monitor(conn: &RustConnection, win: u32) -> Option<Monitor> {
    x11::from_connection(conn, win).map(|p| p.0)
}

mod x11 {
    use super::*;
    use sha2::{Digest, Sha256};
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

    use std::hash::{DefaultHasher, Hash, Hasher};
    use x11rb::protocol::xproto::{AtomEnum, MapState, WindowClass};

    pub(super) fn xid(window: &Window) -> Option<u32> {
        match HasWindowHandle::window_handle(window).ok()?.as_raw() {
            RawWindowHandle::Xcb(h) => Some(h.window.get()),
            RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
            _ => None,
        }
    }

    fn atom(conn: &RustConnection, name: &[u8]) -> Option<u32> {
        let id = conn.intern_atom(true, name).ok()?.reply().ok()?.atom;
        (id != 0).then_some(id)
    }

    fn property(conn: &RustConnection, window: u32, property: u32) -> Option<Vec<u8>> {
        let reply = conn
            .get_property(false, window, property, AtomEnum::ANY, 0, 512)
            .ok()?
            .reply()
            .ok()?;
        (!reply.value.is_empty()).then_some(reply.value)
    }

    pub(super) fn rectangle(conn: &RustConnection, root: u32, win: u32) -> Option<Rect> {
        let g = conn.get_geometry(win).ok()?.reply().ok()?;
        if g.root != root || win == root || g.width == 0 || g.height == 0 {
            return None;
        }
        let attrs = conn.get_window_attributes(win).ok()?.reply().ok()?;
        if attrs.class != WindowClass::INPUT_OUTPUT || attrs.map_state != MapState::VIEWABLE {
            return None;
        }
        let pos = conn
            .translate_coordinates(win, root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        pos.same_screen.then_some(Rect {
            x: pos.dst_x.into(),
            y: pos.dst_y.into(),
            width: g.width.into(),
            height: g.height.into(),
        })
    }

    pub(super) fn areas(conn: &RustConnection, root: u32) -> Vec<(u32, Rect)> {
        if root == 0 {
            return vec![];
        }
        if let Some(reply) = conn
            .randr_get_monitors(root, true)
            .ok()
            .and_then(|c| c.reply().ok())
        {
            return reply
                .monitors
                .into_iter()
                .map(|m| {
                    (
                        m.name,
                        Rect {
                            x: m.x.into(),
                            y: m.y.into(),
                            width: m.width.into(),
                            height: m.height.into(),
                        },
                    )
                })
                .collect();
        }
        // Older X servers may only expose an X screen. It is an explicit
        // display choice, never a fallback for an unavailable window.
        conn.get_geometry(root)
            .ok()
            .and_then(|c| c.reply().ok())
            .map_or_else(Vec::new, |g| {
                vec![(
                    0,
                    Rect {
                        x: 0,
                        y: 0,
                        width: g.width.into(),
                        height: g.height.into(),
                    },
                )]
            })
    }

    fn scale(conn: &RustConnection, root: u32) -> f32 {
        let valid = |f: &f32| f.is_finite() && *f > 0. && *f <= 8.;
        if let Some(f) = std::env::var("GPUI_X11_SCALE_FACTOR")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(valid)
        {
            return f;
        }
        if let Some(data) = property(conn, root, AtomEnum::RESOURCE_MANAGER.into()) {
            for line in String::from_utf8_lossy(&data).lines() {
                if let Some((key, value)) = line.split_once(':')
                    && key.trim() == "Xft.dpi"
                    && let Ok(dpi) = value.trim().parse::<f32>()
                    && valid(&(dpi / 96.))
                {
                    return dpi / 96.;
                }
            }
        }
        1.
    }

    fn monitor_id(screen: u64, name: Option<&[u8]>) -> u64 {
        let mut hash = Sha256::new();
        hash.update(screen.to_be_bytes());
        if let Some(name) = name {
            hash.update(name);
        }
        let id = u64::from_be_bytes(hash.finalize()[..8].try_into().unwrap());
        // The high bit keeps old ordinal selections from silently matching a display.
        id | (1 << 63)
    }

    #[cfg(test)]
    #[test]
    fn saved_randr_display_survives_reordering_and_requires_reselection_if_missing() {
        use crate::vision::source_by_id;

        let sources = |names: &[&[u8]]| {
            names
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let monitor = Monitor {
                        number: i as u32 + 1,
                        display: DisplayId::new(0),
                        bounds: Bounds::default(),
                        rect: Rect {
                            x: 0,
                            y: 0,
                            width: 1280,
                            height: 720,
                        },
                        root: 1,
                        atom: 2,
                        stable_id: monitor_id(0, Some(name)),
                        scale: 1.,
                        widget: None,
                        window: None,
                    };
                    Source {
                        title: String::new(),
                        id: monitor.source_id(),
                        monitor,
                        window: false,
                    }
                })
                .collect::<Vec<_>>()
        };
        let initial = sources(&[b"A", b"B", b"C"]);
        let saved = &initial[1].id;
        let reordered = sources(&[b"B", b"C"]);
        assert_eq!(source_by_id(&reordered, saved, false).unwrap().number, 1);
        assert!(source_by_id(&sources(&[b"C"]), saved, false).is_none());
        assert!(source_by_id(&reordered, "monitor:2", false).is_none());
        assert_ne!(monitor_id(0, Some(b"B")), monitor_id(1, Some(b"B")));
    }

    fn monitors(conn: &RustConnection) -> Vec<Monitor> {
        let mut monitors = vec![];
        for (i, screen) in conn.setup().roots.iter().enumerate() {
            let scale = scale(conn, screen.root);
            for (atom, rect) in areas(conn, screen.root) {
                let name = if atom == 0 {
                    None
                } else {
                    let Some(name) = conn.get_atom_name(atom).ok().and_then(|c| c.reply().ok())
                    else {
                        continue;
                    };
                    Some(name.name)
                };
                monitors.push(Monitor {
                    number: monitors.len() as u32 + 1,
                    display: DisplayId::new(i as u64),
                    root: screen.root,
                    atom,
                    stable_id: monitor_id(i as u64, name.as_deref()),
                    rect,
                    bounds: rect.bounds(scale),
                    scale,
                    widget: None,
                    window: None,
                });
            }
        }
        monitors
    }

    fn nearest(monitors: &[Monitor], root: u32, rect: Rect) -> Option<Monitor> {
        monitors
            .iter()
            .filter(|m| m.root == root)
            .max_by_key(|m| {
                m.rect
                    .overlap(rect)
                    .map_or(0, |r| i64::from(r.width) * i64::from(r.height))
            })
            .copied()
    }

    pub(super) fn from_connection(conn: &RustConnection, win: u32) -> Option<(Monitor, Rect)> {
        let root = conn.get_geometry(win).ok()?.reply().ok()?.root;
        let widget = rectangle(conn, root, win)?;
        Some((nearest(&monitors(conn), root, widget)?, widget))
    }

    pub(super) fn selected(window: &Window) -> Option<Monitor> {
        from_connection(&connect().ok()?, xid(window)?).map(|p| p.0)
    }

    fn windows(conn: &RustConnection, root: u32) -> Vec<u32> {
        for key in ["_NET_CLIENT_LIST_STACKING", "_NET_CLIENT_LIST"] {
            if let Some(name) = atom(conn, key.as_bytes())
                && let Some(reply) = conn
                    .get_property(false, root, name, AtomEnum::WINDOW, 0, 4096)
                    .ok()
                    .and_then(|c| c.reply().ok())
                && let Some(ids) = reply.value32()
            {
                return ids.collect();
            }
        }
        conn.query_tree(root)
            .ok()
            .and_then(|r| r.reply().ok())
            .map_or_else(Vec::new, |r| r.children)
    }

    fn title(conn: &RustConnection, win: u32) -> Option<Vec<u8>> {
        atom(conn, b"_NET_WM_NAME")
            .and_then(|a| property(conn, win, a))
            .or_else(|| property(conn, win, AtomEnum::WM_NAME.into()))
    }

    pub(super) fn window_info(
        conn: &RustConnection,
        root: u32,
        win: u32,
    ) -> Option<(WindowId, Rect)> {
        let rect = rectangle(conn, root, win)?;
        let pid = atom(conn, b"_NET_WM_PID")
            .and_then(|a| {
                conn.get_property(false, win, a, AtomEnum::CARDINAL, 0, 1)
                    .ok()?
                    .reply()
                    .ok()?
                    .value32()?
                    .next()
            })
            .unwrap_or(0);
        let class = property(conn, win, AtomEnum::WM_CLASS.into());
        let mut hasher = DefaultHasher::new();
        (root, class).hash(&mut hasher);
        if pid == 0 {
            title(conn, win)?.hash(&mut hasher);
        }
        Some((
            WindowId {
                xid: win,
                pid,
                fingerprint: hasher.finish(),
            },
            rect,
        ))
    }

    /// Read X11 metadata only. Selecting an item never redirects or reads it.
    pub fn sources() -> Result<Vec<Source>, String> {
        let conn = connect()?;
        let monitors = monitors(&conn);
        let mut entries = monitors
            .iter()
            .map(|&monitor| Source {
                title: tr_format("capture.screen", &[("number", &monitor.number.to_string())]),
                id: monitor.source_id(),
                monitor,
                window: false,
            })
            .collect::<Vec<_>>();
        for screen in &conn.setup().roots {
            for win in windows(&conn, screen.root) {
                let Some(name) = title(&conn, win) else {
                    continue;
                };
                let title = String::from_utf8_lossy(&name)
                    .trim()
                    .replace(char::is_control, " ");
                if title.is_empty() {
                    continue;
                }
                let Some((identity, rect)) = window_info(&conn, screen.root, win) else {
                    continue;
                };
                let Some(mut monitor) = nearest(&monitors, screen.root, rect) else {
                    continue;
                };
                monitor.window = Some(identity);
                monitor.rect = rect;
                monitor.bounds = rect.bounds(monitor.scale);
                entries.push(Source {
                    title,
                    id: monitor.source_id(),
                    monitor,
                    window: true,
                });
            }
        }
        Ok(entries)
    }

    pub fn topmost(window: &Window, area: Option<Bounds<Pixels>>) {
        set_above(window, area, true);
    }

    pub fn pin(window: &Window, enabled: bool) {
        set_above(window, None, enabled);
    }

    fn set_above(window: &Window, area: Option<Bounds<Pixels>>, enabled: bool) {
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
                let event =
                    ClientMessageEvent::new(32, win, state, [u32::from(enabled), above, 0, 1, 0]);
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

    pub(crate) fn limits(
        window: &Window,
        min: Size<Pixels>,
        fixed: Option<Size<Pixels>>,
        _snap: u8,
    ) {
        use x11rb::properties::WmSizeHints;
        let Some(win) = xid(window) else { return };
        let Ok((conn, _)) = x11rb::connect(None) else {
            return;
        };
        let mut hints = WmSizeHints::get_normal_hints(&conn, win)
            .ok()
            .and_then(|cookie| cookie.reply().ok())
            .flatten()
            .unwrap_or_default();
        let physical = |s: Size<Pixels>| {
            let dimension =
                |p: Pixels| (f32::from(p) * window.scale_factor()).round().max(1.) as i32;
            (dimension(s.width), dimension(s.height))
        };
        // GPUI supplies a maximum texture size. Keep it across lock / unlock
        // cycles even though a locked window needs both hints to be identical.
        thread_local! {
            static MAX: std::cell::Cell<Option<(i32,i32)>> = const {std::cell::Cell::new(None)};
        }
        if MAX.get().is_none() {
            MAX.set(hints.max_size);
        }
        hints.min_size = Some(physical(fixed.unwrap_or(min)));
        hints.max_size = fixed.map(physical).or_else(|| MAX.get());
        let _ = hints.set_normal_hints(&conn, win);
        let _ = conn.flush();
    }

    fn work_area(conn: &RustConnection, m: Monitor) -> Option<Rect> {
        let values = |name: &[u8]| {
            let atom = atom(conn, name)?;
            let reply = conn
                .get_property(false, m.root, atom, AtomEnum::CARDINAL, 0, 4096)
                .ok()?
                .reply()
                .ok()?;
            Some(reply.value32()?.collect::<Vec<_>>())
        };
        let current = values(b"_NET_CURRENT_DESKTOP")
            .and_then(|v| v.first().copied())
            .unwrap_or(0);
        let offset = usize::try_from(current).ok()?.checked_mul(4)?;
        let work = values(b"_NET_WORKAREA")?;
        let &[x, y, w, h] = work.get(offset..offset + 4)? else {
            return None;
        };
        let left = m.rect.x.max(x as i32);
        let top = m.rect.y.max(y as i32);
        let right = (m.rect.x + m.rect.width).min((x as i32).checked_add(i32::try_from(w).ok()?)?);
        let bottom =
            (m.rect.y + m.rect.height).min((y as i32).checked_add(i32::try_from(h).ok()?)?);
        (left < right && top < bottom).then(|| Rect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }

    pub(crate) fn settle(window: &Window, distance: u8) -> Option<Size<Pixels>> {
        use crate::sizing::snap_axis;
        let win = xid(window)?;
        let (conn, _) = x11rb::connect(None).ok()?;
        let (m, widget) = from_connection(&conn, win)?;
        let monitor = work_area(&conn, m).unwrap_or(m.rect);
        let scale = window.scale_factor();
        let snap = (f32::from(distance) * scale).round() as i32;
        let x = snap_axis(
            widget.x,
            widget.width,
            monitor.x,
            monitor.x + monitor.width,
            snap,
            true,
        );
        let y = snap_axis(
            widget.y,
            widget.height,
            monitor.y,
            monitor.y + monitor.height,
            snap,
            true,
        );
        if x != widget.x || y != widget.y {
            let _ = conn.configure_window(win, &ConfigureWindowAux::new().x(x).y(y));
            let _ = conn.flush();
        }
        Some(monitor.bounds(scale).size)
    }

    pub fn keep_visible(window: &Window) {
        settle(window, 0);
    }
}
