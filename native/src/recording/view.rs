use super::{px, *};

const PAGE: usize = 8;
fn stamp(ms: u64) -> String {
    format!("{:02}:{:02}.{:03}", ms / 60000, ms / 1000 % 60, ms % 1000)
}
fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.))
        .flex_shrink_0()
}
fn col() -> Div {
    div().flex().flex_col().gap(px(7.)).flex_shrink_0()
}

fn action(
    id: &'static str,
    caption: &'static str,
    active: bool,
    cx: &mut Context<Settings>,
    f: impl Fn(&mut Context<Settings>) + 'static,
) -> Stateful<Div> {
    choice(format!("recording-{id}"), active, cx, move |_, _, cx| f(cx)).child(caption)
}

fn edit(cx: &mut Context<Settings>, f: impl FnOnce(&mut Review) -> Result<()>) {
    let s = cx.global_mut::<Recording>();
    let Some(review) = &mut s.review else { return };
    s.notice = f(review).err();
    s.page = 0;
    s.exported = None;
}

fn candidate(cx: &mut Context<Settings>, f: impl FnOnce(&mut Candidate)) {
    edit(cx, |r| {
        if let Some(c) = &mut r.pending {
            f(c);
        }
        Ok(())
    });
}

fn paste(cx: &mut Context<Settings>, fen: bool) {
    let text = cx
        .read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default();
    edit(cx, |r| {
        if fen {
            r.pending.as_mut().ok_or("missing")?.fen(&text)
        } else {
            r.insert(&text)
        }
    });
}

pub(crate) fn piece(ch: char) -> Div {
    let mut tile = div().size(px(24.)).flex_shrink_0();
    if let Some(i) = "PNBRQKpnbrqk".find(ch) {
        let pieces = crate::pieces::Set::builtin("classic").unwrap();
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="60" height="60" viewBox="0 0 60 60">{}</svg>"#,
            pieces.svg(i)
        );
        tile = tile.child(
            img(Arc::new(Image::from_bytes(
                ImageFormat::Svg,
                svg.into_bytes(),
            )))
            .size(px(24.)),
        );
    }
    tile
}

fn grid(cells: [char; 64], weak: u64, cx: &mut Context<Settings>) -> Div {
    let t = theme(cx);
    let mut grid = col().gap_0().w(px(242.));
    for rank in 0..8 {
        let mut line = row().gap_0().child(
            div()
                .w(px(18.))
                .text_size(px(11.))
                .child((8 - rank).to_string()),
        );
        for file in 0..8 {
            let i = rank * 8 + file;
            line = line.child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .bg(rgb(if (rank + file) % 2 == 0 {
                        t.light
                    } else {
                        t.dark
                    }))
                    .when(weak & (1 << i) != 0, |d| {
                        d.border_2().border_color(rgb(t.warning))
                    })
                    .id(("recording-square", i))
                    .cursor_pointer()
                    .hover(move |d| d.border_2().border_color(rgb(t.accent)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        edit(cx, |r| {
                            if let Some(c) = &mut r.pending {
                                c.set_piece(i, r.tool);
                            }
                            Ok(())
                        });
                        cx.notify();
                    }))
                    .child(piece(cells[i])),
            );
        }
        grid = grid.child(line);
    }
    grid.child(
        row()
            .gap_0()
            .pl(px(18.))
            .children("abcdefgh".chars().map(|f| {
                div()
                    .w(px(28.))
                    .text_center()
                    .text_size(px(11.))
                    .child(f.to_string())
            })),
    )
}

