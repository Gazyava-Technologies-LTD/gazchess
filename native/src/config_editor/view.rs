use super::*;
use crate::theme::{self, MONO, Theme};
use gazchess_palette::Role;
use std::ops::Range;
use syntax::Token;

const LINE: f32 = 20.;
const GUTTER: f32 = 63.;

fn window_title() -> &'static str {
    msg("title")
}

fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .flex_shrink_0()
}

fn button(
    id: impl Into<SharedString>,
    caption: impl Into<SharedString>,
    on: bool,
    cx: &mut Context<Editor>,
    action: impl Fn(&mut Editor, &mut Window, &mut Context<Editor>) + Copy + 'static,
) -> Stateful<Div> {
    let t = preferences::theme(cx);
    div()
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .h(px(25.))
        .px(px(7.))
        .text_size(px(12.))
        .whitespace_nowrap()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if on { t.accent } else { t.rule }))
        .bg(rgb(if on {
            t.selected
        } else {
            t.color(Role::Button)
        }))
        .text_color(rgb(if on { t.accent } else { t.text }))
        .child(caption.into())
        .id(id.into())
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .hover(move |d| d.bg(rgb(t.color(Role::Hover))))
        .active(move |d| d.bg(rgb(t.color(Role::Pressed))))
        .focus_visible(move |d| d.border_2().border_color(rgb(t.color(Role::Focus))))
        .on_click(cx.listener(move |v, _, w, cx| {
            action(v, w, cx);
            cx.notify();
        }))
        .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space")
                && e.keystroke.modifiers == Modifiers::default()
            {
                if !e.is_held {
                    action(v, w, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }
        }))
}

// GPUI requires disjoint, ordered highlight ranges. A selection (or block
// caret) takes priority over each token, including a selected newline.
fn highlights(
    tokens: Vec<(Range<usize>, Token)>,
    visible: Range<usize>,
    selected: Range<usize>,
    t: Theme,
) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut list = vec![];
    let mut add = |r: Range<usize>, style: HighlightStyle| {
        let first = r.start.max(visible.start);
        let last = r.end.min(visible.end);
        if first < last {
            list.push((first - visible.start..last - visible.start, style));
        }
    };
    for (r, kind) in tokens {
        let color = match kind {
            Token::Section => t.accent,
            Token::String => t.color(Role::Capture),
            Token::Number => t.warning,
            Token::Bool => t.color(Role::Forecast),
            Token::Comment => t.subtle,
            Token::Key => t.text,
        };
        let style = HighlightStyle {
            color: Some(rgb(color).into()),
            ..Default::default()
        };
        if r.end <= selected.start || selected.end <= r.start {
            add(r, style);
        } else {
            add(r.start..selected.start, style);
            add(selected.end..r.end, style);
        }
    }
    add(
        selected,
        HighlightStyle {
            background_color: Some(rgb(t.accent).into()),
            color: Some(rgb(t.editor).into()),
            ..Default::default()
        },
    );
    list.sort_unstable_by_key(|(r, _)| r.start);
    list
}

