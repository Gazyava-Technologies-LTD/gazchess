//! XEmbed notification icon for X11 panels. Never unmap the application
//! until a real tray has reparented and mapped its icon. Panels without an
//! XEmbed selection use the regular taskbar fallback.
use super::{Action, App, Area, Window};
use crate::platform;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::RefCell,
    sync::mpsc::{self, Receiver, Sender, SyncSender},
    time::{Duration, Instant},
};
use x11rb::{
    CURRENT_TIME,
    connection::Connection,
    image::{Image, PixelLayout},
    properties::WmHints,
    protocol::{
        Event,
        xproto::{
            AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, CreateGCAux,
            CreateWindowAux, EventMask, MapState, PropMode, StackMode, WindowClass,
        },
    },
    rust_connection::RustConnection,
    wrapper::ConnectionExt as _,
};

#[path = "menu.rs"]
mod menu;

fn xid(w: &Window) -> Option<u32> {
    match HasWindowHandle::window_handle(w).ok()?.as_raw() {
        RawWindowHandle::Xcb(h) => Some(h.window.get()),
        RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
        _ => None,
    }
}
fn atom(c: &RustConnection, name: &[u8]) -> Option<u32> {
    c.intern_atom(false, name)
        .ok()?
        .reply()
        .ok()
        .map(|r| r.atom)
}
fn focus_popup(w: &Window) -> bool {
    let (Some(win), Ok(c)) = (xid(w), platform::connect()) else {
        return false;
    };
    c.set_input_focus(
        x11rb::protocol::xproto::InputFocus::PARENT,
        win,
        CURRENT_TIME,
    )
    .ok()
    .and_then(|r| r.check().ok())
    .is_some()
}

pub(super) struct Icon {
    c: RustConnection,
    screen: usize,
    scale: f32,
    main: u32,
    icon: u32,
    owner: u32,
    selection: u32,
    last_check: Instant,
    gc: u32,
    pending: Option<Instant>,
    chosen: Receiver<Action>,
    send: Sender<Action>,
}
impl Icon {
    pub(super) fn new(w: &Window) -> Option<Self> {
        let main = xid(w)?;
        let c = platform::connect().ok()?;
        let root = c.get_geometry(main).ok()?.reply().ok()?.root;
        let screen = c.setup().roots.iter().position(|s| s.root == root)?;
        let tray = atom(&c, format!("_NET_SYSTEM_TRAY_S{screen}").as_bytes())?;
        let owner = c.get_selection_owner(tray).ok()?.reply().ok()?.owner;
        if owner == 0 {
            return None;
        }
        let icon = c.generate_id().ok()?;
        let gc = c.generate_id().ok()?;
        let embed = atom(&c, b"_XEMBED_INFO")?;
        let opcode = atom(&c, b"_NET_SYSTEM_TRAY_OPCODE")?;
        let mask = EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY | EventMask::BUTTON_RELEASE;
        c.create_window(
            0,
            icon,
            root,
            0,
            0,
            24,
            24,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .event_mask(mask)
                .background_pixel(0x191c20),
        )
        .ok()?
        .check()
        .ok()?;
        c.create_gc(gc, icon, &CreateGCAux::new())
            .ok()?
            .check()
            .ok()?;
        c.change_window_attributes(
            owner,
            &x11rb::protocol::xproto::ChangeWindowAttributesAux::new()
                .event_mask(EventMask::STRUCTURE_NOTIFY),
        )
        .ok()?
        .check()
        .ok()?;
        c.change_property8(
            PropMode::REPLACE,
            icon,
            AtomEnum::WM_NAME,
            AtomEnum::STRING,
            b"GazChess",
        )
        .ok()?
        .check()
        .ok()?;
        c.change_property32(PropMode::REPLACE, icon, embed, embed, &[0, 1])
            .ok()?
            .check()
            .ok()?;
        let dock = ClientMessageEvent::new(32, owner, opcode, [CURRENT_TIME, 0, icon, 0, 0]);
        c.send_event(false, owner, EventMask::NO_EVENT, dock)
            .ok()?
            .check()
            .ok()?;
        let (send, chosen) = mpsc::channel();
        Some(Self {
            c,
            icon,
            gc,
            main,
            screen,
            scale: w.scale_factor(),
            owner,
            selection: tray,
            last_check: Instant::now(),
            pending: Some(Instant::now()),
            chosen,
            send,
        })
    }

