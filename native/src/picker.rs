use crate::{
    board::to_image,
    frames::Region,
    platform::{self, Monitor},
    theme::UI,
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
    anchor: Option<Point<Pixels>>,
    cursor: Point<Pixels>,
    monitor: Monitor,
    choice: Sender<Region>,
}

pub fn open(monitor: Monitor, rgba: Vec<u8>, cx: &mut App) -> Receiver<Region> {
    let (choice, rx) = mpsc::channel();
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
    cx.open_window(options, move |window, cx| {
        platform::topmost(window, Some(monitor.bounds));
        window.activate_window();
        cx.new(|cx| {
            let focus = cx.focus_handle();
            focus.focus(window, cx);
            Picker {
                picture,
                monitor,
                focus,
                anchor: None,
                cursor: Point::default(),
                choice,
            }
        })
    })
    .detach();
    rx
}

fn square(start: (f32, f32), end: (f32, f32), width: usize, height: usize) -> Region {
    let (x, y) = (
        start.0.round().clamp(0., width as f32) as usize,
        start.1.round().clamp(0., height as f32) as usize,
    );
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

impl Picker {
    pub fn finish(
        &mut self,
        start: Point<Pixels>,
        end: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.anchor = Some(start);
        self.cursor = end;
        let scale = f32::from(window.viewport_size().width) / self.monitor.width() as f32;
        if let Some(a) = self.area(window)
            && a.side as f32 * scale >= 180.
        {
            let _ = self.choice.send(a);
            window.remove_window();
        } else {
            self.anchor = None;
            cx.notify();
        }
    }

    fn area(&self, window: &Window) -> Option<Region> {
        let size = window.viewport_size();
        let physical = |p: Point<Pixels>| {
            (
                f32::from(p.x) / f32::from(size.width) * self.monitor.width() as f32,
                f32::from(p.y) / f32::from(size.height) * self.monitor.height() as f32,
            )
        };
        Some(square(
            physical(self.anchor?),
            physical(self.cursor),
            self.monitor.width(),
            self.monitor.height(),
        ))
    }
}

impl Render for Picker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let area = self.area(window);
        let scale = f32::from(window.viewport_size().width) / self.monitor.width() as f32;
        let msg = match area {
            Some(a) => {
                let size = tr_format("capture.size", &[("side", &a.side.to_string())]);
                tr_format("capture.release", &[("size", &size)])
            }
            None => tr("capture.select").to_owned(),
        };
        div()
            .size_full()
            .relative()
            .track_focus(&self.focus)
            .cursor(CursorStyle::Crosshair)
            .child(img(self.picture.clone()).size_full())
            .child(
                div()
                    .absolute()
                    .top(px(12.))
                    .left(px(16.))
                    .px(px(14.))
                    .py(px(8.))
                    .font_family(UI)
                    .text_size(px(14.))
                    .bg(rgb(0x191c20))
                    .text_color(rgb(0xf4f3ed))
                    .child(msg),
            )
            .when_some(area, |d, a| {
                d.child(
                    div()
                        .absolute()
                        .left(px(a.x as f32 * scale))
                        .top(px(a.y as f32 * scale))
                        .size(px(a.side as f32 * scale))
                        .border_2()
                        .border_color(rgb(0x91c3ff))
                        .bg(rgba(0x91c3ff18)),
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
                cx.listener(|s, e: &MouseDownEvent, _, cx| {
                    s.anchor = Some(e.position);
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
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e: &MouseUpEvent, w, cx| {
                    if let Some(start) = s.anchor {
                        s.finish(start, e.position, w, cx);
                    }
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::square;
    #[test]
    fn drag_both_ways_and_clamp() {
        let a = square((120., 140.), (900., 920.), 1920, 1080);
        assert_eq!(a, square((900., 920.), (120., 140.), 1920, 1080));
        assert_eq!(a.side, 780);
        assert_eq!(square((1800., 100.), (2400., 900.), 1920, 1080).side, 120);
    }
}