impl Editor {
    fn source_line(
        &self,
        row: usize,
        long: &mut Option<u8>,
        w: &Window,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = preferences::theme(cx);
        let b = &self.buffer;
        let active = b.row() == row;
        let error = matches!(self.problem,Some(Error::Invalid{line,..}) if line==row+1);
        let start = b.range(row).start;
        let first = b.index_at(row, self.left);
        let last = b.index_at(row, self.left + self.width);
        let mut selected = b.selection();
        if selected.is_empty() && active && self.focus.is_focused(w) {
            selected.end = b.next(b.caret).max(b.caret + 1);
        }
        let styles = highlights(
            syntax::tokens(b.line(row), long, first - start..last - start),
            first - start..last - start + 1,
            selected.start.saturating_sub(start)..selected.end.saturating_sub(start),
            t,
        );
        let value = format!("{} ", &b.text[first..last]);
        let line = w.text_system().layout_line(
            value.clone(),
            px(13.),
            &[TextRun {
                font: font(MONO),
                len: value.len(),
                ..Default::default()
            }],
            None,
        );
        let index = move |x: Pixels| line.closest_index_for_x(x - px(GUTTER));
        let drag = index.clone();
        let marker = if error {
            t.color(Role::Error)
        } else if active {
            t.accent
        } else {
            t.subtle
        };
        div()
            .flex()
            .items_center()
            .h(px(LINE))
            .flex_shrink_0()
            .whitespace_nowrap()
            .when(active, |d| d.bg(rgb(t.panel)))
            .child(
                div()
                    .w(px(GUTTER))
                    .flex_shrink_0()
                    .text_right()
                    .pr(px(12.))
                    .text_color(rgb(marker))
                    .child((row + 1).to_string()),
            )
            .child(StyledText::new(value).with_highlights(styles))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, e: &MouseDownEvent, w, cx| {
                    v.focus.focus(w, cx);
                    v.dragging = true;
                    v.suggestions = None;
                    v.buffer
                        .hit(row, v.left, index(e.position.x), e.modifiers.shift);
                    if e.click_count > 2 || e.position.x < px(GUTTER) {
                        v.buffer.select(v.buffer.range(v.buffer.row()));
                    } else if e.click_count == 2 {
                        v.buffer.word();
                    }
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(move |v, e: &MouseMoveEvent, _, cx| {
                if v.dragging && e.dragging() {
                    v.buffer.hit(row, v.left, drag(e.position.x), true);
                    cx.notify();
                }
            }))
    }

    fn source(&self, w: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut long = syntax::carry(&self.buffer.text[..self.buffer.range(self.first).start]);
        let end = (self.first + self.height).min(self.buffer.rows());
        div()
            .id("config-source")
            .track_focus(&self.focus)
            .tab_stop(true)
            .overflow_hidden()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .py(px(4.))
            .font_family(MONO)
            .font_weight(FontWeight::NORMAL)
            .text_size(px(13.))
            .line_height(px(LINE))
            .cursor_text()
            .on_scroll(cx.listener(|v, e: &ScrollEvent, _, cx| {
                let delta = e.delta.pixel_delta(px(LINE));
                let shift = |d: Pixels| {
                    let distance = f32::from(d) / f32::from(px(LINE));
                    -(distance.signum() * distance.abs().ceil()) as isize
                };
                if e.modifiers.shift || delta.x != px(0.) {
                    let distance = if delta.x != px(0.) { delta.x } else { delta.y };
                    let max = (v.first..(v.first + v.height).min(v.buffer.rows()))
                        .map(|r| v.buffer.line(r).chars().count())
                        .max()
                        .unwrap_or(0);
                    v.left = v
                        .left
                        .saturating_add_signed(shift(distance) * 3)
                        .min(max.saturating_sub(v.width - 1));
                } else {
                    v.first = v
                        .first
                        .saturating_add_signed(shift(delta.y))
                        .min(v.buffer.rows().saturating_sub(v.height));
                }
                cx.notify();
                cx.stop_propagation();
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, w, cx| {
                    v.focus.focus(w, cx);
                    v.suggestions = None;
                    v.buffer.go(v.buffer.text.len(), false);
                    v.reveal();
                    cx.notify();
                }),
            )
            .children((self.first..end).map(|row| self.source_line(row, &mut long, w, cx)))
    }

    fn status(&self, cx: &mut Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let coords = format!(
            "{} {} · {}",
            msg("line"),
            self.buffer.row() + 1,
            self.buffer.col() + 1
        );
        let mut status = row().h(px(35.)).px(px(10.)).bg(rgb(t.panel)).child(
            div()
                .flex_shrink_0()
                .font_family(MONO)
                .text_color(rgb(t.subtle))
                .child(coords),
        );
        let (color, text) = if self.busy() {
            (t.subtle, msg("busy").into())
        } else if let Some(message) = &self.message {
            (t.text, message.clone())
        } else if let Some(Error::Invalid { line, reason }) = &self.problem {
            status = status.child(button("jump", msg("jump"), false, cx, |v, w, cx| {
                v.jump_error();
                v.focus.focus(w, cx);
            }));
            (t.warning, format!("{}:{line} · {reason}", self.file.name()))
        } else if self.candidate.is_none() {
            (t.subtle, msg("checking").into())
        } else {
            (t.color(Role::Capture), msg("ready").into())
        };
        status.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(rgb(color))
                .child(text),
        )
    }

