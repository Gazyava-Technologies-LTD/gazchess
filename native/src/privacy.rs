//! Apply capture preferences to every GazChess window before its first draw.
use gpui::{App, Entity, Render, Task, Window, WindowHandle, WindowOptions};

pub(crate) fn open<V: Render + 'static>(
    cx: &mut App,
    options: WindowOptions,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<gpui::Result<WindowHandle<V>>> {
    cx.open_window(options, move |window, cx| {
        #[cfg(windows)]
        observe(window, cx);
        build(window, cx)
    })
}

#[cfg(any(windows, test))]
#[derive(Default)]
struct CaptureState {
    applied: Option<bool>,
    failure: Option<String>,
}

#[cfg(any(windows, test))]
impl CaptureState {
    fn apply(&mut self, enabled: bool, set: impl FnOnce(bool) -> Result<(), String>) {
        if self.applied == Some(enabled) && self.failure.is_none() {
            return;
        }
        match set(enabled) {
            Ok(()) => {
                self.applied = Some(enabled);
                self.failure = None;
            }
            Err(error) => self.failure = Some(error),
        }
    }
}

#[cfg(windows)]
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

#[cfg(windows)]
#[derive(Default)]
struct CaptureFailures(Vec<Weak<RefCell<CaptureState>>>);

#[cfg(windows)]
impl gpui::Global for CaptureFailures {}

#[cfg(windows)]
pub(crate) fn capture_failed(cx: &App) -> bool {
    cx.try_global::<CaptureFailures>().is_some_and(|states| {
        states
            .0
            .iter()
            .filter_map(Weak::upgrade)
            .any(|state| state.borrow().failure.is_some())
    })
}

#[cfg(windows)]
fn observe(window: &mut Window, cx: &mut App) {
    use crate::{alerts, platform, preferences};

    let state = Rc::new(RefCell::new(CaptureState::default()));
    if !cx.has_global::<CaptureFailures>() {
        cx.set_global(CaptureFailures::default());
    }
    let states = &mut cx.global_mut::<CaptureFailures>().0;
    states.retain(|state| state.strong_count() > 0);
    states.push(Rc::downgrade(&state));
    let apply = move |window: &mut Window, cx: &mut App| {
        let enabled = preferences::current(cx).exclude_from_capture;
        let mut state = state.borrow_mut();
        let last = state.failure.clone();
        state.apply(enabled, |enabled| {
            platform::capture_affinity(window, enabled).map_err(|e| e.to_string())
        });
        let failure = state.failure.clone();
        drop(state);
        if failure != last
            && let Some(error) = &failure
        {
            eprintln!("SetWindowDisplayAffinity: {error}");
            alerts::post("settings.capture_failed", cx);
        }
        if failure != last {
            cx.refresh_windows();
        }
    };
    apply(window, cx);
    window
        .observe_global::<preferences::Active>(cx, apply)
        .detach();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_capture_change_is_retried_until_applied() {
        let mut state = CaptureState::default();
        for _ in 0..2 {
            state.apply(true, |enabled| {
                assert!(enabled);
                Err("denied".into())
            });
            assert_eq!(state.applied, None);
            assert_eq!(state.failure.as_deref(), Some("denied"));
        }
        state.apply(true, |_| Ok(()));
        assert_eq!(state.applied, Some(true));
        assert_eq!(state.failure, None);
        state.apply(true, |_| panic!("already applied"));
        state.apply(false, |_| Err("denied".into()));
        assert_eq!(state.applied, Some(true));
    }
}