fn issue(c: Candidate, tool: char, started: bool, cx: &mut Context<Settings>) -> Div {
    let t = theme(cx);
    let time = if c.at == c.end {
        stamp(c.at)
    } else {
        format!("{} – {}", stamp(c.at), stamp(c.end))
    };
    let mut d = col().child(
        row()
            .child(
                div()
                    .font_family(MONO)
                    .text_color(rgb(t.accent))
                    .child(time),
            )
            .child(div().flex_1().min_w_0().child(message(c.reason))),
    );
    if let Some(cells) = c.cells {
        let mut tools = col()
            .flex_1()
            .min_w_0()
            .child(
                row()
                    .flex_wrap()
                    .child(action("rotate", tr("widget.flip"), false, cx, |cx| {
                        candidate(cx, Candidate::rotate)
                    }))
                    .child(if c.flipped {
                        tr("game.black_bottom")
                    } else {
                        tr("game.white_bottom")
                    }),
            )
            .child(row().flex_wrap().children([true, false].map(|white| {
                action(
                    if white { "white" } else { "black" },
                    tr(if white {
                        "game.white_turn"
                    } else {
                        "game.black_turn"
                    }),
                    white == c.white,
                    cx,
                    move |cx| {
                        candidate(cx, |c| {
                            c.white = white;
                            c.exact = None;
                        });
                    },
                )
            })))
            .child(
                div()
                    .text_size(px(11.5))
                    .text_color(rgb(t.subtle))
                    .child(message("edit")),
            );
        for group in ["PNBRQK", "pnbrqk"] {
            tools = tools.child(row().gap(px(4.)).children(group.chars().map(|ch| {
                choice(
                    format!("recording-tool-{ch}"),
                    tool == ch,
                    cx,
                    move |_, _, cx| {
                        edit(cx, |r| {
                            r.tool = ch;
                            Ok(())
                        });
                    },
                )
                .w(px(34.))
                .px_0()
                .child(piece(ch))
            })));
        }
        tools = tools.child(
            row()
                .flex_wrap()
                .child(action("erase", message("erase"), tool == '.', cx, |cx| {
                    edit(cx, |r| {
                        r.tool = '.';
                        Ok(())
                    })
                }))
                .child(action(
                    "fen",
                    tr("settings.paste_fen"),
                    c.exact.is_some(),
                    cx,
                    |cx| paste(cx, true),
                )),
        );
        d = d.child(
            row()
                .items_start()
                .gap(px(12.))
                .child(grid(cells, c.weak, cx))
                .child(tools),
        );
    } else {
        d = d.child(
            row().child(action("fen", tr("settings.paste_fen"), false, cx, |cx| {
                paste(cx, true)
            })),
        );
    }
    let mut buttons = row().flex_wrap();
    if c.cells.is_some() {
        buttons = buttons.child(action("accept", message("accept"), true, cx, |cx| {
            edit(cx, |r| r.accept(false))
        }));
        if started {
            buttons = buttons.child(action("split", message("split"), false, cx, |cx| {
                edit(cx, |r| r.accept(true))
            }));
        }
    }
    if started {
        buttons = buttons
            .child(action("move", message("move"), false, cx, |cx| {
                paste(cx, false)
            }))
            .child(action("undo", tr("widget.undo"), false, cx, |cx| {
                edit(cx, |r| {
                    r.undo();
                    Ok(())
                })
            }));
    }
    buttons = buttons.child(action("skip", message("skip"), false, cx, |cx| {
        edit(cx, |r| {
            r.skip();
            Ok(())
        })
    }));
    d.child(buttons).child(
        div()
            .text_size(px(11.5))
            .text_color(rgb(t.subtle))
            .child(message(if started { "hint" } else { "initial" })),
    )
}

fn line(cx: &mut Context<Settings>) -> Div {
    let t = theme(cx);
    let state = cx.global::<Recording>();
    let Some(r) = &state.review else { return div() };
    let Some(line) = r.lines.get(r.index) else {
        return div();
    };
    let (index, count) = (r.index, r.lines.len());
    let total = line.moves.len();
    let pages = total.div_ceil(PAGE).max(1);
    let page = state.page.min(pages - 1);
    let end = total.saturating_sub(page * PAGE);
    let moves = line.moves[end.saturating_sub(PAGE)..end]
        .iter()
        .map(|(at, san)| format!("{}  {san}", stamp(*at)))
        .collect::<Vec<_>>();
    let title = format!(
        "{} {}/{} · {} · {} {}",
        message("fragment"),
        index + 1,
        count,
        stamp(line.start),
        total,
        message("plies")
    );
    let complete = r.complete_line();
    let confirmed = line.confirmed;
    let root = (complete && !confirmed)
        .then(|| line.game.at_ply(0))
        .flatten();
    let mut heading = row().flex_wrap().child(title).child(div().flex_1());
    if index > 0 {
        heading = heading.child(action("prev", "←", false, cx, |cx| {
            edit(cx, |r| {
                r.index -= 1;
                Ok(())
            })
        }));
    }
    if index + 1 < count {
        heading = heading.child(action("next", "→", false, cx, |cx| {
            edit(cx, |r| {
                r.index += 1;
                Ok(())
            })
        }));
    }
    let mut d = col().child(heading);
    if !moves.is_empty() {
        d = d.child(
            row()
                .flex_wrap()
                .bg(rgb(t.panel))
                .p(px(7.))
                .font_family(MONO)
                .text_size(px(11.5))
                .children(moves.into_iter().map(|m| div().w(px(155.)).child(m))),
        );
    }
    let mut controls = row().flex_wrap();
    if page + 1 < pages {
        controls = controls.child(action("older", "‹", false, cx, |cx| {
            cx.global_mut::<Recording>().page += 1
        }));
    }
    if pages > 1 {
        controls = controls.child(format!("{} / {pages}", pages - page));
    }
    if page > 0 {
        controls = controls.child(action("newer", "›", false, cx, |cx| {
            cx.global_mut::<Recording>().page -= 1
        }));
    }
    controls = controls.child(action("copy", tr("fen.copy_current"), false, cx, |cx| {
        if let Some(r) = &cx.global::<Recording>().review {
            cx.write_to_clipboard(ClipboardItem::new_string(r.lines[r.index].game.fen()));
        }
    }));
    if complete {
        if confirmed {
            controls = controls
                .child(action("save", message("save"), true, cx, save))
                .child(
                    choice("recording-library", true, cx, |_, w, cx| archive(w, cx))
                        .child(tr("library.list_save")),
                );
        } else {
            if let Some(game) = root {
                d = d
                    .child(div().text_size(px(11.5)).child(tr("library.vision")))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_family(MONO)
                            .child(game.pgn_fen()),
                    );
            }
            controls = controls.child(action("confirm", message("confirm"), false, cx, |cx| {
                edit(cx, |r| {
                    if !r.complete_line() {
                        return Err("gap");
                    }
                    r.lines[r.index].confirmed = true;
                    Ok(())
                })
            }));
        }
    }
    d.child(controls)
}

