use super::profiles::Input;
use super::*;
use crate::{
    preferences::theme,
    recording::piece,
    settings::{Settings, catalog::choice},
    theme::{MONO, scaled as px},
};
use gazchess_i18n::{messages::notice, tr, tr_en};
use gpui::{
    ClipboardEntry, Div, ObjectFit, PathPromptOptions, Stateful, Styled, div, img, prelude::*, rgb,
};
fn msg(key: &str) -> &'static str {
    tr(&format!("vision.{key}"))
}
pub(crate) fn differences(
    a: &gazchess_settings::CaptureSettings,
    b: &gazchess_settings::CaptureSettings,
) -> Vec<String> {
    let mut changes = vec![];
    let mut add = |key: &str, x: String, y: String| {
        if x != y {
            changes.push(format!("{}    {} → {}", msg(key), x, y))
        }
    };
    add("source", msg(&a.source).into(), msg(&b.source).into());
    add("monitor", a.display.clone(), b.display.clone());
    add("trust", msg(&a.trust).into(), msg(&b.trust).into());
    add(
        "interval",
        a.interval_ms.to_string(),
        b.interval_ms.to_string(),
    );
    add(
        "threshold",
        a.threshold.to_string(),
        b.threshold.to_string(),
    );
    let region = |p: &gazchess_settings::CaptureSettings| {
        format!("{} {}", if p.remember_region { "✓" } else { "–" }, p.region)
    };
    add("remember", region(a), region(b));
    add("profiles", a.calibration.clone(), b.calibration.clone());
    changes
}
pub(crate) fn searchable(q: &str) -> bool {
    [
        "source",
        "area",
        "window",
        "image",
        "trust",
        "calibrate",
        "diagnostics",
        "profiles",
        "privacy",
        "threshold",
        "interval",
    ]
    .into_iter()
    .any(|key| {
        [msg(key), tr_en(&format!("vision.{key}"))]
            .iter()
            .any(|m| m.to_lowercase().contains(q))
    })
}
fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap(px(5.))
        .flex_shrink_0()
}
fn col() -> Div {
    div().flex().flex_col().gap(px(8.)).flex_shrink_0()
}
fn dim(cx: &App) -> Div {
    div().text_color(rgb(theme(cx).subtle)).text_size(px(11.5))
}
fn control(
    id: &'static str,
    active: bool,
    cx: &mut Context<Settings>,
    f: impl Fn(&mut Context<Settings>) + 'static,
) -> Stateful<Div> {
    choice(format!("vision-{id}"), active, cx, move |_, _, cx| f(cx)).child(if id.contains('.') {
        tr(id)
    } else {
        msg(id)
    })
}

fn image(input: Input, preview: bool, cx: &mut App) {
    sync_source(cx);
    if busy(cx) {
        cx.global_mut::<State>().status = "vision_package.busy".into();
        return;
    }
    if !preview && state(cx).draft.is_some() {
        cx.global_mut::<State>().status = "vision.review".into();
        return;
    }
    if !preview && !vision_package::available(cx) {
        cx.global_mut::<State>().status = "vision_package.missing".into();
        return;
    }
    let game = state(cx).game.clone();
    let threshold = current(cx).capture.threshold;
    let cal = profile(cx).ok().flatten();
    let s = cx.global_mut::<State>();
    let snapshot = s.snapshot(match &input {
        Input::Screen(m) => Some(geometry(*m)),
        _ => None,
    });
    s.preview = None;
    if !preview {
        s.diagnostics = None;
        if let Some(t) = s.training.as_mut() {
            t.verified = false;
        }
    }
    let screen = matches!(&input, Input::Screen(_));
    job(cx, move || {
        let run = || {
            if preview {
                input.preview()
            } else {
                input.analyze(game, threshold, cal)
            }
        };
        if screen {
            crate::capture::with_stream(run)
        } else {
            run()
        }
    });
    cx.global_mut::<State>().snapshot = Some(snapshot);
}
fn browse(cx: &mut Context<Settings>) {
    sync_source(cx);
    let snapshot = state(cx).snapshot(None);
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(msg("open").into()),
    });
    cx.spawn(async move |view, cx| {
        if let Ok(Ok(Some(mut items))) = paths.await
            && let Some(file) = items.pop()
        {
            let _ = view.update(cx, |_, cx| {
                sync_source(cx);
                if state(cx).snapshot_current(&snapshot) {
                    image(Input::Path(file), false, cx);
                    cx.notify();
                }
            });
        }
    })
    .detach();
}
fn paste(cx: &mut Context<Settings>) {
    let bytes = cx.read_from_clipboard().and_then(|i| {
        i.entries.into_iter().find_map(|e| {
            if let ClipboardEntry::Image(i) = e {
                Some(i.bytes)
            } else {
                None
            }
        })
    });
    if let Some(bytes) = bytes {
        image(Input::Bytes(bytes), false, cx)
    } else {
        cx.global_mut::<State>().status = "vision.image_error".into();
    }
}
fn modify(cx: &mut App, id: u64, f: impl FnOnce(&mut Draft)) {
    let s = cx.global_mut::<State>();
    if s.job.is_none()
        && let Some(draft) = s.draft.as_mut().filter(|d| d.id == id)
    {
        if let Some(t) = s.training.as_mut() {
            t.verified = false;
        }
        f(draft);
        s.status.clear();
    }
}
fn load(game: Game, id: u64, cx: &mut App) {
    modify(cx, id, |d| {
        d.reading.pieces = game.pieces();
        if d.flipped {
            d.reading.pieces.reverse();
        }
        d.white = game.white_turn();
        d.fen = Some(game);
        d.flagged.clear();
    });
}

