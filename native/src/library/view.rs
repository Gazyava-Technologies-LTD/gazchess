use super::*;
use gazchess_palette::Role;

pub(super) fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_shrink_0()
        .gap(px(5.))
}
pub(super) fn col() -> Div {
    div().flex().flex_col()
}
pub(super) fn label(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_color(rgb(preferences::theme(cx).subtle))
        .child(text.into())
}
pub(crate) fn button(
    id: impl Into<SharedString>,
    caption: impl Into<SharedString>,
    selected: bool,
    cx: &mut Context<Library>,
    click: impl Fn(&mut Library, &mut Window, &mut Context<Library>) + Copy + 'static,
) -> Stateful<Div> {
    let t = preferences::theme(cx);
    div()
        .flex()
        .items_center()
        .justify_center()
        .h(px(26.))
        .px(px(7.))
        .flex_shrink_0()
        .text_size(px(12.))
        .whitespace_nowrap()
        .rounded(px(3.))
        .border_1()
        .border_color(rgb(if selected { t.accent } else { t.rule }))
        .bg(rgb(if selected {
            t.selected
        } else {
            t.color(Role::Button)
        }))
        .text_color(rgb(if selected { t.accent } else { t.text }))
        .child(caption.into())
        .id(id.into())
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .hover(move |d| d.bg(rgb(t.color(Role::Hover))))
        .active(move |d| d.bg(rgb(t.color(Role::Pressed))))
        .focus_visible(move |d| d.border_2().border_color(rgb(t.color(Role::Focus))))
        .on_click(cx.listener(move |v, _, w, cx| {
            click(v, w, cx);
            if v.confirm.is_some() || v.edit.is_some() {
                v.focus.focus(w, cx);
            }
            cx.notify();
        }))
        .on_key_down(cx.listener(move |v, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space")
                && e.keystroke.modifiers == Modifiers::default()
                && (v.edit.is_none() || e.keystroke.key == "enter")
            {
                if !e.is_held {
                    click(v, w, cx);
                    if v.confirm.is_some() || v.edit.is_some() {
                        v.focus.focus(w, cx);
                    }
                    cx.notify();
                }
                cx.stop_propagation();
            }
        }))
}

