use super::*;
pub(crate) struct ThemeMenu {
    ids: Vec<String>,
    selected: usize,
    scroll: ScrollHandle,
}
impl Workbench {
    pub(crate) fn toggle_themes(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.theme_menu.is_some() {
            self.finish_theme(None, cx);
            return;
        }
        let ids: Vec<_> = gazchess_palette::BUILTINS
            .into_iter()
            .map(str::to_owned)
            .chain(
                cx.global::<crate::theme_store::ThemeStore>()
                    .themes
                    .keys()
                    .cloned(),
            )
            .collect();
        let selected = ids
            .iter()
            .position(|id| id == &self.prefs.theme)
            .unwrap_or_default();
        let scroll = ScrollHandle::new();
        scroll.scroll_to_item(selected);
        self.theme_menu = Some(ThemeMenu {
            ids,
            selected,
            scroll,
        });
        self.focus.focus(w, cx);
        cx.notify();
    }
    pub(crate) fn finish_theme(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.theme_menu = None;
        if let Some(id) = id
            && preferences::palette(&id, cx).is_some()
        {
            preferences::edit(cx, |p| p.theme = id);
        }
        preferences::fade(None, cx);
        cx.notify();
    }
    pub(crate) fn theme_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(m) = &mut self.theme_menu else {
            return;
        };
        let n = m.ids.len();
        match key {
            "escape" => self.finish_theme(None, cx),
            "enter" | "space" => {
                let id = m.ids[m.selected].clone();
                self.finish_theme(Some(id), cx)
            }
            "up" | "down" => {
                m.selected = (m.selected + if key == "up" { n - 1 } else { 1 }) % n;
                m.scroll.scroll_to_item(m.selected);
                preferences::fade(Some(&m.ids[m.selected]), cx);
                cx.notify()
            }
            _ => {}
        }
    }
    pub(super) fn theme_overlay(&self, cx: &mut Context<Self>) -> Div {
        let menu = self.theme_menu.as_ref().unwrap();
        let t = self.theme;
        let mut list = col()
            .id("theme-picker")
            .overflow_y_scroll()
            .track_scroll(&menu.scroll)
            .max_h(px(254.))
            .w(px(208.))
            .bg(rgb(t.panel))
            .border_1()
            .border_color(rgb(t.rule))
            .rounded(px(4.))
            .shadow_md()
            .occlude();
        for (i, id) in menu.ids.iter().enumerate() {
            let color = preferences::themed(id, cx);
            let name = preferences::theme_name(id, cx);
            let id = id.clone();
            list = list.child(
                row(25.)
                    .id(("theme-option", i))
                    .px(px(6.))
                    .gap(px(4.))
                    .cursor_pointer()
                    .when(i == menu.selected, |d| d.bg(rgb(t.selected)))
                    .child(
                        div()
                            .w(px(12.))
                            .child(if id == self.prefs.theme { "✓" } else { "" }),
                    )
                    .child(div().flex_1().min_w_0().truncate().child(name))
                    .children(
                        [
                            color.chrome,
                            color.dark,
                            color.light,
                            color.accent,
                            color.text,
                        ]
                        .map(|c| div().size(px(9.)).bg(rgb(c))),
                    )
                    .on_hover(cx.listener(move |s, over: &bool, _, cx| {
                        if *over
                            && let Some(m) = &mut s.theme_menu
                            && m.selected != i
                        {
                            m.selected = i;
                            preferences::fade(Some(&m.ids[i]), cx);
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |s, _, _, cx| s.finish_theme(Some(id.clone()), cx))),
            );
        }
        div()
            .absolute()
            .inset_0()
            .occlude()
            .child(div().absolute().inset_0().on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| s.finish_theme(None, cx)),
            ))
            .child(div().absolute().top(px(28.)).right(px(8.)).child(list))
    }
}
