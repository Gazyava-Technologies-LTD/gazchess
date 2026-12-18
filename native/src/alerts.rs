//! A single route per notice. Unknown display state, a newly fullscreen
//! foreground window or a compositor failure always favour the in-app card.
use crate::{Workbench, audio, preferences, theme::scaled as px, tray};
use gazchess_i18n::tr;
use gpui::{prelude::*, *};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Route {
    Silent,
    Inside,
    Desktop,
}
fn route(dnd: bool, private: bool, desktop: bool, fullscreen: Option<bool>) -> Route {
    if dnd || private {
        Route::Silent
    } else if desktop && fullscreen == Some(false) {
        Route::Desktop
    } else {
        Route::Inside
    }
}

#[derive(Default)]
struct Alerts {
    message: Option<String>,
    since: Option<Instant>,
    presenting: bool,
    pending: bool,
    generation: u64,
    popup: Option<WindowHandle<Toast>>,
    opening: Option<Task<()>>,
    popup_failed: bool,
    outside: bool,
    desktop: bool,
    #[cfg(windows)]
    last_check: Option<Instant>,
}
impl Global for Alerts {}
pub(crate) fn install(cx: &mut App) {
    cx.set_global(Alerts {
        desktop: preferences::current(cx).experience.notifications == "desktop",
        ..Default::default()
    });
    cx.observe_global::<preferences::Active>(|cx| {
        let prefs = &preferences::current(cx).experience;
        let desktop = prefs.notifications == "desktop";
        let silent = prefs.do_not_disturb;
        let state = cx.global_mut::<Alerts>();
        if silent {
            state.desktop = desktop;
            dismiss(cx);
        } else if state.desktop != desktop {
            state.desktop = desktop;
            state.generation = state.generation.wrapping_add(1);
            state.outside = false;
            state.popup_failed = false;
            close_popup(cx);
        } else {
            return;
        }
        cx.refresh_windows();
    })
    .detach();
}
pub(crate) fn presenting(cx: &App) -> bool {
    cx.try_global::<Alerts>().is_some_and(|s| s.presenting)
}

#[cfg(target_os = "linux")]
pub(crate) fn generation(cx: &App) -> u64 {
    cx.global::<Alerts>().generation
}

pub(crate) fn post(key: &str, cx: &mut App) {
    send(tr(key).into(), cx);
}
pub(crate) fn send(message: String, cx: &mut App) {
    if !cx.has_global::<Alerts>()
        || presenting(cx)
        || preferences::current(cx).experience.do_not_disturb
    {
        return;
    }
    let state = cx.global_mut::<Alerts>();
    if state.message.as_ref() == Some(&message)
        && state
            .since
            .is_some_and(|at| at.elapsed() < Duration::from_secs(2))
    {
        return;
    }
    state.message = Some(message);
    state.pending = true;
    state.generation = state.generation.wrapping_add(1);
    state.popup_failed = false;
    state.outside = false;
    close_popup(cx);
}

pub(crate) fn present(cx: &mut App) {
    dismiss(cx);
    cx.global_mut::<Alerts>().presenting = true;
    audio::sync_mute(cx);
    for window in cx.windows() {
        let _ = window.update(cx, |_, w, _| w.minimize_window());
    }
}
fn dismiss(cx: &mut App) {
    let state = cx.global_mut::<Alerts>();
    state.message = None;
    state.pending = false;
    state.outside = false;
    state.since = None;
    state.generation = state.generation.wrapping_add(1);
    close_popup(cx);
}
fn close_popup(cx: &mut App) {
    let state = cx.global_mut::<Alerts>();
    state.opening = None;
    if let Some(h) = state.popup.take() {
        let _ = h.update(cx, |_, w, _| w.remove_window());
    }
}
const WIDTH: f32 = 296.;
const HEIGHT: f32 = 54.;

fn card(s: &str, cx: &App) -> Div {
    let t = preferences::theme(cx);
    div()
        .flex()
        .flex_row()
        .items_center()
        .w_full()
        .h(px(HEIGHT))
        .px(px(12.))
        .gap(px(10.))
        .bg(rgb(t.panel))
        .text_size(px(12.))
        .text_color(rgb(t.text))
        .border_1()
        .border_color(rgb(t.rule))
        .child(div().bg(rgb(t.accent)).w(px(3.)).h(px(27.)).rounded(px(1.)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_size(px(11.))
                        .text_color(rgb(t.accent))
                        .child("GazChess"),
                )
                .child(div().truncate().child(s.to_owned())),
        )
}
struct Toast;
impl Render for Toast {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = cx.global::<Alerts>().message.as_deref().unwrap_or_default();
        card(text, cx)
            .id("desktop-notice")
            .cursor_pointer()
            .on_click(|_, _, cx| cx.defer(dismiss))
    }
}
pub(crate) fn overlay(cx: &App) -> Option<impl IntoElement> {
    let s = cx.try_global::<Alerts>()?;
    let text = s.message.as_deref()?;
    if s.outside || s.pending || s.presenting || preferences::current(cx).experience.do_not_disturb
    {
        return None;
    }
    Some(
        div()
            .absolute()
            .bottom(px(31.))
            .right(px(10.))
            .w(px(WIDTH))
            .shadow_lg()
            .child(card(text, cx))
            .id("in-app-notice")
            .cursor_pointer()
            .on_click(|_, _, cx| {
                dismiss(cx);
                cx.refresh_windows();
            }),
    )
}