impl Field {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Search => msg("search"),
            Self::Tag => msg("tag"),
            Self::From => msg("from"),
            Self::Until => msg("until"),
            Self::Tags => msg("tags"),
            Self::Collection | Self::Rename(_) => msg("collection"),
            Self::Date => msg("date"),
            Self::Note => msg("notes"),
            Self::White => tr("game.white"),
            Self::Black => tr("game.black"),
            Self::Eco => "ECO",
            Self::Opening => msg("opening"),
        }
    }
    pub(super) fn tag(self) -> &'static str {
        match self {
            Self::White => "White",
            Self::Black => "Black",
            Self::Date => "Date",
            Self::Opening => "Opening",
            Self::Eco => "ECO",
            _ => "",
        }
    }
}
impl Library {
    fn preview_file(&mut self, path: std::path::PathBuf, cx: &App) {
        if self.busy.is_none() && self.entry.is_none() {
            self.notice = None;
            self.busy = Some(self.send(Request::Preview(path), TaskKind::Preview, cx));
        }
    }
    pub(super) fn prompt_import(&mut self, cx: &mut Context<Self>) {
        let dlg = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(msg("import").into()),
        });
        cx.spawn(async move |view, cx| {
            let answer = dlg.await;
            let _ = view.update(cx, |v, cx| {
                match answer {
                    Ok(Ok(Some(mut files))) => {
                        if let Some(path) = files.pop() {
                            v.preview_file(path, cx);
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => v.notice = Some("error"),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn export(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.entry else {
            return;
        };
        if e.dirty {
            self.notice = Some("save_first");
            return;
        }
        let id = e.row.id;
        let dlg = cx.prompt_for_new_path(preferences::store(cx).config_dir(), Some("gazchess.pgn"));
        cx.spawn(async move |view, cx| {
            let result = dlg.await;
            let _ = view.update(cx, |v, cx| {
                match result {
                    Ok(Ok(Some(path))) if v.busy.is_none() => {
                        v.busy = Some(v.send(Request::Export(id, path), TaskKind::Export, cx));
                    }
                    Ok(Ok(_)) => {}
                    _ => v.notice = Some("error"),
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn value(&self, field: Field) -> String {
        match field {
            Field::Search => self.filter.text.clone(),
            Field::Tag => self.filter.tag.clone(),
            Field::From => self.filter.from.clone(),
            Field::Until => self.filter.until.clone(),
            Field::Rename(id) => self
                .page
                .collections
                .iter()
                .find(|c| c.0 == id)
                .map(|c| c.1.clone())
                .unwrap_or_default(),
            Field::Collection => String::new(),
            _ => self
                .entry
                .as_ref()
                .map(|e| match field {
                    Field::Tags => e.row.tags.join(", "),
                    Field::Note => e.doc.nodes[e.node() as usize].after.join(" "),
                    _ => e.doc.tags.get(field.tag()).cloned().unwrap_or_default(),
                })
                .unwrap_or_default(),
        }
    }
    pub(super) fn input(&mut self, field: Field, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let value = self.value(field);
        if value.chars().count() > 2048 || value.contains(['\n', '\r']) {
            self.notice = Some("invalid");
            return;
        }
        self.notice = None;
        self.edit = Some((field, Query::with_text(&value)));
        cx.notify();
    }
    fn apply_edit(&mut self, cx: &mut Context<Self>) {
        let Some((field, q)) = self.edit.take() else {
            return;
        };
        let val = q.value().trim().to_owned();
        if self.value(field) == val {
            return;
        }
        match field {
            Field::Search => self.filter.text = val,
            Field::Tag => self.filter.tag = val,
            Field::From => self.filter.from = val,
            Field::Until => self.filter.until = val,
            Field::Rename(id) => {
                self.request(Request::RenameCollection(id, val), cx);
                return;
            }
            Field::Tags | Field::Collection => {
                let Some(e) = &self.entry else {
                    return;
                };
                let id = e.row.id;
                if field == Field::Tags {
                    let tags = val
                        .split(',')
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_owned)
                        .collect();
                    self.request(Request::Tags(id, tags), cx);
                } else {
                    self.request(Request::Collect(id, val, true), cx);
                }
                return;
            }
            _ => {
                if field == Field::Note && val.contains(['{', '}']) {
                    self.notice = Some("invalid");
                    self.edit = Some((field, q));
                    return;
                }
                self.invalidate(cx);
                let Some(e) = &mut self.entry else {
                    return;
                };
                e.checkpoint();
                if field == Field::Note {
                    let i = e.node() as usize;
                    e.doc.nodes[i].after = if val.is_empty() { vec![] } else { vec![val] };
                } else if val.is_empty() {
                    e.doc.tags.remove(field.tag());
                } else {
                    e.doc.tags.insert(field.tag().into(), val);
                }
                return;
            }
        }
        self.filter.offset = 0;
        self.list(cx);
    }
    fn confirm_action(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match self.confirm.take() {
            Some(Confirm::Purge(id)) => self.request(Request::Purge(id), cx),
            Some(Confirm::Delete(id)) => {
                self.request(Request::DeleteCollection(id), cx);
                self.section(Section::All, cx);
            }
            Some(action) => {
                if let Some(e) = &mut self.entry {
                    e.dirty = false;
                }
                if action == Confirm::Close {
                    self.close(w, cx);
                } else {
                    self.back(cx);
                }
            }
            None if self.pending.is_some() => self.commit_snapshot(cx),
            None => self.apply_edit(cx),
        }
    }
    fn cancel(&mut self, cx: &mut App) {
        if let Some(id) = self.busy {
            cx.global::<bridge::Hub>().db.cancel(id);
            return;
        }
        self.confirm = None;
        self.edit = None;
        self.discard_snapshot(cx);
    }
    pub(super) fn key(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let key = k.key.as_str();
        if key == "tab" {
            if k.modifiers.shift {
                w.focus_prev(cx);
            } else {
                w.focus_next(cx);
            }
            return;
        }
        if self.busy.is_some() {
            if key == "escape" {
                self.cancel(cx);
            }
            return;
        }
        if self.edit.is_some() || self.confirm.is_some() || self.pending.is_some() {
            match key {
                "escape" => self.cancel(cx),
                "enter" if !event.is_held => self.confirm_action(w, cx),
                _ => {
                    if let Some((_, q)) = &mut self.edit {
                        q.key(k, cx);
                    }
                }
            }
        } else if k.modifiers.control {
            match key {
                "s" if self.entry.is_some() => self.save(cx),
                "f" if self.entry.is_none() && self.preview.is_none() => {
                    self.input(Field::Search, cx)
                }
                "o" if self.entry.is_none() && self.preview.is_none() => self.prompt_import(cx),
                "z" | "y" if self.entry.is_some() => {
                    self.restore(key == "y" || k.modifiers.shift, cx)
                }
                "w" => self.close(w, cx),
                _ => return,
            }
        } else if let Some((a, b)) = self.entry.as_ref().and_then(|e| e.pending_promotion) {
            if matches!(key, "q" | "n" | "b" | "r") {
                self.play_move(a, b, key.chars().next(), cx);
            } else if key == "escape"
                && let Some(e) = &mut self.entry
            {
                e.pending_promotion = None;
            }
        } else if key == "escape" {
            if self.entry.is_some() || self.preview.is_some() {
                self.back(cx);
            } else {
                self.close(w, cx);
            }
        } else if matches!(key, "left" | "right" | "home" | "end") {
            self.step(key, cx);
        } else {
            return;
        }
        cx.stop_propagation();
        cx.notify();
    }
    fn dialog(&self, cx: &mut Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let mut d = col()
            .w(px(552.))
            .gap(px(13.))
            .p(px(16.))
            .rounded(px(5.))
            .bg(rgb(t.panel))
            .border_1()
            .border_color(rgb(t.rule));
        let action = if let Some((field, q)) = &self.edit {
            d = d.child(field.title()).child(
                div()
                    .bg(rgb(t.editor))
                    .border_1()
                    .border_color(rgb(t.accent))
                    .rounded(px(3.))
                    .p(px(8.))
                    .font_family(theme::MONO)
                    .child(q.display())
                    .max_h(px(284.))
                    .id("edit-text")
                    .overflow_y_scroll(),
            );
            msg("apply")
        } else if self.pending.is_some() && self.notice == Some("conflict") {
            d = d.child(msg("conflict"));
            msg("save_copy")
        } else if let Some(snapshot) = &self.pending {
            d = d.child(msg("vision")).child(
                div()
                    .font_family(theme::MONO)
                    .child(snapshot.doc.root_fen.clone()),
            );
            msg("save")
        } else if matches!(self.confirm, Some(Confirm::Close | Confirm::Leave)) {
            d = d.child(msg("dirty"));
            msg("discard")
        } else {
            d = d.child(msg("confirm"));
            let target = match self.confirm {
                Some(Confirm::Purge(id)) => {
                    self.page.games.iter().find(|row| row.id == id).map(|r| {
                        format!(
                            "#{id}   {} — {}    {}    {}",
                            r.white, r.black, r.date, r.result
                        )
                    })
                }
                Some(Confirm::Delete(id)) => self
                    .page
                    .collections
                    .iter()
                    .find(|c| c.0 == id)
                    .map(|c| format!("{} · {}", msg("collection"), c.1)),
                _ => None,
            };
            if let Some(target) = target {
                d = d.child(label(target, cx));
            }
            msg("delete")
        };
        col().size_full().justify_center().items_center().child(
            d.child(
                row()
                    .justify_end()
                    .child(button("cancel", tr("fen.cancel"), false, cx, |v, _, cx| {
                        v.cancel(cx)
                    }))
                    .child(button("confirm", action, true, cx, Self::confirm_action)),
            ),
        )
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let mut d = row()
            .h(px(44.))
            .border_b_1()
            .border_color(rgb(t.rule))
            .bg(rgb(t.chrome))
            .px(px(12.));
        if self.entry.is_some() || self.preview.is_some() {
            d = d.child(button(
                "back",
                format!("‹  {}", msg("back")),
                false,
                cx,
                |v, _, cx| v.back(cx),
            ));
        }
        d = d.child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .px(px(6.))
                .child(tr("settings.library")),
        );
        if let Some(e) = &self.entry {
            d = d
                .child(
                    label(format!("{}    {}", players(&e.row), e.doc.result), cx)
                        .truncate()
                        .min_w_0()
                        .flex_1(),
                )
                .child(button("undo", "↶", false, cx, |v, _, cx| {
                    v.restore(false, cx)
                }))
                .child(button("redo", "↷", false, cx, |v, _, cx| {
                    v.restore(true, cx)
                }))
                .child(button("save", msg("save"), e.dirty, cx, |v, _, cx| {
                    v.save(cx)
                }))
                .when(self.notice == Some("conflict") && e.dirty, |d| {
                    d.child(button(
                        "save-copy",
                        msg("save_copy"),
                        true,
                        cx,
                        |v, _, cx| v.save_copy(cx),
                    ))
                })
                .child(button("export", msg("export"), false, cx, |v, _, cx| {
                    v.export(cx)
                }))
                .child(button("studio", msg("studio"), false, cx, |v, w, cx| {
                    v.to_studio(w, cx)
                }));
        } else if self.preview.is_none() {
            let auto = preferences::current(cx).autosave;
            d = d
                .child(div().flex_1())
                .child(button(
                    "autosave",
                    format!("{}  {}", if auto { "✓" } else { "○" }, msg("autosave")),
                    auto,
                    cx,
                    |_, _, cx| preferences::edit(cx, |p| p.autosave = !p.autosave),
                ))
                .child(button("import", msg("import"), true, cx, |v, _, cx| {
                    v.prompt_import(cx)
                }));
        } else {
            d = d.child(label(msg("preview"), cx).flex_1());
        }
        d.child(button("close", msg("close"), false, cx, Self::close))
    }
}
impl Render for Library {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if w.focused(cx).is_none() {
            self.focus.focus(w, cx);
        }
        let t = preferences::theme(cx);
        let (font, size, weight) = theme::font(0, 12.);
        let root = col()
            .size_full()
            .bg(theme::surface(
                &preferences::current(cx).appearance,
                t.editor,
            ))
            .text_size(size.min(px(14.)))
            .font_family(font)
            .font_weight(weight)
            .text_color(rgb(t.text))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_up(MouseButton::Left, cx.listener(|v, _, _, _| v.drag = None));
        let note = footer_note(self.notice, &self.status);
        let footer = row()
            .h(px(25.))
            .bg(rgb(t.chrome))
            .border_t_1()
            .border_color(rgb(t.rule))
            .px(px(12.))
            .child(label(note.to_owned(), cx).flex_1().truncate())
            .when(self.entry.as_ref().is_some_and(|e| e.dirty), |d| {
                d.child(div().text_color(rgb(t.warning)).child(msg("dirty")))
            });
        let content = if self.busy.is_some() {
            col()
                .flex_1()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .child(msg("loading"))
                .child(button(
                    "cancel-task",
                    tr("fen.cancel"),
                    false,
                    cx,
                    |v, _, cx| v.cancel(cx),
                ))
        } else if self.edit.is_some() || self.confirm.is_some() || self.pending.is_some() {
            self.dialog(cx).flex_1()
        } else {
            let main = if self.entry.is_some() {
                self.editor(w, cx)
            } else if self.preview.is_some() {
                self.preview_panel(cx)
            } else {
                self.list_panel(cx)
            };
            col()
                .min_w(px(1040.))
                .min_h(px(596.))
                .flex_1()
                .child(self.header(cx))
                .child(main)
        };
        root.child(
            col()
                .flex_1()
                .min_h_0()
                .w_full()
                .id("library-content")
                .overflow_scroll()
                .child(content),
        )
        .child(footer)
    }
}

fn footer_note<'a>(notice: Option<&str>, status: &'a str) -> &'a str {
    notice.map(msg).unwrap_or_else(|| match status {
        "review.graph_saved" | "review.graph_error" => tr(status),
        _ => status,
    })
}

#[cfg(test)]
mod tests {
    use super::{footer_note, msg, tr};

    #[test]
    fn footer_translates_stored_export_status_and_prioritizes_notices() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let original = gazchess_i18n::language();
        for key in ["review.graph_saved", "review.graph_error"] {
            gazchess_i18n::set_language("en");
            let english = footer_note(None, key);
            gazchess_i18n::set_language("lv");
            assert_ne!(footer_note(None, key), english);
            assert_eq!(footer_note(None, key), tr(key));
            assert_eq!(footer_note(Some("invalid"), key), msg("invalid"));
        }
        gazchess_i18n::set_language(original);
    }
}