fn review(d: Draft, cx: &mut Context<Settings>) -> Div {
    let id = d.id;
    let t = theme(cx);
    let mut grid = col().gap_0().w(px(242.));
    for r in 0..8 {
        let mut rank = row().gap_0().child(
            dim(cx)
                .w(px(18.))
                .child((if d.flipped { r + 1 } else { 8 - r }).to_string()),
        );
        for f in 0..8 {
            let i = r * 8 + f;
            rank = rank.child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .bg(rgb(if (r + f) % 2 == 0 { t.light } else { t.dark }))
                    .when(d.flagged.contains(&i), |tile| {
                        tile.border_2().border_color(rgb(t.warning))
                    })
                    .id(("vision-square", i))
                    .cursor_pointer()
                    .hover(move |tile| tile.border_2().border_color(rgb(t.accent)))
                    .on_click(cx.listener(move |_, _, _, cx| {
                        modify(cx, id, |d| {
                            d.reading.pieces[i] = d.brush;
                            d.flagged.retain(|&j| j != i);
                        });
                        cx.notify();
                    }))
                    .child(piece(d.reading.pieces[i])),
            );
        }
        grid = grid.child(rank);
    }
    grid = grid.child(row().gap_0().pl(px(18.)).children((0..8).map(|i| {
        dim(cx)
            .w(px(28.))
            .text_center()
            .child(((b'a' + if d.flipped { 7 - i } else { i }) as char).to_string())
    })));
    let mut tools = col()
        .w(px(247.))
        .gap(px(5.))
        .child(dim(cx).child(msg("edit")));
    for items in ["PNBRQK.", "pnbrqk"] {
        let mut line = row().gap(px(3.));
        for ch in items.chars() {
            let c = choice(
                format!("vision-brush-{ch}"),
                d.brush == ch,
                cx,
                move |_, _, cx| modify(cx, id, |d| d.brush = ch),
            )
            .w(px(31.))
            .px_0();
            line = line.child(if ch == '.' {
                c.child("×")
            } else {
                c.child(piece(ch))
            });
        }
        tools = tools.child(line);
    }
    tools = tools
        .child(
            row()
                .child(control(
                    if d.white {
                        "game.white_turn"
                    } else {
                        "game.black_turn"
                    },
                    false,
                    cx,
                    move |cx| modify(cx, id, |d| d.white = !d.white),
                ))
                .child(control(
                    if d.flipped {
                        "game.black_bottom"
                    } else {
                        "game.white_bottom"
                    },
                    false,
                    cx,
                    move |cx| modify(cx, id, |d| d.flipped = !d.flipped),
                )),
        )
        .child(
            row()
                .child(control("fen", false, cx, move |cx| {
                    if let Some(game) = cx
                        .read_from_clipboard()
                        .and_then(|i| i.text())
                        .and_then(|s| Game::from_fen(s.trim()).ok())
                    {
                        load(game, id, cx)
                    } else {
                        cx.global_mut::<State>().status = "fen.invalid".into()
                    }
                }))
                .child(control("known", false, cx, move |cx| {
                    load(state(cx).game.clone(), id, cx)
                })),
        );
    if d.frame.is_some() {
        let mut line = row().child(control("calibrate", false, cx, move |cx| {
            let Some(d) = state(cx).draft.as_ref().filter(|d| d.id == id) else {
                return;
            };
            let Some(frame) = d.frame.as_ref() else {
                return;
            };
            if d.resolve(&state(cx).game).is_none() {
                cx.global_mut::<State>().status = "vision.invalid".into();
                return;
            }
            let sig = signature(current(cx));
            let (pieces, flipped, frame) = (d.pieces(), d.flipped, frame.clone());
            job(cx, move || {
                Training::learn(&frame, pieces, flipped, sig)
                    .map(Box::new)
                    .map(Output::Model)
            });
        }));
        if state(cx).training.is_some() {
            line = line.child(control("check", false, cx, move |cx| {
                let s = state(cx);
                let Some(d) = s.draft.clone().filter(|d| d.id == id) else {
                    return;
                };
                let Some(frame) = d.frame.clone() else { return };
                let Some(t) = s.training.clone() else { return };
                if d.resolve(&s.game).is_none() {
                    cx.global_mut::<State>().status = "vision.invalid".into();
                    return;
                }
                job(cx, move || {
                    t.verify(&frame, d.pieces(), d.flipped)
                        .map(Output::Validated)
                });
            }));
        }
        tools = tools.child(line);
    }
    let valid = d.resolve(&state(cx).game).is_some();
    tools = tools.child(
        row()
            .child(control("fen.apply", valid, cx, move |cx| {
                request_accept(cx, id)
            }))
            .child(control("fen.cancel", false, cx, move |cx| {
                cx.global_mut::<State>().request = Some(Action::Reject(id))
            })),
    );
    row().gap(px(18.)).child(grid).child(tools)
}
fn sources(cx: &mut Context<Settings>) -> Div {
    let p = current(cx).capture.clone();
    let mut controls = col();
    let mut kinds = row();
    for kind in ["monitor", "area", "window", "image", "recording"] {
        kinds = kinds.child(
            choice(
                format!("source-{kind}"),
                p.source == kind,
                cx,
                move |s, _, cx| {
                    edit(cx, |p| p.capture.source = kind.into());
                    sync_source(cx);
                    if kind == "recording" {
                        s.go_to(("recording", gazchess_settings::Task::Session, false), cx);
                    }
                },
            )
            .child(msg(kind)),
        );
    }
    controls = controls.child(kinds);
    if p.source == "image" {
        return controls.child(
            row()
                .child(control("open", true, cx, browse))
                .child(control("paste", false, cx, paste)),
        );
    }
    if p.source == "recording" {
        return controls.child(
            choice("video-link", false, cx, |s, _, cx| {
                s.go_to(("recording", gazchess_settings::Task::Session, false), cx)
            })
            .child(tr("settings.recording")),
        );
    }
    let win = p.source == "window";
    let mut displays = col()
        .gap(px(3.))
        .max_h(px(110.))
        .flex_shrink_0()
        .id("vision-sources")
        .overflow_y_scroll();
    if !win {
        let size = state(cx)
            .widget
            .map(|m| format!("    {} × {}", m.width(), m.height()))
            .unwrap_or_default();
        displays = displays.child(
            control("auto", p.display == "auto", cx, |cx| {
                edit(cx, |p| p.capture.display = "auto".into());
                sync_source(cx);
            })
            .justify_start()
            .child(size),
        );
    }
    for source in state(cx)
        .sources
        .clone()
        .into_iter()
        .filter(|s| s.window == win)
    {
        let m = source.monitor;
        let id = source.id;
        let active = if win {
            state(cx).window == id
        } else {
            p.display == id
        };
        displays = displays.child(
            choice(format!("source-{id}"), active, cx, move |_, _, cx| {
                if win {
                    cx.global_mut::<State>().window = id.clone()
                } else {
                    edit(cx, |p| p.capture.display = id.clone())
                }
                sync_source(cx);
            })
            .justify_start()
            .child(div().truncate().flex_1().min_w_0().child(source.title))
            .child(format!("{} × {}", m.width(), m.height())),
        );
    }
    controls = controls.child(displays);
    let mut line = row().child(control("reload", false, cx, refresh));
    if selected(cx).is_some() {
        line = line
            .child(control("preview", false, cx, |cx| {
                if let Some(m) = selected(cx) {
                    image(Input::Screen(m), true, cx);
                }
            }))
            .child(control("snapshot", false, cx, |cx| {
                if let Some(m) = selected(cx) {
                    image(Input::Screen(m), false, cx);
                }
            }));
    }
    if p.source == "area" {
        line = line.child(control("pick", false, cx, |cx| {
            cx.global_mut::<State>().request = Some(Action::Pick)
        }));
        controls = controls.child(control("remember", p.remember_region, cx, |cx| {
            edit(cx, |p| {
                p.capture.remember_region = !p.capture.remember_region;
                if !p.capture.remember_region {
                    p.capture.region.clear()
                }
            })
        }));
    }
    if !state(cx).live {
        line = line.child(control("start", true, cx, |cx| {
            cx.global_mut::<State>().request = Some(Action::Start)
        }));
    }
    controls.child(line)
}
fn refresh(cx: &mut Context<Settings>) {
    refresh_sources(cx);
}

