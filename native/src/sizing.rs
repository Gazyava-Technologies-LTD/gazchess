//! Per-layout client sizes are stored at 100% UI scale. GPUI handles device
//! scale; only the native window manager APIs operate in physical coordinates.
use crate::{Layout, Workbench, platform, preferences, theme::scaled};
use gazchess_settings::{Preferences, WindowLayout};
use gpui::{prelude::*, *};
#[cfg(unix)]
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

pub(crate) fn display_work_area(window: &Window, cx: &App) -> Option<Bounds<Pixels>> {
    #[cfg(unix)]
    if let Some(work) = x11::xid(window).and_then(|id| x11::work_bounds(id, window.scale_factor()))
    {
        return Some(work);
    }
    window
        .display(cx)
        .or_else(|| cx.primary_display())
        .map(|d| d.visible_bounds())
}

const LAYOUTS: [(Layout, WindowLayout); 7] = [
    (Layout::Widget, WindowLayout::Widget),
    (Layout::Compact, WindowLayout::Compact),
    (Layout::Wide, WindowLayout::Wide),
    (Layout::BoardOnly, WindowLayout::BoardOnly),
    (Layout::Analysis, WindowLayout::Analysis),
    (Layout::Studio, WindowLayout::Studio),
    (Layout::Custom, WindowLayout::Custom),
];

