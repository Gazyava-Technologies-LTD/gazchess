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

#[cfg(windows)]
fn observe(window: &mut Window, cx: &mut App) {
    use crate::{alerts, platform, preferences};
    use std::cell::Cell;

    let previous = Cell::new(false);
    let apply = move |window: &mut Window, cx: &mut App| {
        let enabled = preferences::current(cx).exclude_from_capture;
        if previous.replace(enabled) != enabled
            && let Err(error) = platform::capture_affinity(window, enabled)
        {
            eprintln!("SetWindowDisplayAffinity: {error}");
            alerts::post("settings.capture_failed", cx);
        }
    };
    apply(window, cx);
    window
        .observe_global::<preferences::Active>(cx, apply)
        .detach();
}
