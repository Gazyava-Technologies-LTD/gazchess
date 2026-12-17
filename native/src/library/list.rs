//! Browse the current page or select validated games from a PGN preview.
//! SQLite and PGN parsing stay on the profile worker.
use super::*;

fn display(value: &str) -> &str {
    if value.trim().is_empty() || value == "?" || value == "????.??.??" {
        "—"
    } else {
        value
    }
}

fn page_start(skip: usize, total: usize) -> usize {
    let last = total.saturating_sub(1) / db::PAGE_SIZE;
    (skip / db::PAGE_SIZE).min(last) * db::PAGE_SIZE
}

fn valid(row: &PreviewRow) -> bool {
    row.error.is_none() && !row.duplicate
}

fn description(error: &gazchess_pgn::Error) -> String {
    use gazchess_pgn::Error::*;
    match error {
        Illegal { ply, san } => format!("{} {ply} · {san}", msg("list_illegal")),
        Invalid => msg("invalid").to_owned(),
        Large => msg("list_large").to_owned(),
        Io => msg("error").to_owned(),
        Cancelled => msg("cancelled").to_owned(),
    }
}

impl Library {
    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let mut menu = col().gap(px(4.)).w_full().flex_shrink_0();
        for (section, key) in [
            (Section::All, "all"),
            (Section::Favorites, "favorites"),
            (Section::Recent, "recent"),
            (Section::Training, "training"),
            (Section::Imported, "imported"),
            (Section::Trash, "trash"),
        ] {
            menu = menu.child(
                button(
                    format!("section-{key}"),
                    msg(key),
                    self.filter.section == section,
                    cx,
                    move |s, _, cx| {
                        if s.busy.is_none() {
                            s.section(section, cx);
                        }
                    },
                )
                .w_full()
                .justify_start()
                .truncate(),
            );
        }
        menu = menu.child(label(msg("collections"), cx).pt(px(12.)).pb(px(2.)));
        if self.page.collections.is_empty() {
            menu = menu.child(label(msg("list_organize"), cx).whitespace_normal());
        }
        for (id, name) in &self.page.collections {
            let id = *id;
            let section = Section::Collection(id);
            menu = menu.child(
                button(
                    format!("collection-{id}"),
                    name.clone(),
                    self.filter.section == section,
                    cx,
                    move |s, _, cx| {
                        if s.busy.is_none() {
                            s.section(section, cx);
                        }
                    },
                )
                .w_full()
                .justify_start()
                .truncate(),
            );
        }
        col().child(menu)
    }

    fn filters(&self, cx: &mut Context<Self>) -> Div {
        let f = &self.filter;
        let mut line = row().w_full().gap(px(5.)).flex_shrink_0();
        for (field, key, value) in [
            (Field::Search, "search", &f.text),
            (Field::Tag, "tag", &f.tag),
            (Field::From, "from", &f.from),
            (Field::Until, "until", &f.until),
        ] {
            let text = if value.is_empty() {
                msg(key).to_owned()
            } else {
                format!("{} · {value}", msg(key))
            };
            let chip = button(
                format!("filter-{key}"),
                text,
                !value.is_empty(),
                cx,
                move |s, _, cx| {
                    if s.busy.is_none() {
                        s.input(field, cx);
                    }
                },
            )
            .justify_start()
            .truncate()
            .min_w_0();
            line = line.child(if field == Field::Search {
                chip.flex_1()
            } else {
                chip.w(px(129.))
            });
        }
        line.child(button(
            "filter-clear",
            msg("reset"),
            false,
            cx,
            |s, _, cx| {
                if s.busy.is_none() {
                    s.section(s.filter.section, cx);
                }
            },
        ))
    }

    fn pagination(&self, preview: bool, total: usize, cx: &mut Context<Self>) -> Div {
        let offset = if preview {
            self.skip
        } else {
            self.filter.offset
        };
        let first = page_start(offset, total);
        let count = total.min(first + db::PAGE_SIZE);
        let text = if total == 0 {
            "0".into()
        } else {
            format!("{}–{count} / {total}", first + 1)
        };
        let mut line = row().gap(px(6.)).flex_shrink_0().child(label(text, cx));
        for (key, next) in [
            ("study.prev", first.checked_sub(db::PAGE_SIZE)),
            ("study.next", (count < total).then_some(count)),
        ] {
            if let Some(next) = next {
                line = line.child(button(
                    format!("page-{key}"),
                    tr(key),
                    false,
                    cx,
                    move |s, _, cx| {
                        if s.busy.is_some() {
                            return;
                        }
                        if preview {
                            s.skip = next;
                        } else {
                            s.filter.offset = next;
                            s.list(cx);
                        }
                    },
                ));
            }
        }
        line
    }

    fn game_row(&self, g: &Row, cx: &mut Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let id = g.id;
        let favorite = g.favorite;
        let players = players(g);
        let source = match g.source {
            Source::Training => msg("training"),
            Source::Vision => "GazChess Vision",
            Source::Analysis => msg("manual"),
            Source::Imported => msg("imported"),
        };
        let opening = [g.eco.as_str(), g.opening.as_str()]
            .into_iter()
            .filter(|s| !s.is_empty() && *s != "?")
            .collect::<Vec<_>>()
            .join(" · ");
        let mut head = row().w_full().gap(px(6.));
        if self.filter.section == Section::Trash {
            head = head
                .child(div().flex_1().truncate().child(players))
                .child(label(display(&g.date).to_owned(), cx).w(px(92.)).truncate())
                .child(div().w(px(58.)).child(g.result.clone()))
                .child(button(
                    format!("restore-{id}"),
                    msg("restore"),
                    false,
                    cx,
                    move |s, _, cx| {
                        if s.busy.is_none() {
                            s.request(Request::Trash(id, false), cx);
                        }
                    },
                ))
                .child(button(
                    format!("purge-{id}"),
                    msg("delete"),
                    false,
                    cx,
                    move |s, _, _| {
                        if s.busy.is_none() {
                            s.confirm = Some(Confirm::Purge(id));
                        }
                    },
                ));
        } else {
            head = head
                .child(
                    button(
                        format!("star-{id}"),
                        if favorite { "★" } else { "☆" },
                        favorite,
                        cx,
                        move |s, _, cx| {
                            if s.busy.is_none() {
                                s.request(Request::Favorite(id, !favorite), cx);
                            }
                        },
                    )
                    .w(px(32.))
                    .flex_shrink_0(),
                )
                .child(
                    button(format!("game-{id}"), players, false, cx, move |s, _, cx| {
                        if s.busy.is_none() {
                            s.load_full(id, cx);
                        }
                    })
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .justify_start(),
                )
                .child(label(display(&g.date).to_owned(), cx).w(px(92.)).truncate())
                .child(div().w(px(60.)).child(g.result.clone()))
                .child(button(
                    format!("trash-{id}"),
                    msg("trash"),
                    false,
                    cx,
                    move |s, _, cx| {
                        if s.busy.is_none() {
                            s.request(Request::Trash(id, true), cx);
                        }
                    },
                ));
        }
        let mut detail = row()
            .w_full()
            .gap(px(10.))
            .child(label(format!("#{id} · {source}"), cx).flex_shrink_0());
        if !opening.is_empty() {
            detail = detail.child(label(opening, cx).truncate().min_w_0());
        }
        if !g.tags.is_empty() {
            detail = detail.child(
                div()
                    .text_color(rgb(t.accent))
                    .truncate()
                    .min_w_0()
                    .child(g.tags.join(" · ")),
            );
        }
        if g.reports > 0 {
            detail = detail
                .child(div().flex_1())
                .child(label(format!("{} · {}", msg("review"), g.reports), cx).flex_shrink_0());
        }
        col()
            .w_full()
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(t.rule))
            .py(px(7.))
            .gap(px(3.))
            .child(head)
            .child(detail)
    }

    pub(super) fn list_panel(&self, cx: &mut Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let sidebar = self
            .sidebar(cx)
            .id("library-sections")
            .overflow_y_scroll()
            .min_h_0()
            .h_full()
            .w(px(170.))
            .flex_shrink_0()
            .pr(px(10.))
            .border_r_1()
            .border_color(rgb(t.rule));
        let mut bar = row().gap(px(5.)).w_full().min_h(px(26.)).flex_shrink_0();
        if let Section::Collection(id) = self.filter.section
            && let Some((_, name)) = self.page.collections.iter().find(|(i, _)| *i == id)
        {
            bar = bar
                .child(div().min_w_0().truncate().child(name.clone()))
                .child(button(
                    "rename-collection",
                    msg("list_rename"),
                    false,
                    cx,
                    move |s, _, cx| {
                        if s.busy.is_none() {
                            s.input(Field::Rename(id), cx);
                        }
                    },
                ))
                .child(button(
                    "delete-collection",
                    msg("list_delete"),
                    false,
                    cx,
                    move |s, _, _| {
                        if s.busy.is_none() {
                            s.confirm = Some(Confirm::Delete(id));
                        }
                    },
                ));
        }
        bar = bar
            .child(div().flex_1())
            .child(self.pagination(false, self.page.total, cx));
        let mut items = col().w_full().flex_shrink_0();
        if self.page.games.is_empty() {
            items = items.child(label(msg("empty"), cx).pt(px(22.)).text_center());
        } else {
            for game in &self.page.games {
                items = items.child(self.game_row(game, cx));
            }
        }
        let body = col()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .h_full()
            .gap(px(7.))
            .child(self.filters(cx))
            .child(bar)
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .id(SharedString::from(format!(
                        "game-list-{:?}-{}",
                        self.filter.section, self.filter.offset
                    )))
                    .overflow_y_scroll()
                    .child(items),
            );
        row()
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(11.))
            .gap(px(11.))
            .child(sidebar)
            .child(body)
    }

    pub(super) fn preview_panel(&self, cx: &mut Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let rows = self.preview.as_deref().unwrap_or_default();
        let count = rows.len();
        let chosen = self.chosen.len();
        let offset = page_start(self.skip, count);
        let mut controls = row()
            .w_full()
            .gap(px(6.))
            .flex_wrap()
            .flex_shrink_0()
            .child(button(
                "preview-all",
                msg("select"),
                false,
                cx,
                |s, _, _| {
                    if s.busy.is_none()
                        && let Some(rows) = &s.preview
                    {
                        s.chosen = rows
                            .iter()
                            .filter(|row| valid(row))
                            .map(|row| row.index)
                            .collect();
                    }
                },
            ))
            .child(button(
                "preview-none",
                msg("list_unselect"),
                false,
                cx,
                |s, _, _| {
                    if s.busy.is_none() {
                        s.chosen.clear();
                    }
                },
            ));
        if chosen > 0 && self.busy.is_none() {
            controls = controls.child(button(
                "preview-import",
                format!("{} · {chosen}", msg("selected")),
                true,
                cx,
                |s, _, cx| {
                    if s.busy.is_none() && !s.chosen.is_empty() {
                        let jobs = s.chosen.iter().copied().collect();
                        s.busy = Some(s.send(Request::Import(jobs), TaskKind::Import, cx));
                    }
                },
            ));
        }
        controls = controls
            .child(div().flex_1())
            .child(self.pagination(true, count, cx));
        let mut visible = col().w_full().flex_shrink_0();
        for item in rows.iter().skip(offset).take(db::PAGE_SIZE) {
            let i = item.index;
            let mut line = row()
                .gap(px(8.))
                .w_full()
                .py(px(5.))
                .flex_shrink_0()
                .border_b_1()
                .border_color(rgb(t.rule))
                .child(label(format!("#{i}"), cx).w(px(50.)).flex_shrink_0());
            if let Some(error) = &item.error {
                line = line.child(div().text_color(rgb(t.warning)).child(description(error)));
            } else if item.duplicate {
                line = line
                    .child(label(item.title.clone(), cx).flex_1().truncate())
                    .child(label(msg("duplicate"), cx));
            } else {
                let selected = self.chosen.contains(&i);
                let caption = format!("{}   {}", if selected { "✓" } else { "○" }, item.title);
                line = line.child(
                    button(
                        format!("preview-{i}"),
                        caption,
                        selected,
                        cx,
                        move |s, _, _| {
                            if s.busy.is_none() && !s.chosen.remove(&i) {
                                s.chosen.insert(i);
                            }
                        },
                    )
                    .flex_1()
                    .truncate()
                    .justify_start(),
                );
            }
            visible = visible.child(line);
        }
        col()
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(11.))
            .gap(px(6.))
            .child(controls)
            .child(
                col()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .id(SharedString::from(format!("preview-{offset}")))
                    .overflow_y_scroll()
                    .child(visible),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::{PreviewRow, description, page_start, valid};
    use gazchess_pgn::Error;
    #[test]
    fn preview_toggles_only_valid_unique_games_and_keeps_offending_san() {
        let mut row = PreviewRow {
            index: 1,
            title: "?".into(),
            duplicate: false,
            error: None,
        };
        assert!(valid(&row));
        row.duplicate = true;
        assert!(!valid(&row));
        row.duplicate = false;
        let illegal = Error::Illegal {
            ply: 13,
            san: "Nxd5+".into(),
        };
        let caption = description(&illegal);
        assert!(caption.contains("13") && caption.contains("Nxd5+"));
        row.error = Some(illegal);
        assert!(!valid(&row));
        assert_eq!(page_start(0, 0), 0);
        assert_eq!(page_start(50, 64), 50);
        assert_eq!(page_start(100, 50), 0);
    }
}
