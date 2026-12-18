//! A schematic preview uses the same dimensions, order and palette as the widget.
//! Dragging and resizing never start a session, engine, or screen capture.
use super::*;
use gazchess_palette::Role;
use std::cell::Cell;

fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.))
        .flex_shrink_0()
}
fn column() -> Div {
    div().flex().flex_col()
}

fn button(action: Action, enabled: bool, primary: bool, cx: &mut Context<Editor>) -> Stateful<Div> {
    let t = theme(cx);
    let enabled =
        enabled && (cx.global::<State>().pending.is_none() || matches!(action, Action::Close));
    let bg = if !enabled {
        t.editor
    } else if primary {
        t.selected
    } else {
        t.color(Role::Button)
    };
    row()
        .id(SharedString::from(format!("layout-{action:?}")))
        .h(px(28.))
        .min_w(px(28.))
        .px(px(6.))
        .justify_center()
        .rounded(px(3.))
        .whitespace_nowrap()
        .overflow_hidden()
        .bg(rgb(bg))
        .border_1()
        .border_color(rgb(if enabled && primary { t.accent } else { t.rule }))
        .text_color(rgb(if enabled {
            t.text
        } else {
            t.color(Role::Disabled)
        }))
        .when(enabled, |b| {
            b.cursor_pointer()
                .focusable()
                .tab_stop(true)
                .hover(move |d| d.bg(rgb(t.color(Role::Hover))).border_color(rgb(t.subtle)))
                .active(move |d| d.bg(rgb(t.color(Role::Pressed))))
                .focus_visible(move |d| d.border_2().border_color(rgb(t.color(Role::Focus))))
                .on_click(cx.listener(move |s, _, w, cx| s.act(action, w, cx)))
                .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
                    if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                        cx.stop_propagation();
                        if !e.is_held {
                            s.act(action, w, cx);
                        }
                    }
                }))
        })
}

#[derive(Clone, Copy)]
struct Drag {
    index: usize,
    block: Block,
}
struct HeightDrag {
    index: usize,
    height: u32,
    start: Cell<Pixels>,
}
struct Ghost(Option<Block>);
impl Render for Ghost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        div().when_some(self.0, |d, block| {
            d.px(px(10.))
                .py(px(6.))
                .rounded(px(3.))
                .border_1()
                .border_color(rgb(t.accent))
                .bg(rgb(t.selected))
                .text_color(rgb(t.text))
                .text_size(px(12.))
                .child(label(block.key()))
        })
    }
}

fn grip(t: Theme) -> Div {
    column().gap(px(3.)).w(px(14.)).children((0..3).map(|_| {
        row()
            .gap(px(3.))
            .children((0..2).map(|_| div().size(px(2.)).bg(rgb(t.subtle))))
    }))
}

fn height(i: usize, item: model::Row, cx: &mut Context<Editor>) -> Div {
    let (min, max) = item.block.limits();
    let t = theme(cx);
    let base = row().w(px(118.)).justify_center().font_family(MONO);
    if min == max {
        return base
            .text_color(rgb(t.subtle))
            .text_size(px(11.))
            .child(format!("{} · {}", min, label("fixed")));
    }
    let handle = row()
        .id(("layout-height", i))
        .w(px(54.))
        .h(px(28.))
        .justify_center()
        .rounded(px(2.))
        .text_color(rgb(t.accent))
        .child(item.height.to_string())
        .child(div().text_size(px(10.)).child("↔"))
        .when(cx.global::<State>().pending.is_none(), |knob| {
            knob.cursor(CursorStyle::ResizeLeftRight)
                .hover(move |d| d.bg(rgb(t.selected)))
                .on_drag(
                    HeightDrag {
                        index: i,
                        height: item.height,
                        start: Cell::default(),
                    },
                    |drag, _, w, cx| {
                        drag.start.set(w.mouse_position().x);
                        cx.new(|_| Ghost(None))
                    },
                )
                .on_drag_move(cx.listener(move |s, e: &DragMoveEvent<HeightDrag>, _, cx| {
                    let drag = e.drag(cx);
                    if drag.index != i {
                        return;
                    }
                    let distance =
                        f32::from(e.event.position.x - drag.start.get()) / f32::from(px(1.));
                    let target = drag.height as i32 + (distance * 2.).round() as i32;
                    s.draft.resize(i, target - s.draft.0[i].height as i32);
                    cx.global_mut::<State>().note = None;
                    cx.notify();
                }))
        });
    base.child(button(Action::Resize(i, -8), item.height > min, false, cx).child("−"))
        .child(handle)
        .child(button(Action::Resize(i, 8), item.height < max, false, cx).child("+"))
}