    fn draw(&self) -> Option<()> {
        let screen = &self.c.setup().roots[self.screen];
        let visual = screen
            .allowed_depths
            .iter()
            .flat_map(|d| &d.visuals)
            .find(|v| v.visual_id == screen.root_visual)?;
        let format = PixelLayout::from_visual_type(*visual).ok()?;
        let g = self.c.get_geometry(self.icon).ok()?.reply().ok()?;
        let edge = g.width.min(g.height).clamp(1, 256);
        let source = image::load_from_memory(crate::ui::crown_png(f32::from(edge))).ok()?;
        let size = u32::from(edge);
        let rgba = source
            .resize_exact(size, size, image::imageops::FilterType::Triangle)
            .to_rgba8();
        let mut pixels = Image::allocate_native(edge, edge, g.depth, self.c.setup()).ok()?;
        for (x, y, p) in rgba.enumerate_pixels() {
            let alpha = u16::from(p.0[3]);
            let blend = |fg: u8, bg: u16| (u16::from(fg) * alpha + bg * (255 - alpha)) / 255 * 257;
            let rgb = format.encode((blend(p.0[0], 25), blend(p.0[1], 28), blend(p.0[2], 32)));
            pixels.put_pixel(x as u16, y as u16, rgb);
        }
        let x = ((g.width - edge) / 2) as i16;
        let y = ((g.height - edge) / 2) as i16;
        for cookie in pixels.put(&self.c, self.icon, self.gc, x, y).ok()? {
            cookie.check().ok()?;
        }
        Some(())
    }
    fn update(&mut self, cx: &mut App) -> Option<Option<Action>> {
        let root = self.c.setup().roots[self.screen].root;
        let mut redraw = false;
        for _ in 0..64 {
            let Some(event) = self.c.poll_for_event().ok()? else {
                break;
            };
            match event {
                Event::DestroyNotify(e) if e.window == self.owner || e.window == self.icon => {
                    return None;
                }
                Event::ReparentNotify(e) if e.window == self.icon && e.parent == root => {
                    return None;
                }
                Event::ReparentNotify(_)
                | Event::MapNotify(_)
                | Event::Expose(_)
                | Event::ConfigureNotify(_) => redraw = true,
                Event::ButtonRelease(e) if e.detail == 1 => return Some(Some(Action::Show)),
                Event::ButtonRelease(e) if e.detail == 3 => {
                    menu::open(e.root_x, e.root_y, self.scale, self.send.clone(), cx)
                }
                Event::Error(_) => return None,
                _ => {}
            }
        }
        if redraw {
            self.draw()?;
        }
        // A panel can relinquish its tray selection without destroying
        // the embedded window. Avoid leaving the user with no way back.
        if self.last_check.elapsed() >= Duration::from_secs(2) {
            self.last_check = Instant::now();
            if self
                .c
                .get_selection_owner(self.selection)
                .ok()?
                .reply()
                .ok()?
                .owner
                != self.owner
            {
                return None;
            }
        }
        if let Some(start) = self.pending {
            if start.elapsed() > Duration::from_secs(2) {
                return None;
            }
            if redraw
                && self.c.query_tree(self.icon).ok()?.reply().ok()?.parent != root
                && self
                    .c
                    .get_window_attributes(self.icon)
                    .ok()?
                    .reply()
                    .ok()?
                    .map_state
                    == MapState::VIEWABLE
            {
                self.c.unmap_window(self.main).ok()?.check().ok()?;
                self.pending = None;
            }
        }
        Some(self.chosen.try_recv().ok())
    }

