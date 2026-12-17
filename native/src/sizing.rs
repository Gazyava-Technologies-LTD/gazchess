//! Per-layout client sizes are stored at 100% UI scale. GPUI handles device
//! scale; only the native window manager APIs operate in physical coordinates.
use crate::{Layout, Workbench, platform, preferences, theme::scaled};
use gazchess_settings::{Preferences, WindowLayout};
use gpui::{prelude::*, *};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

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
        if now < self.settle {
            return;
        }
        self.settle = now + Duration::from_secs(2);
        let work = platform::settle(w, self.policy.snap);
        if work.is_some() && self.layout != Layout::Trainer && self.policy.remember_position {
            preferences::save_position(w, cx);
        }
        if work.is_some() && self.work != work {
            self.work = work;
            self.apply(w, w.viewport_size());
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
    use super::{LAYOUTS, Layout, Policy, Preferences, bounded, key, snap_axis};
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