fn block_row(
    i: usize,
    item: model::Row,
    layout: &Layout,
    cx: &mut Context<Editor>,
) -> Stateful<Div> {
    let t = theme(cx);
    let ready = cx.global::<State>().pending.is_none();
    let active = item.visible;
    let drag = row()
        .id(("layout-grip", i))
        .h_full()
        .flex_1()
        .min_w_0()
        .text_color(rgb(if active { t.text } else { t.subtle }))
        .child(grip(t))
        .child(div().truncate().child(label(item.block.key())))
        .when(ready, |b| {
            b.cursor_move()
                .hover(move |d| d.text_color(rgb(t.accent)))
                .on_drag(
                    Drag {
                        index: i,
                        block: item.block,
                    },
                    |drag, _, _, cx| cx.new(|_| Ghost(Some(drag.block))),
                )
        });
    row()
        .id(("layout-block", i))
        .h(px(37.))
        .pl(px(8.))
        .pr(px(4.))
        .bg(rgb(if active { t.panel } else { t.editor }))
        .border_1()
        .border_color(rgb(t.rule))
        .rounded(px(3.))
        .drag_over::<Drag>(move |d, _, _, _| d.bg(rgb(t.selected)).border_color(rgb(t.accent)))
        .on_drop(
            cx.listener(move |s, drag: &Drag, w, cx| s.act(Action::Move(drag.index, i), w, cx)),
        )
        .child(drag)
        .child(button(Action::Move(i, i.saturating_sub(1)), i > 0, false, cx).child("↑"))
        .child(button(Action::Move(i, i + 1), i + 1 < layout.0.len(), false, cx).child("↓"))
        .child(height(i, item, cx))
        .child(
            button(
                Action::Toggle(i),
                !active || layout.visible().count() > 1,
                !active,
                cx,
            )
            .w(px(84.))
            .text_size(px(11.5))
            .child(label(if active { "hide" } else { "add" })),
        )
}

fn board(side: f32, t: Theme) -> Div {
    let cell = px(side / 8.);
    column().size(px(side)).children((0..8).map(move |y| {
        row().gap_0().h(cell).children((0..8).map(move |x| {
            let square = if (x + y) % 2 == 0 { t.light } else { t.dark };
            div()
                .size(cell)
                .bg(rgb(square))
                .flex()
                .items_center()
                .justify_center()
                .when(!(2..6).contains(&y), |d| {
                    d.child(div().size(cell * 0.52).rounded_full().bg(rgb(if y < 2 {
                        t.color(Role::Black)
                    } else {
                        t.color(Role::White)
                    })))
                })
        }))
    }))
}