fn key(layout: Layout) -> Option<WindowLayout> {
    LAYOUTS.iter().find(|(l, _)| *l == layout).map(|p| p.1)
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Policy {
    unlocked: bool,
    remember_sizes: bool,
    remember_position: bool,
    snap: u8,
    scale: u16,
    font: u8,
}

impl Policy {
    fn new(p: &Preferences) -> Self {
        let a = &p.appearance;
        Self {
            unlocked: a.allow_resize,
            remember_sizes: p.remember_sizes,
            remember_position: p.remember_position,
            snap: if p.snap_edges { p.snap_distance } else { 0 },
            scale: a.scale,
            font: a.ui.size.max(a.numbers.size).max(a.notation.size),
        }
    }

    fn minimum(self, layout: Layout) -> Size<Pixels> {
        let (w, h) = match layout {
            Layout::Widget => (342., 548.),
            Layout::Compact => (342., 254.),
            Layout::Wide => (520., 434.),
            Layout::BoardOnly => (342., 354.),
            Layout::Analysis => (372., 384.),
            Layout::Studio => (668., 522.),
            Layout::Custom => (342., 360.),
            Layout::Trainer => return layout.size(),
        };
        let extra = f32::from(self.font.saturating_sub(12));
        size(scaled(w + 5. * extra), scaled(h + 3. * extra))
    }

    fn target(self, layout: Layout, saved: Option<(u16, u16)>) -> Size<Pixels> {
        let wanted = match saved {
            Some((w, h)) if self.remember_sizes && layout != Layout::Trainer => {
                size(scaled(w.into()), scaled(h.into()))
            }
            _ => layout.size(),
        };
        bounded(wanted, self.minimum(layout), None)
    }

    fn snapshot(self, value: Size<Pixels>) -> (u16, u16) {
        let base = |v| (f32::from(v) * 100. / f32::from(self.scale)).round() as u16;
        (base(value.width), base(value.height))
    }
}

fn bounded(value: Size<Pixels>, minimum: Size<Pixels>, work: Option<Size<Pixels>>) -> Size<Pixels> {
    let mut result = size(
        value.width.max(minimum.width),
        value.height.max(minimum.height),
    );
    if let Some(maximum) = work.filter(|s| s.width > px(0.) && s.height > px(0.)) {
        result.width = result.width.min(maximum.width);
        result.height = result.height.min(maximum.height);
    }
    result
}

fn same(a: Size<Pixels>, b: Size<Pixels>) -> bool {
    (a.width - b.width).abs() <= px(1.) && (a.height - b.height).abs() <= px(1.)
}

/// Snap a moving interval to the closer work-area edge. Only clamp a distant
/// interval after moving has finished, so crossing to another display works.
pub(crate) fn snap_axis(
    start: i32,
    length: i32,
    low: i32,
    high: i32,
    distance: i32,
    clamp: bool,
) -> i32 {
    let last = high.saturating_sub(length).max(low);
    let edge = if start.abs_diff(low) <= start.abs_diff(last) {
        low
    } else {
        last
    };
    if start.abs_diff(edge) <= distance.max(0) as u32 {
        edge
    } else if clamp {
        start.clamp(low, last)
    } else {
        start
    }
}

pub(crate) fn configure(o: &mut WindowOptions, layout: Layout, cx: &App) {
    if layout == Layout::Trainer {
        return;
    }
    let policy = Policy::new(preferences::current(cx));
    let saved = key(layout).and_then(|k| preferences::store(cx).layout_size(k));
    if let Some(WindowBounds::Windowed(b)) = &mut o.window_bounds {
        let next = policy.target(layout, saved);
        b.origin.x += b.size.width - next.width;
        b.origin.y += (b.size.height - next.height) * 0.5;
        b.size = next;
    }
    preferences::restore(o, layout, cx);
    if let Some(display) = cx.displays().iter().find(|d| Some(d.id()) == o.display_id)
        && let Some(WindowBounds::Windowed(b)) = &mut o.window_bounds
    {
        let screen = display.visible_bounds();
        b.size = bounded(b.size, policy.minimum(layout), Some(screen.size));
        b.origin.x = b
            .origin
            .x
            .min(screen.right() - b.size.width)
            .max(screen.origin.x);
        b.origin.y = b
            .origin
            .y
            .min(screen.bottom() - b.size.height)
            .max(screen.origin.y);
    }
}

pub(crate) struct Frame {
    academy: bool,
    layout: Layout,
    policy: Policy,
    sizes: HashMap<Layout, (u16, u16)>,
    bounds: Bounds<Pixels>,
    dpi: f32,
    work: Option<Size<Pixels>>,
    // A native resize is asynchronous on both platforms. Do not copy the
    // outgoing layout's dimensions into the incoming layout during the switch.
    pending: Option<(Size<Pixels>, Instant)>,
    settle: Instant,
    #[cfg(unix)]
    geometry_generation: u64,
    #[cfg(unix)]
    query: Option<Receiver<Option<x11::Geometry>>>,
}

#[cfg(any(unix, test))]
#[derive(Clone, Copy, PartialEq, Eq)]
struct GeometryStamp<W> {
    window: W,
    generation: u64,
}

#[cfg(any(unix, test))]
impl<W: PartialEq> GeometryStamp<W> {
    fn is_current(&self, window: W, generation: u64) -> bool {
        self.window == window && self.generation == generation
    }
}

impl Frame {
    fn sizes(cx: &App) -> HashMap<Layout, (u16, u16)> {
        let store = preferences::store(cx);
        LAYOUTS
            .into_iter()
            .filter_map(|(l, k)| store.layout_size(k).map(|s| (l, s)))
            .collect()
    }

    pub(crate) fn new(layout: Layout, window: &mut Window, cx: &mut Context<Workbench>) -> Self {
        let policy = Policy::new(preferences::current(cx));
        let mut frame = Self {
            academy: false,
            layout,
            policy,
            sizes: Self::sizes(cx),
            bounds: window.bounds(),
            dpi: window.scale_factor(),
            work: window.display(cx).map(|d| d.visible_bounds().size),
            pending: None,
            settle: Instant::now(),
            #[cfg(unix)]
            geometry_generation: 0,
            #[cfg(unix)]
            query: None,
        };
        frame.apply(window, window.viewport_size());
        #[cfg(windows)]
        if layout != Layout::Trainer
            && let Some(origin) = preferences::store(cx).position()
            && cx.displays().iter().any(|d| {
                d.bounds()
                    .contains(&point(px(origin.0 as f32), px(origin.1 as f32)))
            })
        {
            platform::restore_client(window, origin);
        }
        cx.observe_window_bounds(window, |s, w, cx| s.frame.changed(w, cx))
            .detach();
        frame
    }

    fn unlocked(&self) -> bool {
        self.layout != Layout::Trainer && self.policy.unlocked
    }

    fn apply(&mut self, w: &mut Window, wanted: Size<Pixels>) {
        #[cfg(unix)]
        {
            self.geometry_generation += 1;
        }
        let min = self.policy.minimum(self.layout);
        let work = if self.layout == Layout::Trainer && !self.academy {
            None
        } else {
            self.work
        };
        let target = bounded(wanted, min, work);
        let minimum = bounded(min, min, work);
        platform::limits(
            w,
            minimum,
            (!self.unlocked()).then_some(target),
            self.policy.snap,
        );
        // A rapid A → B → A may arrive before the first native resize. Queue
        // the final request even if the current viewport still looks like A.
        if self.pending.is_some() || !same(target, w.viewport_size()) {
            self.pending = Some((target, Instant::now()));
            w.resize(target);
        }
        self.settle = Instant::now() + Duration::from_millis(100);
    }

    pub(crate) fn academy(&mut self, open: bool, w: &mut Window) {
        self.academy = open;
        self.switch(Layout::Trainer, w);
    }

    pub(crate) fn switch(&mut self, layout: Layout, w: &mut Window) {
        self.layout = layout;
        let target = if layout == Layout::Trainer && self.academy {
            size(scaled(944.), scaled(660.))
        } else {
            self.policy.target(layout, self.sizes.get(&layout).copied())
        };
        self.apply(w, target);
    }

    fn changed(&mut self, w: &Window, cx: &mut App) {
        #[cfg(unix)]
        {
            self.geometry_generation += 1;
        }
        if !preferences::installed(cx)
            || !w.visibility().is_visible()
            || w.is_maximized()
            || w.is_fullscreen()
        {
            return;
        }
        let old = self.bounds;
        self.bounds = w.bounds();
        self.settle = Instant::now() + Duration::from_millis(140);
        if self.layout != Layout::Trainer && self.policy.remember_position {
            preferences::save_position(w, cx);
        }
        if let Some((target, _)) = self.pending {
            if same(target, w.viewport_size()) {
                self.pending = None;
            }
            return;
        }
        if !self.unlocked()
            || !self.policy.remember_sizes
            || self.dpi != w.scale_factor()
            || old.size == self.bounds.size
        {
            return;
        }
        let actual = w.viewport_size();
        if !same(
            actual,
            bounded(actual, self.policy.minimum(self.layout), self.work),
        ) {
            return;
        }
        if let Some(key) = key(self.layout) {
            let size = self.policy.snapshot(actual);
            self.sizes.insert(self.layout, size);
            if preferences::store(cx).layout_size(key) != Some(size) {
                preferences::operation(cx, |store| store.set_layout_size(key, size));
            }
        }
    }

    pub(crate) fn poll(&mut self, layout: Layout, w: &mut Window, cx: &mut App) {
        if !preferences::installed(cx)
            || !w.visibility().is_visible()
            || w.is_fullscreen()
            || w.is_maximized()
        {
            #[cfg(unix)]
            {
                self.geometry_generation += 1;
            }
            return;
        }
        let next = Policy::new(preferences::current(cx));
        if self.policy != next || self.dpi != w.scale_factor() || self.layout != layout {
            let adjust = self.policy.scale != next.scale
                || self.layout != layout
                || self.policy.remember_sizes != next.remember_sizes;
            if self.policy.remember_sizes != next.remember_sizes {
                self.sizes = Self::sizes(cx);
            }
            self.policy = next;
            self.dpi = w.scale_factor();
            self.work = w.display(cx).map(|d| d.visible_bounds().size);
            if adjust {
                self.switch(layout, w);
            } else {
                self.apply(w, w.viewport_size());
            }
            if layout != Layout::Trainer {
                preferences::save_position(w, cx);
            }
        }
        let now = Instant::now();
        if let Some((target, since)) = self.pending {
            if !same(target, w.viewport_size()) && since.elapsed() < Duration::from_millis(800) {
                return;
            }
            self.pending = None;
        }
        #[cfg(unix)]
        let work = self.poll_geometry(w, cx, now);
        #[cfg(windows)]
        let work = {
            if now < self.settle {
                return;
            }
            self.settle = now + Duration::from_secs(2);
            platform::settle(w, self.policy.snap)
        };
        if work.is_none() {
            return;
        }
        if self.layout != Layout::Trainer && self.policy.remember_position {
            preferences::save_position(w, cx);
        }
        if self.work != work {
            self.work = work;
            self.apply(w, w.viewport_size());
        }
    }

    #[cfg(unix)]
    fn poll_geometry(&mut self, w: &Window, cx: &mut App, now: Instant) -> Option<Size<Pixels>> {
        let window = w.window_handle().window_id();
        if let Some(query) = &self.query {
            let result = match query.try_recv() {
                Ok(result) => result,
                Err(TryRecvError::Disconnected) => None,
                Err(TryRecvError::Empty) => return None,
            };
            self.query = None;
            if let Some(result) = result
                && result.stamp.is_current(window, self.geometry_generation)
                && w.bounds() == self.bounds
            {
                return Some(result.apply());
            }
        }
        if now >= self.settle {
            self.settle = now + Duration::from_secs(2);
            let id = x11::xid(w)?;
            let scale = w.scale_factor();
            let distance = self.policy.snap;
            let stamp = GeometryStamp {
                window,
                generation: self.geometry_generation,
            };
            let (sender, receiver) = mpsc::channel();
            self.query = Some(receiver);
            cx.background_spawn(async move {
                let _ = sender.send(x11::Geometry::query(stamp, id, scale, distance));
            })
            .detach();
        }
        None
    }
}

#[cfg(unix)]
mod x11 {
    use super::*;
    use crate::platform::{Monitor, Rect};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConfigureWindowAux, ConnectionExt as _},
        rust_connection::RustConnection,
    };

    pub(super) fn xid(w: &Window) -> Option<u32> {
        match HasWindowHandle::window_handle(w).ok()?.as_raw() {
            RawWindowHandle::Xcb(h) => Some(h.window.get()),
            RawWindowHandle::Xlib(h) => u32::try_from(h.window).ok(),
            _ => None,
        }
    }

    fn work_rect(conn: &RustConnection, monitor: Monitor) -> Option<Rect> {
        let property = |name: &[u8], offset, len| {
            let atom = conn.intern_atom(true, name).ok()?.reply().ok()?.atom;
            let reply = conn
                .get_property(false, monitor.root, atom, AtomEnum::CARDINAL, offset, len)
                .ok()?
                .reply()
                .ok()?;
            Some(reply.value32()?.collect::<Vec<_>>())
        };
        let desktop = property(b"_NET_CURRENT_DESKTOP", 0, 1)
            .and_then(|v| v.first().copied())
            .unwrap_or(0);
        let values = property(b"_NET_WORKAREA", desktop.checked_mul(4)?, 4)?;
        let [x, y, width, height] = *values.as_slice() else {
            return None;
        };
        let screen = monitor.rect;
        let left = screen.x.max(x as i32);
        let top = screen.y.max(y as i32);
        let right =
            (screen.x + screen.width).min((x as i32).checked_add(i32::try_from(width).ok()?)?);
        let bottom =
            (screen.y + screen.height).min((y as i32).checked_add(i32::try_from(height).ok()?)?);
        (left < right && top < bottom).then(|| Rect {
            x: left,
            y: top,
            width: right - left,
            height: bottom - top,
        })
    }

    fn logical(rect: Rect, scale: f32) -> Bounds<Pixels> {
        let px = |n: i32| px(n as f32 / scale);
        Bounds::new(
            point(px(rect.x), px(rect.y)),
            size(px(rect.width), px(rect.height)),
        )
    }

    pub(super) fn work_bounds(id: u32, scale: f32) -> Option<Bounds<Pixels>> {
        let conn = platform::connect().ok()?;
        let monitor = platform::notification_monitor(&conn, id)?;
        Some(logical(
            work_rect(&conn, monitor).unwrap_or(monitor.rect),
            scale,
        ))
    }

    pub(super) struct Geometry {
        pub(super) stamp: GeometryStamp<WindowId>,
        conn: RustConnection,
        id: u32,
        work: Size<Pixels>,
        move_to: Option<(i32, i32)>,
    }

    impl Geometry {
        pub(super) fn query(
            stamp: GeometryStamp<WindowId>,
            id: u32,
            scale: f32,
            distance: u8,
        ) -> Option<Self> {
            let conn = platform::connect().ok()?;
            let monitor = platform::notification_monitor(&conn, id)?;
            let work = work_rect(&conn, monitor).unwrap_or(monitor.rect);
            let window = conn.get_geometry(id).ok()?.reply().ok()?;
            let origin = conn
                .translate_coordinates(id, monitor.root, 0, 0)
                .ok()?
                .reply()
                .ok()?;
            if !origin.same_screen {
                return None;
            }
            let (x, y) = (i32::from(origin.dst_x), i32::from(origin.dst_y));
            let distance = (f32::from(distance) * scale).round() as i32;
            let snapped_x = snap_axis(
                x,
                window.width.into(),
                work.x,
                work.x + work.width,
                distance,
                true,
            );
            let snapped_y = snap_axis(
                y,
                window.height.into(),
                work.y,
                work.y + work.height,
                distance,
                true,
            );
            let move_to = (x != snapped_x || y != snapped_y).then_some((snapped_x, snapped_y));
            Some(Self {
                stamp,
                conn,
                id,
                work: logical(work, scale).size,
                move_to,
            })
        }

        pub(super) fn apply(self) -> Size<Pixels> {
            if let Some((x, y)) = self.move_to {
                let _ = self
                    .conn
                    .configure_window(self.id, &ConfigureWindowAux::new().x(x).y(y));
                let _ = self.conn.flush();
            }
            self.work
        }
    }
}