    pub(super) fn poll(&mut self, cx: &mut App) -> Option<Action> {
        self.update(cx).unwrap_or(Some(Action::Show))
    }
    pub(super) fn restore(&self, w: &Window) {
        if self
            .c
            .map_window(self.main)
            .ok()
            .and_then(|c| c.check().ok())
            .is_none()
            && let Ok(c) = platform::connect()
        {
            let _ = c.map_window(self.main).map(|cookie| cookie.check());
        }
        let _ = self.c.configure_window(
            self.main,
            &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE),
        );
        let _ = self.c.flush();
        w.activate_window();
    }
}

pub(super) fn desktop(w: &Window) {
    let (Some(win), Ok(c)) = (xid(w), platform::connect()) else {
        return;
    };
    let mut hints = WmHints::get(&c, win)
        .ok()
        .and_then(|r| r.reply().ok())
        .flatten()
        .unwrap_or_default();
    hints.input = Some(false);
    let _ = hints.set(&c, win);
    if let (Some(kind), Some(notification)) = (
        atom(&c, b"_NET_WM_WINDOW_TYPE"),
        atom(&c, b"_NET_WM_WINDOW_TYPE_NOTIFICATION"),
    ) {
        let _ = c.change_property32(
            PropMode::REPLACE,
            win,
            kind,
            AtomEnum::ATOM,
            &[notification],
        );
    }
    if let Ok(cookie) =
        c.configure_window(win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))
    {
        let _ = cookie.check();
    }
    platform::pin(w, true);
}

const PROBE_TIMEOUT: Duration = Duration::from_millis(120);
const PROBE_INTERVAL: Duration = Duration::from_millis(150);

#[derive(Clone, Copy, PartialEq)]
struct ProbeTarget {
    window: u32,
    generation: u64,
    bounds: gpui::Bounds<gpui::Pixels>,
    scale: f32,
}

struct Probe {
    requests: SyncSender<(u64, u32)>,
    replies: Receiver<(u64, Option<bool>)>,
    target: Option<ProbeTarget>,
    serial: u64,
    pending: Option<(u64, Instant)>,
    refresh: Option<Instant>,
    answer: Option<bool>,
}

impl Probe {
    fn new(detect: impl Fn(u32) -> Option<bool> + Send + 'static) -> Self {
        let (requests, receive) = mpsc::sync_channel(0);
        let (respond, replies) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("gazchess-x11-fullscreen".into())
            .spawn(move || {
                while let Ok((serial, window)) = receive.recv() {
                    if respond.send((serial, detect(window))).is_err() {
                        break;
                    }
                }
            });
        Self {
            requests,
            replies,
            target: None,
            serial: 0,
            pending: None,
            refresh: None,
            answer: None,
        }
    }

    fn poll(&mut self, target: ProbeTarget, now: Instant) -> Option<bool> {
        if self.target != Some(target) {
            self.target = Some(target);
            self.pending = None;
            self.refresh = None;
            self.answer = None;
        }
        if self.pending.is_some_and(|(_, deadline)| now >= deadline) {
            self.pending = None;
            self.answer = None;
        }
        while let Ok((serial, answer)) = self.replies.try_recv() {
            if self.pending.is_some_and(|(current, _)| serial == current) {
                self.answer = answer;
                self.pending = None;
            }
        }
        if self.refresh.is_none_or(|refresh| now >= refresh) {
            self.serial = self.serial.wrapping_add(1);
            if self.requests.try_send((self.serial, target.window)).is_ok() {
                self.pending = Some((self.serial, now + PROBE_TIMEOUT));
                self.refresh = Some(now + PROBE_INTERVAL);
            } else {
                self.answer = None;
            }
        }
        self.answer
    }
}

thread_local! {
    static FULLSCREEN: RefCell<Probe> = RefCell::new(Probe::new(detect_fullscreen));
}

pub(super) fn fullscreen(w: &Window, cx: &App) -> Option<bool> {
    let target = ProbeTarget {
        window: xid(w)?,
        generation: crate::alerts::generation(cx),
        bounds: w.bounds(),
        scale: w.scale_factor(),
    };
    FULLSCREEN.with_borrow_mut(|probe| probe.poll(target, Instant::now()))
}

