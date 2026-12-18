use super::{
    State,
    apply::Mode,
    cancel, check, confirm, download,
    feed::{Build, Release},
    msg,
};
use crate::{
    preferences::{current, edit, theme},
    settings::{Settings, catalog::choice},
    theme::scaled as px,
};
use gpui::{prelude::*, *};

const CHANNELS: [(&str, &str); 2] = [("stable", "channel_stable"), ("nightly", "channel_nightly")];

pub(crate) fn searchable(query: &str) -> bool {
    [
        "title",
        "channel",
        "check",
        "auto",
        "notify",
        "download_auto",
        "rollback",
        "nightly",
        "install",
        "mode_portable",
    ]
    .into_iter()
    .any(|key| msg(key).to_lowercase().contains(query))
        || CHANNELS
            .iter()
            .any(|(value, key)| value.contains(query) || msg(key).to_lowercase().contains(query))
        || "portable sha-256".contains(query)
}

fn row() -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(7.))
        .flex_shrink_0()
}

fn action(
    key: &'static str,
    active: bool,
    cx: &mut Context<Settings>,
    run: impl Fn(&mut App) + 'static,
) -> Stateful<Div> {
    choice(format!("updates-{key}"), active, cx, move |_, _, cx| {
        run(cx)
    })
    .child(msg(key))
}

fn notes(release: &Release, cx: &mut Context<Settings>) -> Div {
    let t = theme(cx);
    let link = release.build.page();
    let mut list = div().flex().flex_col().gap(px(5.)).flex_shrink_0().child(
        row()
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(release.build.title()),
            )
            .child(format!(
                "{:.1} MiB",
                release.package.size as f64 / 1048576.0
            ))
            .child(action("details", false, cx, move |cx| cx.open_url(&link))),
    );
    if release.changes.is_empty() {
        list = list.child(div().text_color(rgb(t.subtle)).child(msg("no_notes")));
    } else {
        list = list.child(
            div()
                .id("update-notes")
                .p(px(7.))
                .h(px(106.))
                .flex_shrink_0()
                .bg(rgb(t.editor))
                .overflow_y_scroll()
                .child(release.changes.clone()),
        );
    }
    list
}

pub(crate) fn panel(cx: &mut Context<Settings>) -> Div {
    let state = cx.global::<State>();
    let installed = Build::running();
    let nightly = state.nightly;
    let progress = state
        .job
        .as_ref()
        .map(|j| (j.phase, j.progress, j.worker.check().is_err()));
    let undo = state.confirmation == Some(true);
    let confirming = state.confirmation.is_some();
    let ready = state.ready;
    let rollback = state.rollback.as_ref().map(|r| r.build.title());
    let release = (if undo { &state.rollback } else { &state.offer }).clone();
    let portable = state.site.portable;
    let mode = release
        .as_ref()
        .map(|release| state.site.mode(&release.build));
    let status = state.status;
    let problem = state.problem;
    let pref = &current(cx).experience;
    let flags = [
        ("auto", pref.check_updates),
        ("download_auto", pref.download_updates),
        ("notify", pref.notify_updates),
    ];
    let t = theme(cx);
    let muted = |text: &'static str| div().text_color(rgb(t.subtle)).child(text);
    let mut body = div().flex().flex_col().flex_shrink_0().gap(px(8.)).child(
        row()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(msg("title")))
            .child(div().flex_1())
            .child(muted(msg("installed")))
            .child(installed.title())
            .when(portable, |d| d.child(msg("mode_portable"))),
    );
    if !confirming {
        let mut channel = row().child(msg("channel"));
        for (value, key) in CHANNELS {
            channel = channel.child(
                choice(
                    format!("update-{value}"),
                    nightly == (value == "nightly"),
                    cx,
                    move |_, _, cx| {
                        edit(cx, |p| p.experience.channel = value.into());
                    },
                )
                .child(msg(key)),
            );
        }
        if progress.is_none() {
            channel = channel
                .child(div().flex_1())
                .child(action("check", true, cx, check));
        }
        body = body.child(channel);
        let mut buttons = row();
        for (key, enabled) in flags {
            buttons = buttons.child(
                choice(format!("update-{key}"), enabled, cx, move |_, _, cx| {
                    edit(cx, |p| {
                        let target = match key {
                            "auto" => &mut p.experience.check_updates,
                            "download_auto" => &mut p.experience.download_updates,
                            _ => &mut p.experience.notify_updates,
                        };
                        *target = !*target;
                    });
                })
                .child(if enabled { "●" } else { "○" })
                .child(msg(key)),
            );
        }
        body = body.child(buttons);
    }
    if nightly || installed.nightly() || release.as_ref().is_some_and(|r| r.build.nightly()) {
        body = body.child(muted(msg("nightly")));
    }
    if let Some(key) = problem {
        body = body.child(div().text_color(rgb(t.warning)).child(msg(key)));
    } else if !confirming && let Some(key) = status {
        body = body.child(div().text_color(rgb(t.accent)).child(msg(key)));
    }
    if let Some((phase, percent, cancelled)) = progress {
        return body.child(
            row()
                .child(msg(phase))
                .when(phase == "downloading", |d| d.child(format!("{percent}%")))
                .child(div().flex_1())
                .when(!cancelled, |d| d.child(action("cancel", false, cx, cancel))),
        );
    }
    if let Some(release) = &release {
        body = body.child(notes(release, cx));
    }
    if confirming {
        let detail = match mode {
            Some(Mode::System) => "system",
            Some(Mode::Side) => "side",
            _ => "archive",
        };
        body = body.child(muted(msg(detail)));
        if cfg!(windows) && undo && mode == Some(Mode::System) {
            body = body.child(div().text_color(rgb(t.warning)).child(msg("msi")));
        }
        if !undo {
            body = body.child(muted(msg("backup")));
        }
        return body.child(
            row()
                .child(action("cancel", false, cx, cancel))
                .child(action("confirm", true, cx, confirm)),
        );
    }
    let mut controls = row();
    if release.is_some() {
        controls = controls.child(if ready {
            action("install", true, cx, |cx| {
                cx.global_mut::<State>().confirmation = Some(false)
            })
        } else {
            action("download", true, cx, download)
        });
    }
    if let Some(title) = rollback {
        controls = controls
            .child(action("rollback", false, cx, |cx| {
                cx.global_mut::<State>().confirmation = Some(true)
            }))
            .child(title);
    }
    body.child(controls)
}

#[cfg(test)]
mod tests {
    use super::CHANNELS;
    use gazchess_i18n::{LANGUAGES, translations};

    #[test]
    fn channel_values_stay_canonical_but_use_localized_display_labels() {
        assert_eq!(CHANNELS.map(|(value, _)| value), ["stable", "nightly"]);
        for key in CHANNELS
            .map(|(_, key)| key)
            .into_iter()
            .chain(["mode_portable"])
        {
            let labels = translations(&format!("updates.{key}"));
            assert_eq!(labels.len(), LANGUAGES.len());
            assert_ne!(labels[0], labels[1]);
        }
    }
}