/// Windows handles all eight resize directions in native hit testing.
#[cfg(windows)]
pub(crate) fn edges(_: Layout, _: &App) -> Div {
    div().absolute()
}

#[cfg(target_os = "linux")]
pub(crate) fn edges(layout: Layout, cx: &App) -> Div {
    use CursorStyle::*;
    use ResizeEdge::*;
    let layer = div().absolute().top_0().left_0();
    if layout == Layout::Trainer || !preferences::current(cx).appearance.allow_resize {
        return layer;
    }
    let edge = |direction, cursor| {
        div().absolute().occlude().cursor(cursor).on_mouse_down(
            MouseButton::Left,
            move |_, w, cx| {
                cx.stop_propagation();
                w.start_window_resize(direction);
            },
        )
    };
    let line = px(4.);
    let corner = px(9.);
    layer
        .size_full()
        .child(
            edge(Left, ResizeLeftRight)
                .left_0()
                .top(corner)
                .bottom(corner)
                .w(line),
        )
        .child(
            edge(Right, ResizeLeftRight)
                .right_0()
                .top(corner)
                .bottom(corner)
                .w(line),
        )
        .child(
            edge(Top, ResizeUpDown)
                .top_0()
                .left(corner)
                .right(corner)
                .h(line),
        )
        .child(
            edge(Bottom, ResizeUpDown)
                .bottom_0()
                .left(corner)
                .right(corner)
                .h(line),
        )
        .child(
            edge(TopLeft, ResizeUpLeftDownRight)
                .left_0()
                .top_0()
                .size(corner),
        )
        .child(
            edge(BottomRight, ResizeUpLeftDownRight)
                .right_0()
                .bottom_0()
                .size(corner),
        )
        .child(
            edge(TopRight, ResizeUpRightDownLeft)
                .right_0()
                .top_0()
                .size(corner),
        )
        .child(
            edge(BottomLeft, ResizeUpRightDownLeft)
                .left_0()
                .bottom_0()
                .size(corner),
        )
}

