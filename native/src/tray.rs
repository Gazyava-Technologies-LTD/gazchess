//! Hide only after a real desktop tray accepts the crown. Actions return
//! through the workbench timer, including when a panel or shell disappears.
use gazchess_i18n::tr;
use gpui::{App, Global, Window};

#[cfg(windows)]
#[path = "tray/win.rs"]
mod native;
#[cfg(target_os = "linux")]
#[path = "tray/x11.rs"]
mod native;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Show,
    New,
    Train,
    OpenPgn,
    Settings,
    Updates,
    About,
    Exit,
}
const ITEMS: [(Action, &str); 8] = [
    (Action::Show, "tray.show"),
    (Action::New, "tray.new"),
    (Action::Train, "tray.train"),
    (Action::OpenPgn, "tray.pgn"),
    (Action::Settings, "tray.settings"),
    (Action::Updates, "tray.updates"),
    (Action::About, "tray.about"),
    (Action::Exit, "tray.exit"),
];

struct State(Option<native::Icon>);
impl Global for State {}

pub(crate) fn install(cx: &mut App) {
    cx.set_global(State(None));
}

/// False means the caller should fall back to ordinary minimization.
pub(crate) fn hide(w: &mut Window, cx: &mut App) -> bool {
    let state = cx.global_mut::<State>();
    if state.0.is_none() {
        state.0 = native::Icon::new(w);
    }
    state.0.is_some()
}

pub(crate) fn poll(w: &mut Window, cx: &mut App) -> Option<Action> {
    cx.global::<State>().0.as_ref()?;
    // Menu creation may require access to the App, so keep the tray out
    // of the global borrow for the duration of native event dispatch.
    let mut icon = cx.global_mut::<State>().0.take()?;
    if let Some(action) = icon.poll(cx) {
        // Always reveal a possible unsaved-changes prompt, even on Quit.
        icon.restore(w);
        return Some(action);
    }
    cx.global_mut::<State>().0 = Some(icon);
    None
}

pub(crate) fn fullscreen(w: &Window, cx: &App) -> Option<bool> {
    native::fullscreen(w, cx)
}

pub(crate) fn desktop(w: &Window) {
    native::desktop(w);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Area {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}
impl Area {
    fn covers(self, screen: Self) -> bool {
        self.left <= screen.left
            && self.top <= screen.top
            && self.right >= screen.right
            && self.bottom >= screen.bottom
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notifications_use_the_target_display_not_the_primary() {
        let left = Area {
            left: -1600,
            top: -200,
            right: 0,
            bottom: 700,
        };
        let primary = Area {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };
        assert!(left.covers(left));
        assert!(!primary.covers(left));
        assert!(
            !Area {
                bottom: 660,
                ..left
            }
            .covers(left)
        );
        assert!(
            Area {
                right: 1920,
                bottom: 1080,
                ..left
            }
            .covers(primary)
        );
    }
}
