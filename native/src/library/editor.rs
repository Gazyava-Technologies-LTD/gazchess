use super::*;
use crate::{art, pieces, tabs::Timeline};
const BOARD: f32 = 344.;
fn section(t: theme::Theme) -> Div {
    col()
        .gap(px(7.))
        .flex_shrink_0()
        .pt(px(9.))
        .border_t_1()
        .border_color(rgb(t.rule))
}
impl Library {
    pub(super) fn invalidate(&mut self, cx: &App) {
        self.flush(cx);
        self.review = Default::default();
        self.notice = None;
    }
    pub(super) fn restore(&mut self, redo: bool, cx: &App) {
        if let Some(e) = &self.entry
            && if redo {
                !e.redo.is_empty()
            } else {
                !e.undo.is_empty()
            }
        {
            self.invalidate(cx);
            self.entry.as_mut().unwrap().restore(redo);
        }
    }
    pub(super) fn step(&mut self, key: &str, cx: &mut Context<Self>) {
        if let Some(e) = &self.entry {
            let end = e.nodes.len() - 1;
            let ply = match key {
                "left" => e.ply.saturating_sub(1),
                "right" => (e.ply + 1).min(end),
                "home" => 0,
                _ => end,
            };
            self.chart_jump(ply);
            cx.notify();
        }
    }
    fn change_line(&mut self, node: NodeId, cx: &mut Context<Self>) {
        if let Some(e) = &self.entry
            && !e.nodes.contains(&node)
        {
            self.invalidate(cx);
        }
        if let Some(e) = &mut self.entry {
            e.choose(node);
            self.review.select(node);
        }
    }
    fn promote_line(&mut self, cx: &mut Context<Self>) {
        self.invalidate(cx);
        let e = self.entry.as_mut().unwrap();
        e.checkpoint();
        let id = *e.nodes.last().unwrap();
        if e.doc.promote(id).is_err() {
            e.restore(false);
            self.notice = Some("invalid");
        }
    }
    pub(super) fn play_move(
        &mut self,
        a: usize,
        b: usize,
        role: Option<char>,
        cx: &mut Context<Self>,
    ) {
        let Some(e) = &mut self.entry else {
            return;
        };
        let count = e.doc.nodes.len();
        if !e.move_to(a, b, role) {
            e.cursor = None;
            e.pending_promotion = None;
            return;
        }
        if count != e.doc.nodes.len() || !self.review.matches(&e.nodes) {
            self.invalidate(cx);
        } else {
            self.review.select(e.node());
        }
        cx.notify();
    }
    pub(super) fn to_studio(&self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = &self.entry else {
            return;
        };
        if let Some(mut t) =
            Timeline::from_tree(e.doc.clone(), Some(e.row.id), e.row.source, e.nodes.clone())
        {
            t.original = e.original.clone();
            t.dirty = e.dirty;
            t.cursor = e.ply;
            if self.review.matches(&e.nodes) {
                for (i, &id) in e.nodes.iter().enumerate() {
                    if let Some(point) = self.review.point(i) {
                        t.score(i, &point.score);
                        if point.mistake
                            && let Some(key) = point.category
                        {
                            t.mistakes.insert(id, key);
                        }
                    }
                }
            }
            cx.global_mut::<bridge::Hub>().studio = Some(t);
            w.minimize_window();
        }
    }
    fn board(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let e = self.entry.as_ref().unwrap();
        let flipped = e.flipped;
        let t = preferences::theme(cx);
        let n = (f32::from(px(BOARD)) * w.scale_factor()).round() as u32;
        let mut state = board::Board::new(&e.game, e.cursor, "", t, flipped, n);
        state.style = preferences::current(cx).board.clone();
        let art = cx.global::<art::Art>();
        if let Some(set) = pieces::Set::builtin(&state.style.pieces)
            .or_else(|| art.sets.get(&state.style.pieces).cloned())
        {
            state.set = set;
        }
        state.texture = art.texture.clone();
        let mut board = div()
            .relative()
            .flex_shrink_0()
            .size(px(BOARD))
            .child(img(self.cache.image(state, w)).size_full());
        for pos in 0..64 {
            let i = board::index(pos, flipped);
            let edge = BOARD / 8.;
            board = board.child(
                div()
                    .absolute()
                    .left(px((pos % 8) as f32 * edge))
                    .top(px((pos / 8) as f32 * edge))
                    .size(px(edge))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            let e = v.entry.as_mut().unwrap();
                            if e.pending_promotion.is_some() {
                                return;
                            }
                            if let Some(a) = e.cursor
                                && e.game.targets(a).contains(&i)
                            {
                                v.play_move(a, i, None, cx);
                            } else {
                                e.cursor = (e.cursor != Some(i) && !e.game.targets(i).is_empty())
                                    .then_some(i);
                                v.drag = e.cursor;
                            }
                            cx.notify();
                        }),
                    )
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            if let Some(a) = v.drag.take()
                                && a != i
                            {
                                v.play_move(a, i, None, cx);
                            }
                        }),
                    ),
            );
        }
        let mut nav = row().justify_center();
        if let Some((a, b)) = e.pending_promotion {
            for role in ['q', 'r', 'b', 'n'] {
                nav = nav.child(button(
                    format!("promote-{role}"),
                    role.to_ascii_uppercase().to_string(),
                    false,
                    cx,
                    move |v, _, cx| v.play_move(a, b, Some(role), cx),
                ));
            }
        } else {
            for (key, icon) in [("home", "|‹"), ("left", "‹"), ("right", "›"), ("end", "›|")]
            {
                nav = nav.child(
                    button(key, icon, false, cx, move |v, _, cx| v.step(key, cx)).w(px(32.)),
                );
            }
            nav = nav
                .child(label(format!("{} / {}", e.ply, e.nodes.len() - 1), cx))
                .child(button("flip", "⇅", e.flipped, cx, |v, _, _| {
                    let e = v.entry.as_mut().unwrap();
                    e.flipped = !e.flipped;
                }))
                .child(button("copy-fen", "FEN", false, cx, |v, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        v.entry.as_ref().unwrap().game.fen(),
                    ));
                    v.notice = Some("copied");
                }));
        }
        col()
            .flex_shrink_0()
            .w(px(BOARD))
            .gap(px(8.))
            .child(board)
            .child(nav)
            .child(self.chart(cx))
    }

    fn line(&self, cx: &mut Context<Self>) -> Div {
        let e = self.entry.as_ref().unwrap();
        let t = preferences::theme(cx);
        let mut d = col()
            .flex_1()
            .min_w_0()
            .gap(px(7.))
            .h_full()
            .bg(rgb(t.panel))
            .px(px(9.))
            .py(px(8.));
        let current = e.doc.mainline() == e.nodes;
        let mut actions =
            row()
                .flex_wrap()
                .child(button("main", msg("main"), current, cx, |v, _, cx| {
                    let e = v.entry.as_ref().unwrap();
                    let nodes = e.doc.mainline();
                    if nodes != e.nodes {
                        v.invalidate(cx);
                        if let Some(e) = &mut v.entry {
                            e.switch(nodes, e.ply);
                        }
                    }
                }));
        if !current {
            actions = actions.child(button(
                "promote-line",
                msg("promote"),
                false,
                cx,
                |v, _, cx| v.promote_line(cx),
            ));
        }
        let start = (e.ply / 36) * 36;
        let end = (start + 36).min(e.nodes.len());
        let notation = e.line.notation();
        let mut list = col().gap(px(5.)).flex_shrink_0();
        for index in start..end {
            let node = e.nodes[index];
            let n = &e.doc.nodes[node as usize];
            let name = if index == 0 {
                "FEN".to_owned()
            } else {
                let mut s = notation[index - 1].clone();
                for &nag in &n.nags {
                    s.push_str(match nag {
                        1 => "!",
                        2 => "?",
                        3 => "!!",
                        4 => "??",
                        5 => "!?",
                        6 => "?!",
                        _ => "·",
                    });
                }
                s
            };
            let mut item = row().flex_wrap().child(
                button(
                    format!("ply-{node}"),
                    name,
                    index == e.ply,
                    cx,
                    move |v, _, cx| v.change_line(node, cx),
                )
                .font_family(theme::MONO)
                .min_w(px(75.)),
            );
            if self.review.matches(&e.nodes)
                && let Some(p) = self.review.point(index)
            {
                item = item.child(
                    div()
                        .text_color(rgb(if p.mistake { t.warning } else { t.subtle }))
                        .font_family(theme::MONO)
                        .child(if gazchess_i18n::language().starts_with("en") {
                            p.score.replace(',', ".")
                        } else {
                            p.score
                        }),
                );
            }
            if let Some(parent) = n.parent {
                for &alt in e.doc.nodes[parent as usize]
                    .children
                    .iter()
                    .filter(|&&id| id != node)
                {
                    item = item.child(
                        button(
                            format!("alt-{alt}"),
                            format!("↳ {}", e.doc.nodes[alt as usize].san),
                            false,
                            cx,
                            move |v, _, cx| v.change_line(alt, cx),
                        )
                        .text_color(rgb(t.accent)),
                    );
                }
            }
            list = list.child(item);
            if !n.after.is_empty() {
                list = list.child(label(n.after.join(" "), cx).text_size(px(11.)).truncate());
            }
        }
        d = d.child(actions).child(
            col()
                .flex_1()
                .min_h_0()
                .id(SharedString::from(format!("line-{start}")))
                .overflow_y_scroll()
                .child(list),
        );
        if start > 0 || end < e.nodes.len() {
            let mut pages = row();
            for (title, num) in [
                ("‹", start.checked_sub(1)),
                ("›", (end < e.nodes.len()).then_some(end)),
            ] {
                if let Some(i) = num {
                    pages = pages.child(button(
                        format!("line-{title}"),
                        title,
                        false,
                        cx,
                        move |v, _, _| v.chart_jump(i),
                    ));
                }
            }
            d = d.child(pages);
        }
        d
    }
    fn notes(&self, cx: &mut Context<Self>) -> Div {
        let e = self.entry.as_ref().unwrap();
        let t = preferences::theme(cx);
        let id = e.node();
        let n = &e.doc.nodes[id as usize];
        let mut d = col().gap(px(10.)).flex_shrink_0();
        d = d.child(
            div()
                .font_family(theme::MONO)
                .text_color(rgb(t.accent))
                .child(if id == 0 {
                    e.doc.root_fen.clone()
                } else {
                    n.san.clone()
                }),
        );
        if id != 0 {
            let mut nags = row();
            for (i, caption) in ["!", "?", "!!", "??", "!?", "?!"].into_iter().enumerate() {
                let k = i as u8 + 1;
                nags = nags.child(
                    button(
                        format!("nag-{i}"),
                        caption,
                        n.nags.contains(&k),
                        cx,
                        move |v, _, cx| {
                            v.invalidate(cx);
                            let e = v.entry.as_mut().unwrap();
                            e.checkpoint();
                            let nags = &mut e.doc.nodes[id as usize].nags;
                            if nags.contains(&k) {
                                nags.retain(|&j| j != k);
                            } else {
                                nags.retain(|&j| j > 6);
                                nags.push(k);
                            }
                        },
                    )
                    .w(px(38.)),
                );
            }
            d = d.child(nags);
        }
        for comment in n.before.iter().chain(&n.after) {
            d = d.child(label(comment.clone(), cx));
        }
        d = d.child(
            row()
                .flex_wrap()
                .child(button("notes", msg("notes"), false, cx, |v, _, cx| {
                    v.input(Field::Note, cx)
                }))
                .child(button("train", msg("train"), false, cx, move |v, w, cx| {
                    v.review_train(id, w, cx)
                })),
        );
        let next = section(t).child(label(msg("tree"), cx));
        let mut options = row().flex_wrap();
        for (i, &child) in n.children.iter().enumerate() {
            options = options.child(button(
                format!("child-{child}"),
                e.doc.nodes[child as usize].san.clone(),
                i == 0,
                cx,
                move |v, _, cx| v.change_line(child, cx),
            ));
        }
        d.child(next.child(options))
    }
    fn manage(&self, cx: &mut Context<Self>) -> Div {
        let e = self.entry.as_ref().unwrap();
        let t = preferences::theme(cx);
        let mut d = col().gap(px(6.)).flex_shrink_0();
        for field in [
            Field::White,
            Field::Black,
            Field::Date,
            Field::Opening,
            Field::Eco,
        ] {
            let value = e
                .doc
                .tags
                .get(field.tag())
                .map(String::as_str)
                .unwrap_or("—");
            d = d.child(
                row()
                    .justify_between()
                    .child(label(field.title(), cx))
                    .child(
                        button(field.tag(), value.to_owned(), false, cx, move |v, _, cx| {
                            v.input(field, cx)
                        })
                        .max_w(px(220.))
                        .truncate(),
                    ),
            );
        }
        d = d.child(
            section(t).child(label(msg("tags"), cx)).child(
                button(
                    "tags",
                    if e.row.tags.is_empty() {
                        msg("add").into()
                    } else {
                        e.row.tags.join(", ")
                    },
                    false,
                    cx,
                    |v, _, cx| v.input(Field::Tags, cx),
                )
                .truncate(),
            ),
        );
        let mut groups = section(t).child(
            row()
                .justify_between()
                .child(label(msg("collections"), cx))
                .child(button("new-group", msg("add"), false, cx, |v, _, cx| {
                    v.input(Field::Collection, cx)
                })),
        );
        for (i, (id, name)) in self.page.collections.iter().enumerate() {
            let selected = e.row.collections.contains(name);
            let game = e.row.id;
            let id = *id;
            groups = groups.child(
                button(
                    format!("group-{i}"),
                    format!("{}  {name}", if selected { "✓" } else { "○" }),
                    selected,
                    cx,
                    move |v, _, cx| {
                        if let Some((_, name)) = v.page.collections.iter().find(|c| c.0 == id) {
                            v.request(Request::Collect(game, name.clone(), !selected), cx);
                        }
                    },
                )
                .justify_start()
                .truncate(),
            );
        }
        d.child(groups)
    }
    pub(super) fn editor(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let left = self.board(w, cx);
        let pane = self.entry.as_ref().unwrap().pane;
        let mut tabs = row().flex_wrap();
        for (i, (kind, key)) in [
            (Pane::Moves, "notes"),
            (Pane::Review, "review"),
            (Pane::Manage, "manage"),
        ]
        .into_iter()
        .enumerate()
        {
            tabs = tabs.child(button(
                format!("pane-{i}"),
                msg(key),
                pane == kind,
                cx,
                move |v, _, _| v.entry.as_mut().unwrap().pane = kind,
            ));
        }
        let panel = match pane {
            Pane::Review => self.review_panel(cx),
            Pane::Manage => self.manage(cx),
            Pane::Moves => self.notes(cx),
        };
        let side = col()
            .h_full()
            .w(px(366.))
            .gap(px(10.))
            .p(px(9.))
            .flex_shrink_0()
            .border_l_1()
            .border_color(rgb(t.rule))
            .child(tabs)
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .id("entry-side")
                    .overflow_y_scroll()
                    .child(panel),
            );
        row()
            .items_start()
            .flex_1()
            .min_h_0()
            .p(px(12.))
            .gap(px(13.))
            .child(left)
            .child(self.line(cx))
            .child(side)
    }
}