#[cfg(test)]
mod tests {
    use super::{GeometryStamp, LAYOUTS, Layout, Policy, Preferences, bounded, key, snap_axis};

    #[test]
    fn geometry_reply_is_discarded_after_a_move_resize_or_window_change() {
        let reply = GeometryStamp {
            window: 10,
            generation: 7,
        };
        assert!(reply.is_current(10, 7));
        assert!(!reply.is_current(10, 8));
        assert!(!reply.is_current(11, 7));
    }
    use gpui::{px, size};

    #[test]
    fn snap_uses_work_area_edges_and_allows_crossing_between_displays() {
        let moving = |x| snap_axis(x, 342, -1920, 0, 12, false);
        assert_eq!(moving(-1908), -1920);
        assert_eq!(moving(-1907), -1907);
        assert_eq!(moving(-354), -342);
        assert_eq!(moving(-330), -342);
        assert_eq!(moving(-180), -180);
        assert_eq!(snap_axis(-1908, 342, -1920, 0, 0, true), -1908);
        assert_eq!(snap_axis(-1920, 342, 0, 1920, 12, true), 0);
        assert_eq!(snap_axis(2000, 820, 20, 800, 0, true), 20);
        assert_eq!(snap_axis(2000, 342, 20, 800, 0, true), 458);
    }