fn show(w: &Window, cx: &mut App) {
    let Some(display) = w.display(cx) else {
        let state = cx.global_mut::<Alerts>();
        state.outside = false;
        state.popup_failed = true;
        return;
    };
    let bounds = display.bounds();
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: point(
                bounds.right() - px(WIDTH + 20.),
                bounds.bottom() - px(HEIGHT + 66.),
            ),
            size: size(px(WIDTH), px(HEIGHT)),
        })),
        display_id: Some(display.id()),
        kind: WindowKind::PopUp,
        focus: false,
        show: true,
        titlebar: None,
        is_resizable: false,
        is_minimizable: false,
        is_movable: false,
        ..Default::default()
    };
    let generation = cx.global::<Alerts>().generation;
    let task = crate::privacy::open(cx, options, move |w, cx| {
        if may_open(generation, cx) {
            tray::desktop(w);
            cx.global_mut::<Alerts>().popup = w.window_handle().downcast::<Toast>();
        } else {
            w.remove_window();
        }
        cx.new(|_| Toast)
    });
    let completion = cx.spawn(async move |cx| {
        if task.await.is_err() {
            cx.update(|cx| {
                if may_open(generation, cx) {
                    let state = cx.global_mut::<Alerts>();
                    state.outside = false;
                    state.popup_failed = true;
                    cx.refresh_windows();
                }
            });
        }
    });
    cx.global_mut::<Alerts>().opening = Some(completion);
}

fn may_open(generation: u64, cx: &App) -> bool {
    let state = cx.global::<Alerts>();
    let prefs = &preferences::current(cx).experience;
    state.generation == generation
        && state.outside
        && !state.presenting
        && !prefs.do_not_disturb
        && prefs.notifications == "desktop"
}

pub(crate) fn tick(w: &Window, cx: &mut Context<Workbench>) {
    let state = cx.global::<Alerts>();
    if state.presenting {
        if w.is_window_active() {
            cx.global_mut::<Alerts>().presenting = false;
            audio::sync_mute(cx);
        }
        return;
    }
    if state.message.is_none() {
        return;
    }
    let prefs = &preferences::current(cx).experience;
    let desktop = prefs.notifications == "desktop";
    let silent = prefs.do_not_disturb;
    let pending = state.pending;
    if !pending
        && state
            .since
            .is_some_and(|t| t.elapsed() > Duration::from_secs(4))
        || silent
    {
        dismiss(cx);
        cx.notify();
        return;
    }
    #[cfg(windows)]
    let check = pending
        || state.outside
            && state
                .last_check
                .is_none_or(|t| t.elapsed() > Duration::from_millis(150));
    #[cfg(target_os = "linux")]
    let check = pending || desktop;
    if check {
        let fs = if desktop {
            tray::fullscreen(w, cx)
        } else {
            None
        };
        let outside = !state.popup_failed && route(silent, false, desktop, fs) == Route::Desktop;
        let s = cx.global_mut::<Alerts>();
        #[cfg(windows)]
        {
            s.last_check = Some(Instant::now());
        }
        if !pending && s.outside == outside {
            return;
        }
        s.outside = outside;
        if pending {
            s.since = Some(Instant::now());
            s.pending = false;
        }
        if !outside {
            close_popup(cx);
        } else if let Some(h) = s.popup {
            let _ = h.update(cx, |_, _, cx| cx.notify());
        } else if s.opening.is_none() {
            show(w, cx);
        }
        if pending {
            audio::emit(audio::Cue::Notice, cx);
        }
        cx.notify();
    }
}

pub(crate) async fn smoke(cx: &mut AsyncApp) -> Result<(), String> {
    let saved = cx.update(|cx| {
        dismiss(cx);
        let saved = preferences::current(cx).experience.clone();
        preferences::edit(cx, |p| {
            p.experience.notifications = "in_app".into();
            p.experience.do_not_disturb = true;
        });
        post("experience.note", cx);
        saved
    });
    let silent = cx.update(|cx| cx.global::<Alerts>().message.is_none());
    cx.update(|cx| {
        preferences::edit(cx, |p| p.experience.do_not_disturb = false);
        post("experience.note", cx);
    });
    cx.background_executor()
        .timer(Duration::from_millis(180))
        .await;
    let visible = cx.update(|cx| {
        let visible = overlay(cx).is_some();
        dismiss(cx);
        preferences::edit(cx, |p| p.experience = saved);
        visible
    });
    if silent && visible {
        Ok(())
    } else {
        Err(format!("alerts DND={silent}, in-app={visible}"))
    }
}

#[cfg(test)]
mod tests {
    use super::{Route, route};
    #[test]
    fn alert_delivery_fails_closed_for_unknown_and_fullscreen() {
        for status in [None, Some(true), Some(false)] {
            for desktop in [false, true] {
                assert_eq!(route(true, false, desktop, status), Route::Silent);
                assert_eq!(route(false, true, desktop, status), Route::Silent);
                assert_eq!(
                    route(false, false, desktop, status),
                    if desktop && status == Some(false) {
                        Route::Desktop
                    } else {
                        Route::Inside
                    }
                );
            }
        }
    }
}