fn profiles(cx: &mut Context<Settings>) -> Div {
    let p = current(cx).clone();
    let mut list = col()
        .child(msg("profiles"))
        .child(dim(cx).child(msg("how")));
    list = list.child(
        control("automatic", p.capture.calibration.is_empty(), cx, |cx| {
            edit(cx, |p| p.capture.calibration.clear())
        })
        .justify_start(),
    );
    let sig = signature(&p);
    let entries = state(cx)
        .profiles
        .iter()
        .map(|p| (p.id.clone(), p.name.clone(), p.signature == sig))
        .collect::<Vec<_>>();
    for (id, name, ok) in entries {
        let handle = id.clone();
        let remove = state(cx).confirm_delete.as_ref() == Some(&id);
        let mut line = row();
        if ok {
            line = line.child(
                choice(
                    format!("profile-{id}"),
                    p.capture.calibration == id,
                    cx,
                    move |_, _, cx| edit(cx, |p| p.capture.calibration = handle.clone()),
                )
                .flex_1()
                .min_w_0()
                .child(div().truncate().child(name)),
            );
        } else {
            line = line.child(
                dim(cx)
                    .flex_1()
                    .child(format!("{name} · {}", msg("recheck"))),
            );
        }
        let text = if remove {
            tr("fen.apply")
        } else {
            msg("remove")
        };
        list = list.child(
            line.child(
                choice(format!("remove-{id}"), remove, cx, move |_, _, cx| {
                    if !remove {
                        cx.global_mut::<State>().confirm_delete = Some(id.clone());
                        return;
                    }
                    if state(cx).job.is_some() {
                        return;
                    }
                    let dir = root(cx);
                    if current(cx).capture.calibration == id {
                        edit(cx, |p| p.capture.calibration.clear())
                    }
                    let id = id.clone();
                    job(cx, move || profiles::remove(&dir, &id));
                })
                .child(text),
            ),
        );
    }
    list
}
fn diagnostics(cx: &App) -> Div {
    let t = theme(cx);
    let mut section = col().child(msg("diagnostics"));
    let Some(info) = &state(cx).diagnostics else {
        return section.child(dim(cx).child(msg("none")));
    };
    let Region { x, y, side } = info.region;
    let label = format!(
        "{} · {} · ({x}, {y}) · {side} × {side} · {:.1} ms",
        info.source,
        info.reading.backend,
        info.elapsed.as_secs_f64() * 1000.
    );
    section = section.child(dim(cx).font_family(MONO).child(label));
    if info.reading.confidence.is_some() {
        section = section.child(dim(cx).child(msg("confidence")));
    }
    let mut grid = col().gap(px(1.));
    for r in 0..8 {
        let mut line = row().gap(px(1.));
        for f in 0..8 {
            let i = r * 8 + f;
            let mut value = info.reading.pieces[i].to_string();
            if let Some(prob) = info.reading.confidence {
                value += &format!(" {:2.0}", prob[i] * 100.);
            }
            line = line.child(
                div()
                    .font_family(MONO)
                    .text_size(px(11.))
                    .text_center()
                    .bg(rgb(if (r + f) % 2 == 0 {
                        t.panel
                    } else {
                        t.selected
                    }))
                    .w(px(60.))
                    .child(value),
            );
        }
        grid = grid.child(line);
    }
    section.child(grid)
}