    #[test]
    fn per_layout_minimum_scales_with_font_and_preserves_a_fixed_trainer() {
        let prefs = Preferences::default();
        let rules = Policy::new(&prefs);
        assert!(!rules.unlocked);
        for (layout, slot) in LAYOUTS {
            assert_eq!(key(layout), Some(slot));
            let min = rules.minimum(layout);
            assert_eq!(rules.target(layout, Some((64, 64))), min);
            assert_eq!(rules.target(layout, None), layout.size());
            assert!(Policy { font: 24, ..rules }.minimum(layout).width > min.width);
        }
        assert_eq!(key(Layout::Trainer), None);
        assert_eq!(
            rules.target(Layout::Trainer, Some((800, 875))),
            Layout::Trainer.size()
        );
        assert_eq!(
            rules.target(Layout::Widget, Some((411, 703))),
            size(px(411.), px(703.))
        );
        assert_eq!(
            Policy {
                remember_sizes: false,
                ..rules
            }
            .target(Layout::Widget, Some((411, 703))),
            Layout::Widget.size()
        );
    }

    #[test]
    fn saved_size_ignores_dpi_and_is_bounded_again_on_small_displays() {
        let rules = Policy {
            scale: 125,
            ..Policy::new(&Preferences::default())
        };
        assert_eq!(rules.snapshot(size(px(542.5), px(875.))), (434, 700));
        let screen = size(px(620.), px(480.));
        assert_eq!(
            bounded(
                Layout::Studio.size(),
                rules.minimum(Layout::Studio),
                Some(screen)
            ),
            screen
        );
    }
}
