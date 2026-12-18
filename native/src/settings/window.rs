use super::*;
use catalog::choice;

fn text(key: &str) -> &'static str {
    tr(&format!("sizing.{key}"))
}

pub(super) fn searchable(query: &str, section: &str) -> bool {
    let keys: &[&str] = match section {
        "widget" => &["remember_sizes", "snap_edges", "snap_distance"],
        "appearance" => &["allow_resize", "hint"],
        _ => return false,
    };
    keys.iter().any(|key| {
        key.contains(query)
            || text(key).to_lowercase().contains(query)
            || tr_en(&format!("sizing.{key}"))
                .to_lowercase()
                .contains(query)
    })
}

pub(super) fn differences(a: &Preferences, b: &Preferences) -> Vec<String> {
    let mut changes = vec![];
    for (key, old, new) in [
        (
            "allow_resize",
            a.appearance.allow_resize,
            b.appearance.allow_resize,
        ),
        ("remember_sizes", a.remember_sizes, b.remember_sizes),
        ("snap_edges", a.snap_edges, b.snap_edges),
    ] {
        if old != new {
            changes.push(format!(
                "{}    {}  →  {}",
                text(key),
                toggle(old),
                toggle(new)
            ));
        }
    }
    if a.snap_distance != b.snap_distance {
        changes.push(format!(
            "{}    {}  →  {} {}",
            text("snap_distance"),
            a.snap_distance,
            b.snap_distance,
            text("unit")
        ));
    }
    changes
}

fn switch(
    key: &'static str,
    field: fn(&mut Preferences) -> &mut bool,
    cx: &mut Context<Settings>,
) -> Div {
    let active = *field(&mut current(cx).clone());
    let default = *field(&mut Preferences::default());
    row()
        .flex_wrap()
        .child(text(key))
        .child(space())
        .child(
            choice(key, active, cx, move |_, _, cx| {
                edit(cx, |p| {
                    let v = field(p);
                    *v = !*v;
                });
            })
            .child(toggle(active)),
        )
        .child(
            choice(format!("{key}-reset"), false, cx, move |_, _, cx| {
                edit(cx, |p| *field(p) = default);
            })
            .text_size(px(11.5))
            .child(label("setting_reset")),
        )
}

impl Settings {
    pub(super) fn unlock_resize(&self, cx: &mut Context<Self>) -> Div {
        col()
            .flex_shrink_0()
            .gap(px(4.))
            .child(switch(
                "allow_resize",
                |p| &mut p.appearance.allow_resize,
                cx,
            ))
            .child(small(theme(cx)).child(text("hint")))
    }

    pub(super) fn window_settings(&self, cx: &mut Context<Self>) -> Div {
        let distance = current(cx).snap_distance;
        let step = |amount: i8, cx: &mut Context<Self>| {
            choice(format!("snap-step-{amount}"), false, cx, move |_, _, cx| {
                edit(cx, |p| {
                    p.snap_distance = p.snap_distance.saturating_add_signed(amount).min(64)
                });
            })
            .child(if amount < 0 { "−" } else { "+" })
        };
        col()
            .flex_shrink_0()
            .gap(px(4. + current(cx).appearance.spacing as f32))
            .child(switch("remember_sizes", |p| &mut p.remember_sizes, cx))
            .child(switch("snap_edges", |p| &mut p.snap_edges, cx))
            .child(
                row()
                    .flex_wrap()
                    .child(text("snap_distance"))
                    .child(space())
                    .child(
                        row()
                            .child(step(-1, cx))
                            .child(
                                div()
                                    .min_w(px(48.))
                                    .text_center()
                                    .child(format!("{distance} {}", text("unit"))),
                            )
                            .child(step(1, cx)),
                    )
                    .child(
                        choice("snap-reset", false, cx, |_, _, cx| {
                            edit(cx, |p| {
                                p.snap_distance = Preferences::default().snap_distance
                            })
                        })
                        .text_size(px(11.5))
                        .child(label("setting_reset")),
                    ),
            )
    }
}