    fn completions_bar(&self, menu: &Suggestions, cx: &mut Context<Self>) -> Div {
        let i = menu.selected;
        let size = menu.items.len();
        let mut bar = row()
            .h(px(35.))
            .px(px(10.))
            .bg(rgb(preferences::theme(cx).panel))
            .overflow_hidden()
            .child(format!("{}/{size}", i + 1));
        for (n, item) in menu.items.iter().enumerate().skip(i).take(3) {
            bar = bar.child(
                button(
                    format!("suggestion-{n}"),
                    item.clone(),
                    n == i,
                    cx,
                    move |v, w, cx| v.choose(n, w, cx),
                )
                .font_family(MONO),
            );
        }
        bar
    }
    fn confirmation(&self, goal: Goal, w: &mut Window, cx: &mut Context<Self>) -> Div {
        if !self.focus.contains_focused(w, cx) {
            self.focus.focus(w, cx);
        }
        div()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .p(px(22.))
            .gap(px(14.))
            .child(self.file.name())
            .child(msg("changes"))
            .when(self.conflict, |d| {
                d.child(
                    div()
                        .text_color(rgb(preferences::theme(cx).warning))
                        .child(msg("conflict")),
                )
            })
            .child(
                row()
                    .when(!self.conflict, |r| {
                        r.child(button("confirm-save", msg("save"), true, cx, |v, _, cx| {
                            v.save(cx)
                        }))
                    })
                    .child(button(
                        "discard",
                        msg("discard"),
                        false,
                        cx,
                        move |v, w, cx| v.proceed(goal, w, cx),
                    ))
                    .child(button("cancel", msg("cancel"), false, cx, |v, w, cx| {
                        v.confirm = None;
                        v.focus.focus(w, cx);
                    })),
            )
    }
}

