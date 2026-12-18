//! GPUI popup for XEmbed. A panel sends physical coordinates in the root
//! window, while GPUI display bounds use logical pixels.
use super::super::{Action, ITEMS, tr};
use crate::{platform, preferences};
use gpui::{prelude::*, *};
use std::sync::mpsc::Sender;

struct Menu {
    selected: usize,
    send: Sender<Action>,
    focus: FocusHandle,
}

pub(super) fn open(x: i16, y: i16, scale: f32, send: Sender<Action>, cx: &mut App) {
    if cx.windows().iter().any(|w| w.downcast::<Menu>().is_some()) {
        return;
    }
    let cursor = point(px(f32::from(x) / scale), px(f32::from(y) / scale));
    let Some(display) = cx
        .displays()
        .into_iter()
        .find(|display| display.bounds().contains(&cursor))
        .or_else(|| cx.primary_display())
    else {
        return;
    };
    let frame = display.visible_bounds();
    let size = size(px(252.), px(10. + 30. * ITEMS.len() as f32));
    let origin = point(
        cursor.x.min(frame.right() - size.width).max(frame.left()),
        cursor.y.min(frame.bottom() - size.height).max(frame.top()),
    );
    let bounds = Bounds::new(origin, size);
    let options = WindowOptions {
        titlebar: None,
        kind: WindowKind::PopUp,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        display_id: Some(display.id()),
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        ..Default::default()
    };
    crate::privacy::open(cx, options, move |w, cx| {
        platform::topmost(w, Some(bounds));
        cx.new(|cx| {
            let focus = cx.focus_handle();
            focus.focus(w, cx);
            // Override-redirect popups aren't managed by the window manager.
            // GPUI may draw its first frame before the X server maps it.
            cx.spawn_in(w, async move |menu, cx| {
                for _ in 0..15 {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(32))
                        .await;
                    let done = menu.update_in(cx, |_, w, _| super::focus_popup(w));
                    if !matches!(done, Ok(false)) {
                        break;
                    }
                }
            })
            .detach();
            cx.observe_window_activation(w, |_, w, _| {
                if !w.is_window_active() {
                    w.remove_window();
                }
            })
            .detach();
            Menu {
                selected: 0,
                focus,
                send,
            }
        })
    })
    .detach();
}

impl Menu {
    fn select(&self, index: usize, w: &mut Window) {
        let _ = self.send.send(ITEMS[index].0);
        w.remove_window();
    }
    fn key(&mut self, ev: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let n = ITEMS.len();
        match ev.keystroke.key.as_str() {
            "escape" => w.remove_window(),
            "up" => self.selected = (self.selected + n - 1) % n,
            "down" => self.selected = (self.selected + 1) % n,
            "home" => self.selected = 0,
            "end" => self.selected = n - 1,
            "enter" | "space" => self.select(self.selected, w),
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }
}
impl Render for Menu {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = preferences::theme(cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .p(px(4.))
            .border_1()
            .border_color(rgb(t.rule))
            .bg(rgb(t.editor))
            .font_family(crate::theme::UI)
            .text_size(px(13.))
            .text_color(rgb(t.text))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .children(ITEMS.iter().enumerate().map(|(i, (_, key))| {
                div()
                    .id(*key)
                    .h(px(30.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px(px(10.))
                    .rounded(px(3.))
                    .cursor_pointer()
                    .when(i == self.selected, |d| d.bg(rgb(t.selected)))
                    .hover(|d| d.bg(rgb(t.selected)).text_color(rgb(t.accent)))
                    .on_click(cx.listener(move |menu, _, w, _| menu.select(i, w)))
                    .child(tr(key))
            }))
    }
}
