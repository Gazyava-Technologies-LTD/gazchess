use super::*;
use crate::{alerts, audio, library};
use gazchess_settings::{Experience, Volume};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OptionKey {
    TrayClose,
    TrayMin,
    Destination(bool),
    Quiet,
    Note,
    Sound,
    Pack(bool),
    Gain(i16),
    Preview,
    Changes,
    Autosave,
    Clean(bool),
    Confirm(bool),
    Cancel,
}
fn msg(key: &str) -> &'static str {
    tr(&format!("experience.{key}"))
}
pub(super) fn searchable(query: &str, section: &str) -> bool {
    let keys: &[&str] = match section {
        "general" => &[
            "audio",
            "volume",
            "notifications",
            "inside",
            "desktop",
            "quiet",
            "privacy",
            "clear_cache",
            "clear_history",
            "changes",
            "show_changes",
            "config",
            "welcome",
            "setup",
            "tutorial",
        ],
        "widget" => &["close_tray", "min_tray"],
        _ => return false,
    };
    (section == "general"
        && (query == "toml" || tr("library.autosave").to_lowercase().contains(query)))
        || keys.iter().any(|key| {
            gazchess_i18n::translations(&format!("experience.{key}"))
                .iter()
                .any(|s| s.to_lowercase().contains(query))
        })
}
fn chip(
    action: OptionKey,
    caption: impl Into<SharedString>,
    selected: bool,
    cx: &mut Context<Settings>,
) -> Stateful<Div> {
    button(Control::Desktop(action), selected, cx).child(caption.into())
}
fn switch(key: &str, action: OptionKey, enabled: bool, cx: &mut Context<Settings>) -> Div {
    row()
        .flex_wrap()
        .justify_between()
        .child(msg(key))
        .child(chip(action, toggle(enabled), enabled, cx))
}
pub(super) fn tray(cx: &mut Context<Settings>) -> Div {
    let p = current(cx).experience.clone();
    col()
        .gap(px(6.))
        .child(switch(
            "min_tray",
            OptionKey::TrayMin,
            p.minimize_to_tray,
            cx,
        ))
        .child(switch(
            "close_tray",
            OptionKey::TrayClose,
            p.close_to_tray,
            cx,
        ))
}
pub(super) fn general(selection: Option<bool>, cx: &mut Context<Settings>) -> Div {
    use OptionKey::*;
    let t = theme(cx);
    let p = current(cx).experience.clone();
    let desktop = p.notifications == "desktop";
    let minimal = p.sound_pack == "minimal";
    let autosave = current(cx).autosave;
    let mut d = col()
        .gap(px(7.))
        .flex_shrink_0()
        .child(rule(t))
        .child(
            row()
                .flex_wrap()
                .child(msg("notifications"))
                .child(space())
                .child(chip(Destination(false), msg("inside"), !desktop, cx))
                .child(chip(Destination(true), msg("desktop"), desktop, cx))
                .child(chip(Note, msg("sample"), false, cx)),
        )
        .child(small(t).child(msg("full")))
        .child(switch("quiet", Quiet, p.do_not_disturb, cx))
        .child(rule(t))
        .child(
            row()
                .flex_wrap()
                .child(msg("audio"))
                .child(space())
                .child(chip(Pack(false), "Classic", !minimal, cx))
                .child(chip(Pack(true), "Minimal", minimal, cx))
                .child(chip(Sound, toggle(p.sound), p.sound, cx)),
        )
        .child(
            row()
                .flex_wrap()
                .child(msg("volume"))
                .child(space())
                .child(chip(Gain(-5), "−", false, cx))
                .child(
                    div()
                        .font_family(MONO)
                        .w(px(40.))
                        .text_center()
                        .child(format!("{}%", p.volume.0)),
                )
                .child(chip(Gain(5), "+", false, cx))
                .child(chip(Preview, msg("sample"), false, cx)),
        )
        .child(rule(t))
        .child(switch("show_changes", Changes, p.whats_new, cx))
        .child(rule(t))
        .child(div().font_weight(FontWeight::MEDIUM).child(msg("privacy")))
        .child(
            row()
                .flex_wrap()
                .child(tr("library.autosave"))
                .child(space())
                .child(chip(Autosave, toggle(autosave), autosave, cx)),
        );
    if let Some(history) = selection {
        d = d.child(
            row()
                .flex_wrap()
                .child(msg(if history {
                    "clear_history"
                } else {
                    "clear_cache"
                }))
                .child(chip(Cancel, tr("fen.cancel"), false, cx))
                .child(chip(Confirm(history), msg("confirm"), true, cx)),
        );
    } else {
        d = d.child(
            row()
                .flex_wrap()
                .child(chip(Clean(true), msg("clear_history"), false, cx))
                .child(chip(Clean(false), msg("clear_cache"), false, cx)),
        );
    }
    d
}
pub(super) fn apply(s: &mut Settings, action: OptionKey, cx: &mut Context<Settings>) {
    use OptionKey::*;
    match action {
        Clean(history) => s.cleanup = Some(history),
        Cancel => s.cleanup = None,
        Confirm(history) => {
            if s.cleanup.take() != Some(history) {
                return;
            }
            if history {
                library::clear_history(cx);
            } else {
                let root = store(cx).paths().cache.clone();
                let job = cx.background_spawn(async move { clear_cache(&root) });
                cx.spawn(async move |_, cx| {
                    let ok = job.await.is_ok();
                    cx.update(|cx| {
                        alerts::post(
                            if ok {
                                "experience.cleared"
                            } else {
                                "library.error"
                            },
                            cx,
                        )
                    });
                })
                .detach();
            }
        }
        Note => alerts::post("experience.note", cx),
        Preview => audio::emit(audio::Cue::Move, cx),
        Autosave => edit(cx, |p| p.autosave = !p.autosave),
        _ => edit(cx, |p| {
            let x = &mut p.experience;
            match action {
                TrayClose => x.close_to_tray = !x.close_to_tray,
                TrayMin => x.minimize_to_tray = !x.minimize_to_tray,
                Destination(d) => x.notifications = if d { "desktop" } else { "in_app" }.into(),
                Quiet => x.do_not_disturb = !x.do_not_disturb,
                Sound => x.sound = !x.sound,
                Pack(min) => x.sound_pack = if min { "minimal" } else { "classic" }.into(),
                Gain(n) => x.volume = Volume((i16::from(x.volume.0) + n).clamp(0, 100) as u8),
                Changes => x.whats_new = !x.whats_new,
                _ => unreachable!(),
            }
        }),
    }
}