fn preview(layout: &Layout, t: Theme, room: Pixels) -> Div {
    let total = layout.visible().map(|(_, h)| h).sum::<u32>() + 52;
    let available = (room - px(44. + 36.)).max(px(1.));
    let height = (available / px(1.)).min(398.);
    let scale = (height / total as f32).min(222. / 424.);
    let height = |n: u32| px(n as f32 * scale);
    let fixed = |key: &str, h: u32| {
        row()
            .h(height(h))
            .justify_center()
            .bg(rgb(t.chrome))
            .text_size(height(18))
            .line_height(height(20))
            .text_color(rgb(t.subtle))
            .child(label(key))
    };
    let mut image = column()
        .w(height(424))
        .bg(rgb(t.editor))
        .border_1()
        .border_color(rgb(t.rule))
        .overflow_hidden()
        .rounded(px(3.))
        .child(fixed("header", 28));
    for (block, h) in layout.visible() {
        let bar = row()
            .justify_center()
            .h(height(h))
            .overflow_hidden()
            .border_t_1()
            .border_color(rgb(t.rule))
            .text_size(height(21))
            .line_height(height(23));
        let content = match block {
            Block::Board => bar.child(board((h - 22).min(394) as f32 * scale, t)),
            Block::Evaluation => bar
                .gap_0()
                .child(
                    div()
                        .w(relative(0.58))
                        .h(height(10))
                        .bg(rgb(t.color(Role::White))),
                )
                .child(div().flex_1().h(height(10)).bg(rgb(t.color(Role::Black)))),
            Block::Actions => bar.child(
                row()
                    .w(relative(0.86))
                    .h(height(32))
                    .justify_center()
                    .rounded(px(2.))
                    .bg(rgb(t.selected))
                    .text_color(rgb(t.accent))
                    .child(label(block.key())),
            ),
            Block::Tools => bar.bg(rgb(t.chrome)).child(label(block.key())),
            _ => bar.bg(rgb(t.panel)).child(label(block.key())),
        };
        image = image.child(content);
    }
    column()
        .w(px(254.))
        .h_full()
        .flex_shrink_0()
        .bg(rgb(t.panel))
        .border_l_1()
        .border_color(rgb(t.rule))
        .child(
            row()
                .h(px(44.))
                .px(px(14.))
                .justify_between()
                .child(label("preview"))
                .child(
                    div()
                        .font_family(MONO)
                        .text_size(px(11.))
                        .text_color(rgb(t.subtle))
                        .child(format!("424 × {total}")),
                ),
        )
        .child(
            column()
                .flex_1()
                .items_center()
                .justify_center()
                .child(image.child(fixed("status", 24))),
        )
        .child(
            row()
                .h(px(36.))
                .justify_center()
                .text_color(rgb(t.subtle))
                .text_size(px(11.))
                .child(label("hint")),
        )
}
impl Editor {
    fn edit(&self, cx: &mut Context<Self>) -> Div {
        use self::Action::*;
        let t = theme(cx);
        let match_name = cx
            .global::<State>()
            .data
            .templates
            .iter()
            .find(|template| template.blocks == self.draft)
            .map(|template| template.name.clone());
        let bar = row()
            .h(px(46.))
            .gap(px(8.))
            .child(
                button(Templates, true, false, cx)
                    .child(label("templates"))
                    .child("›"),
            )
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_color(rgb(t.subtle))
                    .child(match_name.unwrap_or_default()),
            )
            .child(button(SaveAs, true, false, cx).child(label("save_as")));
        let head = row()
            .h(px(28.))
            .px(px(6.))
            .text_size(px(11.))
            .text_color(rgb(t.subtle))
            .child(div().flex_1().truncate().child(label("blocks")))
            .child(div().w(px(118.)).text_center().child(label("height")))
            .child(div().w(px(84.)));
        column().flex_1().min_h_0().child(bar).child(head).child(
            column()
                .id("layout-edit-body")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    column().flex_shrink_0().gap(px(3.)).children(
                        self.draft
                            .0
                            .iter()
                            .enumerate()
                            .map(|(i, &r)| block_row(i, r, &self.draft, cx)),
                    ),
                ),
        )
    }

    fn templates(&self, cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let active = cx.global::<State>().data.active == self.draft;
        let mut list = column()
            .gap(px(6.))
            .id("layout-list")
            .overflow_y_scroll()
            .min_h_0()
            .child(
                button(Action::Select(None), true, active, cx)
                    .justify_start()
                    .child(label("active")),
            );
        let entries = cx
            .global::<State>()
            .data
            .templates
            .iter()
            .enumerate()
            .map(|(i, template)| (i, template.name.clone(), template.blocks == self.draft))
            .collect::<Vec<_>>();
        if entries.is_empty() {
            list = list.child(
                div()
                    .py(px(12.))
                    .text_color(rgb(t.subtle))
                    .child(label("empty")),
            );
        }
        for (i, name, selected) in entries {
            list = list.child(
                row()
                    .child(
                        button(Action::Select(Some(i)), true, selected, cx)
                            .flex_1()
                            .min_w_0()
                            .justify_start()
                            .child(div().truncate().child(name)),
                    )
                    .child(button(Action::Confirm(i), true, false, cx).child(label("delete"))),
            );
        }
        column()
            .h_full()
            .pb(px(12.))
            .child(row().h(px(48.)).child(label("templates")))
            .child(list)
    }

    fn prompt(&self, cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let mut form = column().h_full().justify_center().gap(px(12.)).px(px(20.));
        if let Page::Confirm(i) = self.page {
            let item = cx
                .global::<State>()
                .data
                .templates
                .get(i)
                .map(|t| t.name.clone())
                .unwrap_or_default();
            form = form
                .child(label("confirm"))
                .child(div().truncate().text_color(rgb(t.accent)).child(item))
                .child(
                    row()
                        .child(button(Action::Cancel, true, false, cx).child(label("cancel")))
                        .child(
                            button(Action::Delete(i), true, false, cx)
                                .text_color(rgb(t.warning))
                                .child(label("delete")),
                        ),
                );
        } else {
            form = form
                .child(label("name"))
                .child(
                    row()
                        .id("layout-name")
                        .h(px(34.))
                        .px(px(8.))
                        .cursor_text()
                        .bg(rgb(t.panel))
                        .border_1()
                        .border_color(rgb(t.accent))
                        .rounded(px(3.))
                        .on_click(cx.listener(|s, _, w, cx| {
                            s.select_all = false;
                            s.focus.focus(w, cx);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .truncate()
                                .when(self.select_all, |d| d.bg(rgb(t.selected)))
                                .child(self.name.clone()),
                        )
                        .child(div().w(px(1.)).h(px(16.)).bg(rgb(t.accent))),
                )
                .child(
                    row()
                        .child(button(Action::Cancel, true, false, cx).child(label("cancel")))
                        .child(
                            button(Action::Save, !self.name.trim().is_empty(), true, cx)
                                .child(label("save")),
                        ),
                );
        }
        form
    }
}

impl Render for Editor {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = theme(cx);
        let a = current(cx).appearance.clone();
        let state = cx.global::<State>();
        if state.revision != self.revision {
            self.draft = state.data.active.clone();
            self.revision = state.revision;
            self.page = Page::Edit;
        }
        let error = state.error;
        let message = self.warning.or(error).or(state.note);
        let warn = self.warning.is_some() || error.is_some();
        let (font, size, weight) = crate::theme::font(0, 12.5);
        let titlebar = row()
            .h(px(28.))
            .bg(crate::theme::chrome(&a, t.chrome, false))
            .border_b_1()
            .border_color(rgb(t.rule))
            .child(
                row()
                    .h_full()
                    .flex_1()
                    .pl(px(8.))
                    .gap(px(8.))
                    .window_control_area(WindowControlArea::Drag)
                    .when(cfg!(target_os = "linux"), |r| {
                        r.on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
                    })
                    .child(crate::ui::title_crown(t.accent))
                    .child(div().font_family(MONO).child("GazChess"))
                    .child(
                        div()
                            .text_color(rgb(t.subtle))
                            .child(format!("/  {}", label("title"))),
                    ),
            )
            .child(
                button(Action::Close, true, false, cx)
                    .bg(rgb(t.chrome))
                    .border_0()
                    .child("×"),
            );
        let page = match self.page {
            Page::Edit => self.edit(cx),
            Page::Templates => self.templates(cx),
            Page::Confirm(_) | Page::Name => self.prompt(cx),
        };
        let mut footer = row()
            .h(px(50.))
            .px(px(12.))
            .gap(px(8.))
            .bg(rgb(t.panel))
            .border_t_1()
            .border_color(rgb(t.rule))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(11.))
                    .line_height(px(14.))
                    .text_color(rgb(if warn { t.warning } else { t.subtle }))
                    .when_some(message, |d, key| d.child(label(key))),
            );
        if error.is_some() {
            footer = footer.child(button(Action::Reload, true, false, cx).child(label("reload")));
        }
        footer = match self.page {
            Page::Edit => footer
                .child(button(Action::Reset, true, false, cx).child(label("reset")))
                .child(
                    button(Action::Apply, error.is_none(), true, cx)
                        .min_w(px(96.))
                        .child(label("apply")),
                ),
            Page::Templates => {
                footer.child(button(Action::Cancel, true, false, cx).child(label("cancel")))
            }
            _ => footer,
        };
        column()
            .size_full()
            .overflow_hidden()
            .rounded(px(a.radius as f32))
            .font_family(font)
            .font_weight(weight)
            .text_size(size.min(px(14.)))
            .line_height(px(18.))
            .text_color(rgb(t.text))
            .bg(crate::theme::surface(&a, t.editor))
            .opacity(a.opacity as f32 / 100.)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(titlebar)
            .child(
                row()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .gap_0()
                    .child(
                        column()
                            .flex_1()
                            .h_full()
                            .min_h_0()
                            .min_w_0()
                            .px(px(12.))
                            .child(page),
                    )
                    .child(preview(
                        &self.draft,
                        t,
                        w.viewport_size().height - px(28. + 50.),
                    )),
            )
            .child(footer)
    }
}