impl Render for Editor {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        w.use_state(cx, |w, cx| {
            let mut language = gazchess_i18n::language();
            w.set_window_title(window_title());
            cx.observe_global_in::<preferences::Active>(w, move |_, w, _| {
                let next = gazchess_i18n::language();
                if next != language {
                    language = next;
                    w.set_window_title(window_title());
                }
            })
        });
        let t = preferences::theme(cx);
        let a = &preferences::current(cx).appearance;
        let (family, size, weight) = theme::font(0, 12.);
        let mut root = div()
            .flex()
            .flex_col()
            .size_full()
            .overflow_hidden()
            .bg(theme::surface(a, t.editor))
            .font_family(family)
            .font_weight(weight)
            .text_size(size.clamp(px(11.), px(14.)))
            .line_height(px(18.))
            .text_color(rgb(t.text))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|v, _, _, _| v.dragging = false),
            )
            .child(
                row()
                    .h(px(29.))
                    .bg(theme::chrome(a, t.chrome, false))
                    .border_b_1()
                    .border_color(rgb(t.rule))
                    .child(
                        row()
                            .flex_1()
                            .pl(px(8.))
                            .h_full()
                            .window_control_area(WindowControlArea::Drag)
                            .when(cfg!(target_os = "linux"), |r| {
                                r.on_mouse_down(MouseButton::Left, |_, w, _| w.start_window_move())
                            })
                            .child(crate::ui::title_crown(t.accent))
                            .child(div().font_family(MONO).child("GazChess"))
                            .child(
                                div()
                                    .text_color(rgb(t.subtle))
                                    .child(format!("/  {}", window_title())),
                            ),
                    )
                    .child(
                        button("close", "×", false, cx, |v, w, cx| {
                            v.request(Goal::Close, w, cx)
                        })
                        .border_0()
                        .bg(rgb(t.chrome)),
                    ),
            );
        if let Some(goal) = self.confirm {
            return root.child(self.confirmation(goal, w, cx));
        }
        let viewport = w.viewport_size();
        let height =
            ((f32::from(viewport.height) / f32::from(px(1.)) - 175.) / LINE).max(1.) as usize;
        let width =
            ((f32::from(viewport.width) / f32::from(px(1.)) - GUTTER - 16.) / 8.0).max(1.) as usize;
        if height != self.height || width != self.width {
            self.height = height;
            self.width = width;
            self.reveal();
        }
        self.first = self
            .first
            .min(self.buffer.rows().saturating_sub(self.height));
        let mut tabs = row().h(px(36.)).px(px(9.)).bg(rgb(t.panel));
        for file in [File::Settings, File::Keybinds] {
            let active = file == self.file;
            let name = if active && self.dirty() {
                format!("{} *", file.name())
            } else {
                file.name().into()
            };
            tabs = tabs.child(
                button(file.name(), name, active, cx, move |v, w, cx| {
                    if v.file != file {
                        v.request(Goal::Load(file), w, cx);
                    } else {
                        v.focus.focus(w, cx);
                    }
                })
                .font_family(MONO),
            );
        }
        tabs = tabs
            .child(div().flex_1())
            .child(button("reload", msg("reload"), false, cx, |v, w, cx| {
                v.request(Goal::Load(v.file), w, cx)
            }))
            .child(button("export", msg("draft"), false, cx, |v, _, cx| {
                v.export(cx)
            }))
            .when(!self.conflict, |d| {
                d.child(button(
                    "save",
                    format!("{}  Ctrl+S", msg("save")),
                    true,
                    cx,
                    |v, _, cx| v.save(cx),
                ))
            });
        let path = self
            .document
            .as_ref()
            .map(|d| d.path().to_string_lossy().into_owned())
            .unwrap_or_default();
        root = root
            .child(tabs)
            .child(
                row()
                    .h(px(37.))
                    .px(px(9.))
                    .border_b_1()
                    .border_color(rgb(t.rule))
                    .child(button(
                        "comment",
                        format!("{}  Ctrl+/", msg("comment")),
                        false,
                        cx,
                        Self::comment,
                    ))
                    .child(button(
                        "complete",
                        format!("{}  Ctrl+Space", msg("complete")),
                        false,
                        cx,
                        Self::complete,
                    ))
                    .child(div().flex_1())
                    .child(button(
                        "preview",
                        msg("preview"),
                        self.preview,
                        cx,
                        |v, w, cx| {
                            v.preview = !v.preview;
                            v.preview_changed(cx);
                            v.focus.focus(w, cx);
                        },
                    ))
                    .child(button("folder", msg("folder"), false, cx, |v, _, cx| {
                        if let Some(doc) = &v.document {
                            cx.reveal_path(doc.path());
                        }
                    })),
            )
            .child(self.source(w, cx));
        root = if let Some(menu) = &self.suggestions {
            root.child(self.completions_bar(menu, cx))
        } else {
            root.child(self.status(cx))
        };
        let (info, color) = if self.conflict {
            (msg("conflict").into(), t.warning)
        } else if self.suggestions.is_some() {
            (msg("help").into(), t.subtle)
        } else if self.preview && self.dirty() && self.problem.is_none() {
            (
                msg(if self.file == File::Settings {
                    "appearance"
                } else {
                    "keys"
                })
                .into(),
                t.subtle,
            )
        } else {
            (path, t.subtle)
        };
        root.child(
            row().h(px(26.)).px(px(10.)).bg(rgb(t.chrome)).child(
                div()
                    .truncate()
                    .min_w_0()
                    .flex_1()
                    .text_size(px(11.))
                    .text_color(rgb(color))
                    .child(info),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_title_uses_current_editor_translation() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let original = gazchess_i18n::language();
        gazchess_i18n::set_language("en");
        let english = super::window_title();
        gazchess_i18n::set_language("ru");
        assert_eq!(
            super::window_title(),
            gazchess_i18n::tr("config_editor.title")
        );
        assert_ne!(super::window_title(), english);
        gazchess_i18n::set_language(original);
    }
    use super::{Theme, Token, highlights};
    #[test]
    fn clipped_selection_splits_tokens_at_unicode_boundaries() {
        let spans = highlights(
            vec![(0..6, Token::String), (8..13, Token::Comment)],
            2..14,
            4..10,
            Theme::new(false),
        );
        let ranges = spans.into_iter().map(|(r, _)| r).collect::<Vec<_>>();
        assert_eq!(ranges, [0..2, 2..8, 8..11]);
    }
}
