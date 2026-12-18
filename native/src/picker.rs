use crate::{
    board::to_image,
    frames::Region,
    platform::{self, Monitor},
    preferences,
    theme::{self, scaled},
};
use gazchess_i18n::{tr, tr_format};
use gpui::{prelude::*, *};
use std::sync::{
    Arc,
    mpsc::{self, Receiver, Sender},
};

pub struct Picker {
    picture: Arc<RenderImage>,
    focus: FocusHandle,
    anchor: Option<(Point<Pixels>, Size<Pixels>)>,
    cursor: Point<Pixels>,
    monitor: Monitor,
    choice: Sender<Region>,
}

#[derive(Default)]
struct PickerState {
    generation: u64,
    pending: Option<Task<gpui::Result<WindowHandle<Picker>>>>,
    window: Option<AnyWindowHandle>,
}

impl Global for PickerState {}

impl PickerState {
    fn invalidate(&mut self) -> Option<AnyWindowHandle> {
        self.generation += 1;
        self.pending = None;
        self.window.take()
    }

    fn identify(&mut self, generation: u64, window: AnyWindowHandle) -> bool {
        if !self.is_current(generation) {
            return false;
        }
        self.window = Some(window);
        true
    }

    fn is_current(&self, generation: u64) -> bool {
        self.generation == generation
    }
}

pub(crate) fn cancel(cx: &mut App) {
    if cx.has_global::<PickerState>()
        && let Some(window) = cx.global_mut::<PickerState>().invalidate()
    {
        let _ = window.update(cx, |_, w, _| w.remove_window());
    }
}

pub fn open(monitor: Monitor, rgba: Vec<u8>, cx: &mut App) -> Receiver<Region> {
    let (choice, rx) = mpsc::channel();
    // A monitor can be disconnected between preview and selection. Never
    // stretch a stale buffer over a different display, even for one frame.
    if rgba.is_empty()
        || monitor
            .width()
            .checked_mul(monitor.height())
            .and_then(|n| n.checked_mul(4))
            != Some(rgba.len())
    {
        return rx;
    }
    if !cx.has_global::<PickerState>() {
        cx.set_global(PickerState::default());
        cx.on_window_closed(|cx, id| {
            let state = cx.global_mut::<PickerState>();
            if state.window.is_some_and(|window| window.window_id() == id) {
                state.invalidate();
            }
        })
        .detach();
    }
    cancel(cx);
    let generation = cx.global::<PickerState>().generation;
    let picture = to_image(rgba, monitor.width() as u32, monitor.height() as u32);
    let options = WindowOptions {
        #[cfg(target_os = "linux")]
        window_bounds: Some(WindowBounds::Windowed(monitor.bounds)),
        #[cfg(target_os = "linux")]
        display_id: Some(monitor.display),
        titlebar: None,
        kind: WindowKind::PopUp,
        is_resizable: false,
        is_minimizable: false,
        is_movable: false,
        ..Default::default()
    };
    let task = crate::privacy::open(cx, options, move |window, cx| {
        let current = cx
            .global_mut::<PickerState>()
            .identify(generation, window.window_handle());
        if current {
            platform::topmost(window, Some(monitor.bounds));
            window.activate_window();
        } else {
            window.remove_window();
        }
        cx.new(|cx| {
            let focus = cx.focus_handle();
            if current {
                focus.focus(window, cx);
            }
            Picker {
                picture,
                monitor,
                focus,
                anchor: None,
                cursor: Point::default(),
                choice,
            }
        })
    });
    cx.global_mut::<PickerState>().pending = Some(task);
    rx
}

fn square(start: (f32, f32), end: (f32, f32), width: usize, height: usize) -> Region {
    let clamp = |p: (f32, f32)| (p.0.clamp(0., width as f32), p.1.clamp(0., height as f32));
    let (start, end) = (clamp(start), clamp(end));
    let (x, y) = (start.0.round() as usize, start.1.round() as usize);
    let (dx, dy) = (end.0 - start.0, end.1 - start.1);
    let side = (dx.abs().max(dy.abs()).round() as usize)
        .min(if dx < 0. { x } else { width - x })
        .min(if dy < 0. { y } else { height - y });
    Region {
        x: if dx < 0. { x - side } else { x },
        y: if dy < 0. { y - side } else { y },
        side,
    }
}

// Both the pointer and the frame live in logical viewport pixels. Map each
// axis separately: fractional DPI may round the window size by one pixel.
// The application's font/spacing zoom must never change the selected pixels.
#[derive(Clone, Copy)]
struct Projection {
    width: usize,
    height: usize,
    dx: Pixels,
    dy: Pixels,
}

impl Projection {
    fn new(view: Size<Pixels>, width: usize, height: usize) -> Option<Self> {
        if width == 0 || height == 0 || view.width <= px(0.) || view.height <= px(0.) {
            return None;
        }
        Some(Self {
            width,
            height,
            dx: view.width / width as f32,
            dy: view.height / height as f32,
        })
    }

    fn area(self, start: Point<Pixels>, end: Point<Pixels>) -> Region {
        let physical = |p: Point<Pixels>| (p.x / self.dx, p.y / self.dy);
        square(physical(start), physical(end), self.width, self.height)
    }

    fn bounds(self, area: Region) -> Bounds<Pixels> {
        Bounds::new(
            point(self.dx * area.x as f32, self.dy * area.y as f32),
            size(self.dx * area.side as f32, self.dy * area.side as f32),
        )
    }
}

impl Picker {
    fn projection(&self, window: &Window) -> Option<Projection> {
        Projection::new(
            window.viewport_size(),
            self.monitor.width(),
            self.monitor.height(),
        )
    }