/// Preserve profile locks and never descend through a symlink / junction.
/// Release packages, rollback backups and user themes live outside this cache.
fn clear_cache(root: &Path) -> std::io::Result<()> {
    use std::fs;
    fn plain(meta: &fs::Metadata) -> bool {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            if meta.file_attributes() & 0x400 != 0 {
                return false;
            }
        }
        !meta.file_type().is_symlink()
    }
    if !plain(&fs::symlink_metadata(root)?) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    for path in fs::read_dir(root)? {
        let entry = path?;
        let meta = fs::symlink_metadata(entry.path())?;
        if !plain(&meta) || entry.file_name() == "instance.lock" {
            continue;
        }
        if meta.is_dir() {
            clear_cache(&entry.path())?;
        } else if meta.is_file() {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}
pub(super) fn reset_general(p: &mut Preferences) {
    let x = &p.experience;
    p.experience = Experience {
        channel: x.channel.clone(),
        check_updates: x.check_updates,
        download_updates: x.download_updates,
        notify_updates: x.notify_updates,
        minimize_to_tray: x.minimize_to_tray,
        close_to_tray: x.close_to_tray,
        ..Default::default()
    };
    p.autosave = false;
}
pub(super) fn differences(a: &Preferences, b: &Preferences) -> Vec<String> {
    let x = &a.experience;
    let y = &b.experience;
    let mut changes = Vec::new();
    for (name, old, new) in [
        (msg("audio"), x.sound, y.sound),
        (msg("quiet"), x.do_not_disturb, y.do_not_disturb),
        (msg("close_tray"), x.close_to_tray, y.close_to_tray),
        (msg("min_tray"), x.minimize_to_tray, y.minimize_to_tray),
        (msg("show_changes"), x.whats_new, y.whats_new),
        (tr("library.autosave"), a.autosave, b.autosave),
        (tr("updates.auto"), x.check_updates, y.check_updates),
        (
            tr("updates.download_auto"),
            x.download_updates,
            y.download_updates,
        ),
        (tr("updates.notify"), x.notify_updates, y.notify_updates),
    ] {
        if old != new {
            changes.push(format!("{name}    {}  →  {}", toggle(old), toggle(new)));
        }
    }
    for (key, old, new) in [
        (msg("notifications"), &x.notifications, &y.notifications),
        (msg("audio"), &x.sound_pack, &y.sound_pack),
        (tr("updates.channel"), &x.channel, &y.channel),
    ] {
        if old != new {
            changes.push(format!("{key}    {old}  →  {new}"));
        }
    }
    if x.volume != y.volume {
        changes.push(format!(
            "{}    {}%  →  {}%",
            msg("volume"),
            x.volume.0,
            y.volume.0
        ));
    }
    changes
}

#[cfg(test)]
mod tests {
    #[test]
    fn cleanup_preserves_lock_and_neighbouring_data() {
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("cache");
        std::fs::create_dir(&cache).unwrap();
        std::fs::write(cache.join("instance.lock"), "x").unwrap();
        std::fs::write(cache.join("test.tmp"), "x").unwrap();
        std::fs::write(dir.path().join("settings.toml"), "x").unwrap();
        super::clear_cache(&cache).unwrap();
        assert!(!cache.join("test.tmp").exists());
        assert!(cache.join("instance.lock").exists());
        assert!(dir.path().join("settings.toml").exists());
    }
}