pub(crate) fn panel(cx: &mut Context<Settings>) -> Div {
    let t = theme(cx);
    let p = current(cx).capture.clone();
    let mut d = col();
    if state(cx).live {
        d = d.child(
            row()
                .child(dim(cx).flex_1().child(msg("next")))
                .child(control("capture.stop_short", true, cx, |cx| {
                    cx.global_mut::<State>().request = Some(Action::Stop)
                })),
        );
    }
    if state(cx).job.is_some() {
        d = d.child(dim(cx).child("…"));
    }
    if !state(cx).status.is_empty() {
        let text = &state(cx).status;
        let message = if text.starts_with("vision_package.") || text.starts_with("fen.") {
            tr(text).to_string()
        } else if text.starts_with("vision.") || text.starts_with("sources.") {
            notice(text, true).text
        } else {
            notice(text, true).hint
        };
        d = d.child(dim(cx).text_color(rgb(t.warning)).child(message));
    }
    if let Some(draft) = state(cx).draft.clone() {
        d = d.child(review(draft, cx));
    }
    if state(cx).training.as_ref().is_some_and(|t| t.verified) {
        let name = if state(cx).profile_name.is_empty() {
            format!("Vision {}", state(cx).profiles.len() + 1)
        } else {
            state(cx).profile_name.clone()
        };
        let save = name.clone();
        d = d.child(
            row()
                .child(div().min_w_0().flex_1().truncate().child(name))
                .child(control("name", false, cx, |cx| {
                    if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                        cx.global_mut::<State>().profile_name = text
                            .trim()
                            .chars()
                            .filter(|c| !c.is_control())
                            .take(40)
                            .collect();
                    }
                }))
                .child(control("save", true, cx, move |cx| {
                    let dir = root(cx);
                    let name = save.clone();
                    if state(cx).job.is_none()
                        && let Some(training) = state(cx).training.clone()
                    {
                        job(cx, move || profiles::save(&dir, name, training));
                    }
                })),
        );
    }
    d = d.child(sources(cx));
    if let Some(thumb) = state(cx).preview.clone() {
        d = d.child(
            img(thumb)
                .h(px(174.))
                .w_full()
                .object_fit(ObjectFit::Contain),
        );
    }
    let mut line = row().child(div().flex_1().child(msg("trust")));
    for mode in ["balanced", "strict", "manual"] {
        line = line.child(control(mode, p.trust == mode, cx, move |cx| {
            edit(cx, |p| p.capture.trust = mode.into())
        }));
    }
    let advanced = state(cx).advanced;
    d = d.child(line).child(
        control("advanced", advanced, cx, |cx| {
            cx.global_mut::<State>().advanced = !state(cx).advanced
        })
        .justify_start(),
    );
    if advanced {
        for (key, value, step) in [
            ("interval", i32::from(p.interval_ms), 10),
            ("threshold", i32::from(p.threshold), 1),
        ] {
            let mut line = row()
                .child(div().flex_1().child(msg(key)))
                .child(div().font_family(MONO).child(value.to_string()));
            for delta in [-step, step] {
                line = line.child(
                    choice(
                        format!("vision-{key}-{delta}"),
                        false,
                        cx,
                        move |_, _, cx| {
                            edit(cx, |p| {
                                let c = &mut p.capture;
                                if key == "threshold" {
                                    c.threshold =
                                        (i32::from(c.threshold) + delta).clamp(40, 99) as u8
                                } else {
                                    c.interval_ms =
                                        (i32::from(c.interval_ms) + delta).clamp(40, 2000) as u16
                                }
                            })
                        },
                    )
                    .w(px(32.))
                    .child(if delta > 0 { "+" } else { "−" }),
                );
            }
            d = d.child(line);
        }
        d = d.child(diagnostics(cx)).child(profiles(cx));
    }
    d.child(dim(cx).child(msg("privacy"))).child(
        choice("vision-present", false, cx, |_, w, cx| {
            cx.global_mut::<State>().request = Some(Action::Present);
            w.minimize_window();
        })
        .child(msg("present")),
    )
}