    pub fn finish(
        &mut self,
        start: Point<Pixels>,
        end: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.anchor = None;
        if let Some(projection) = self.projection(window)
            && let a = projection.area(start, end)
            && projection.bounds(a).size.width >= px(180.)
        {
            let _ = self.choice.send(a);
            window.remove_window();
        } else {
            cx.notify();
        }
    }

    fn release(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if let Some((start, viewport)) = self.anchor.take() {
            if w.viewport_size() == viewport {
                self.finish(start, e.position, w, cx);
            } else {
                cx.notify();
            }
        }
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = window.viewport_size();
        let projection = self.projection(window);
        let area = projection
            .zip(self.anchor)
            .filter(|(_, (_, viewport))| *viewport == view)
            .map(|(p, (start, _))| p.area(start, self.cursor));
        let frame = projection.zip(area).map(|(p, a)| p.bounds(a));
        let (family, size, weight) = theme::font(0, 14.);
        let t = preferences::theme(cx);
        let inset = scaled(12.).min(view.width.min(view.height) / 8.);
        let bottom = frame.is_some_and(|b| b.origin.y < view.height - b.bottom());
        let msg = match area {
            Some(a) => {
                let size = tr_format("capture.size", &[("side", &a.side.to_string())]);
                tr_format("capture.release", &[("size", &size)])
            }
            None if self.monitor.is_window() => tr("capture.select").to_owned(),
            None => {
                let display = tr_format(
                    "capture.screen",
                    &[("number", &self.monitor.number.to_string())],
                );
                format!(
                    "{display} · {} × {} · {}",
                    self.monitor.width(),
                    self.monitor.height(),
                    tr("capture.select")
                )
            }
        };
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .track_focus(&self.focus)
            .cursor(CursorStyle::Crosshair)
            .child(img(self.picture.clone()).size_full())
            .child(
                div()
                    .absolute()
                    .when(bottom, |d| d.bottom(inset))
                    .when(!bottom, |d| d.top(inset))
                    .left(inset)
                    .max_w(view.width - inset * 2.)
                    .px(scaled(14.))
                    .py(scaled(8.))
                    .font_family(family)
                    .font_weight(weight)
                    .text_size(size)
                    .line_height(size * 1.3)
                    .bg(rgb(t.chrome))
                    .text_color(rgb(t.text))
                    .child(msg),
            )
            .when_some(frame, |d, b| {
                d.child(
                    div()
                        .absolute()
                        .left(b.origin.x)
                        .top(b.origin.y)
                        .w(b.size.width)
                        .h(b.size.height)
                        .border(scaled(2.))
                        .border_color(rgb(t.accent))
                        .bg(rgba(t.accent << 8 | 0x18)),
                )
            })
            .on_key_down(cx.listener(|_, e: &KeyDownEvent, w, _| {
                if e.keystroke.key == "escape" {
                    w.remove_window()
                }
            }))
            .on_mouse_down(MouseButton::Right, |_, w, _| w.remove_window())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    s.anchor = Some((e.position, w.viewport_size()));
                    s.cursor = e.position;
                    cx.notify();
                }),
            )
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if s.anchor.is_some() {
                    s.cursor = e.position;
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::release))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::release))
    }
}

#[cfg(test)]
mod tests {
    use super::{PickerState, Projection, Region, Task, point, px, size, square};

    #[test]
    fn cancel_drops_pending_open_and_invalidates_only_old_generations() {
        let mut state = PickerState::default();
        let first = state.generation;
        state.pending = Some(Task::ready(Err(std::io::Error::other("test open").into())));
        assert!(state.is_current(first));
        assert!(state.invalidate().is_none());
        assert!(state.pending.is_none());
        let next = state.generation;
        assert!(!state.is_current(first));
        assert!(state.is_current(next));
        state.invalidate();
        assert!(!state.is_current(next));
    }

    #[test]
    fn fractional_dpi_round_trips_the_selected_physical_pixels() {
        let p = Projection::new(size(px(1365.), px(768.)), 2048, 1152).unwrap();
        let a = Region {
            x: 1348,
            y: 452,
            side: 700,
        };
        let frame = p.bounds(a);
        assert_eq!(p.area(frame.origin, frame.bottom_right()), a);
        assert_eq!(p.area(frame.bottom_right(), frame.origin), a);
        assert!((frame.right() - px(1365.)).abs() < px(0.001));
        assert!((frame.bottom() - px(768.)).abs() < px(0.001));
    }

    #[test]
    fn offscreen_pointer_is_clamped_and_zero_view_is_ignored() {
        let p = Projection::new(size(px(960.), px(540.)), 1920, 1080).unwrap();
        let outside = point(px(-200.), px(-300.));
        let inside = point(px(150.), px(150.));
        let top_left = Region {
            x: 0,
            y: 0,
            side: 300,
        };
        assert_eq!(p.area(outside, inside), top_left);
        assert_eq!(p.area(inside, outside), top_left);
        assert_eq!(p.area(outside, point(px(-50.), px(-20.))).side, 0);
        assert!(Projection::new(size(px(960.), px(0.)), 1920, 1080).is_none());
        assert!(Projection::new(size(px(960.), px(540.)), 0, 1080).is_none());
    }

    #[test]
    fn drag_both_ways_and_clamp() {
        let a = square((120., 140.), (900., 920.), 1920, 1080);
        assert_eq!(a, square((900., 920.), (120., 140.), 1920, 1080));
        assert_eq!(a.side, 780);
        assert_eq!(square((1800., 100.), (2400., 900.), 1920, 1080).side, 120);
    }
}