fn detect_fullscreen(main: u32) -> Option<bool> {
    let c = platform::connect().ok()?;
    let screen = platform::notification_monitor(&c, main)?;
    let r = screen.rect;
    if r.width <= 0 || r.height <= 0 || screen.root == 0 {
        return None;
    }
    let target = Area {
        left: r.x,
        top: r.y,
        right: r.x + r.width,
        bottom: r.y + r.height,
    };
    let list = atom(&c, b"_NET_CLIENT_LIST_STACKING")?;
    let type_atom = atom(&c, b"_NET_WM_WINDOW_TYPE")?;
    let background = atom(&c, b"_NET_WM_WINDOW_TYPE_DESKTOP")?;
    let dock = atom(&c, b"_NET_WM_WINDOW_TYPE_DOCK")?;
    let reply = c
        .get_property(false, screen.root, list, AtomEnum::WINDOW, 0, 4096)
        .ok()?
        .reply()
        .ok()?;
    if reply.bytes_after != 0 {
        return None;
    }
    let entries = reply.value32()?;
    for win in entries.filter(|&win| win != main) {
        let size = c.get_geometry(win).ok()?.reply().ok()?;
        if i32::from(size.width) < r.width || i32::from(size.height) < r.height {
            continue;
        }
        let a = c.get_window_attributes(win).ok()?.reply().ok()?;
        if a.map_state != MapState::VIEWABLE {
            continue;
        }
        let p = c
            .translate_coordinates(win, screen.root, 0, 0)
            .ok()?
            .reply()
            .ok()?;
        let (left, top) = (i32::from(p.dst_x), i32::from(p.dst_y));
        let area = Area {
            left,
            top,
            right: left + i32::from(size.width),
            bottom: top + i32::from(size.height),
        };
        if !area.covers(target) {
            continue;
        }
        let types = c
            .get_property(false, win, type_atom, AtomEnum::ATOM, 0, 32)
            .ok()?
            .reply()
            .ok()?;
        if !types
            .value32()
            .is_some_and(|mut it| it.any(|v| v == background || v == dock))
        {
            return Some(true);
        }
    }
    Some(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delayed_detector_does_not_reuse_an_old_clear_result() {
        let (entered, calls) = mpsc::sync_channel(0);
        let (release, blocked) = mpsc::channel();
        let limit = Duration::from_secs(2);
        let mut probe = Probe::new(move |window| {
            entered.send(window).ok()?;
            blocked.recv_timeout(limit).ok()?;
            Some(false)
        });
        let first = ProbeTarget {
            window: 7,
            generation: 1,
            bounds: gpui::Bounds::default(),
            scale: 1.,
        };
        let start = Instant::now();
        let wait_for = |probe: &mut Probe, target, time| {
            let until = Instant::now() + limit;
            while probe.pending.is_none() && Instant::now() < until {
                assert_eq!(probe.poll(target, time), None);
                std::thread::yield_now();
            }
            assert!(probe.pending.is_some());
        };
        wait_for(&mut probe, first, start);
        assert_eq!(calls.recv_timeout(limit).unwrap(), first.window);
        let expired = start + PROBE_TIMEOUT;
        assert_eq!(probe.poll(first, expired), None);
        assert!(probe.pending.is_none());

        let next = ProbeTarget {
            generation: 2,
            ..first
        };
        assert_eq!(probe.poll(next, expired), None);
        release.send(()).unwrap();
        wait_for(&mut probe, next, expired);
        assert_eq!(calls.recv_timeout(limit).unwrap(), next.window);
        assert_eq!(probe.poll(next, expired), None);
        release.send(()).unwrap();

        let until = Instant::now() + limit;
        loop {
            match probe.poll(next, expired) {
                Some(false) => break,
                other => assert_eq!(other, None),
            }
            assert!(Instant::now() < until);
            std::thread::yield_now();
        }
        let newer = ProbeTarget {
            generation: 3,
            ..next
        };
        assert_eq!(probe.poll(newer, expired), None);
    }
}