pub(crate) fn panel(cx: &mut Context<Settings>) -> Div {
    let t = theme(cx);
    let s = cx.global::<Recording>();
    let mut root = col();
    if let Some(job) = &s.job {
        let at = job.progress.elapsed.load(Relaxed);
        let total = job.progress.duration.load(Relaxed);
        let status = if total > 0 {
            format!("{} / {}", stamp(at), stamp(total))
        } else {
            stamp(at)
        };
        if total > 0 {
            root = root.child(
                div().h(px(4.)).bg(rgb(t.rule)).child(
                    div()
                        .h_full()
                        .bg(rgb(t.accent))
                        .w(relative((at as f32 / total as f32).min(1.))),
                ),
            );
        }
        return root.child(
            row()
                .child(message("reading"))
                .child(status)
                .child(div().flex_1())
                .child(action("stop", tr("fen.cancel"), false, cx, |cx| cancel(cx))),
        );
    }
    if s.saving {
        return root.child(message("saving"));
    }
    let input = s.path.clone();
    let decoder = s.decoder.clone();
    let region = s.region;
    let approval = s.approval;
    let notice = s.notice;
    let output = s.exported.clone();
    let review = s.review.as_ref();
    let pending = review.and_then(|r| {
        r.pending
            .clone()
            .filter(|_| r.index + 1 >= r.lines.len())
            .map(|p| (p, r.tool, !r.lines.is_empty()))
    });
    let complete = review.is_some_and(Review::done);
    let empty = review.is_some_and(|r| r.lines.is_empty() && r.done());
    let reviewing = review.is_some();
    if let Some(path) = input.as_ref() {
        root = root.child(div().text_size(px(11.5)).child(path.display().to_string()));
    }
    if !reviewing {
        if let Some(ref path) = decoder {
            root = root.child(
                div()
                    .text_size(px(11.5))
                    .child(format!("FFmpeg · {}", path.display())),
            );
        }
        if approval {
            return root
                .child(div().text_color(rgb(t.warning)).child(message("approve")))
                .child(
                    row()
                        .child(action("yes", message("run"), false, cx, |cx| start(cx)))
                        .child(action("no", tr("fen.cancel"), false, cx, |cx| {
                            cx.global_mut::<Recording>().approval = false
                        })),
                );
        }
        root = root.child(
            div()
                .text_size(px(11.5))
                .text_color(rgb(t.subtle))
                .child(message("help")),
        );
        let mut controls = row()
            .flex_wrap()
            .child(action("choose", message("choose"), false, cx, |cx| {
                choose(false, cx)
            }))
            .child(action(
                "decoder",
                message("decoder"),
                decoder.is_some(),
                cx,
                |cx| choose(true, cx),
            ));
        if decoder.is_some() {
            controls = controls.child(action("builtin", "MJPEG AVI", false, cx, |cx| {
                cx.global_mut::<Recording>().decoder = None
            }));
        }
        if input.is_some() {
            let regions = [
                (Region::Full, "full"),
                (Region::Left, "left"),
                (Region::Right, "right"),
                (Region::Top, "top"),
                (Region::Bottom, "bottom"),
            ];
            root = root.child(
                row()
                    .flex_wrap()
                    .child(tr("vision.area"))
                    .children(regions.map(|(area, key)| {
                        action(key, message(key), area == region, cx, move |cx| {
                            let s = cx.global_mut::<Recording>();
                            s.region = area;
                            s.notice = None;
                        })
                    })),
            );
            controls = controls.child(action("run", message("read"), true, cx, |cx| start(cx)));
        }
        root = root.child(controls);
    }
    if let Some((c, tool, started)) = pending {
        root = root.child(issue(c, tool, started, cx));
    }
    if let Some(key) = notice {
        root = root.child(div().text_color(rgb(t.warning)).child(message(key)));
    }
    if complete {
        root = root.child(message(if empty { "missing" } else { "complete" }));
    }
    if reviewing {
        root = root.child(line(cx));
        if let Some(path) = output {
            root = root.child(
                div()
                    .text_color(rgb(t.accent))
                    .child(path.display().to_string()),
            );
        }
        root = root.child(
            row().child(action("close", message("discard"), false, cx, |cx| {
                cancel(cx)
            })),
        );
    }
    root
}
