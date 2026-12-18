//! One profile-scoped layout library and a separate, non-destructive editor draft.
mod model;
mod view;

use crate::{
    preferences::{self, current, store, theme},
    theme::{MONO, Theme, scaled as px},
};
use gazchess_i18n::tr;
use gpui::{prelude::*, *};
pub(crate) use model::Block;
use model::{Layout, Library};
use std::sync::mpsc::{self, Receiver, TryRecvError};

fn label(key: &str) -> &'static str {
    tr(&format!("layout_editor.{key}"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Operation {
    Load,
    Apply,
    Save,
    Delete,
}

#[derive(Default)]
struct State {
    data: Library,
    pending: Option<(Operation, Receiver<model::Result<Library>>)>,
    opening: bool,
    apply: bool,
    revision: u64,
    note: Option<&'static str>,
    error: Option<&'static str>,
}

impl Global for State {}

pub(crate) fn install(cx: &mut App) {
    cx.set_global(State::default());
    run(Operation::Load, Library::default(), cx);
}

fn run(op: Operation, next: Library, cx: &mut App) {
    let dir = store(cx).paths().data.join("layouts");
    let state = cx.global_mut::<State>();
    if state.pending.is_some() {
        return;
    }
    let before = state.data.clone();
    let (tx, rx) = mpsc::channel();
    state.pending = Some((op, rx));
    state.error = None;
    state.note = Some(if op == Operation::Load {
        "loading"
    } else {
        "saving"
    });
    cx.background_spawn(async move {
        let result = if op == Operation::Load {
            model::read(&dir)
        } else {
            model::write(&dir, &before, next)
        };
        let _ = tx.send(result);
    })
    .detach();
}

pub(crate) fn poll(cx: &mut App) {
    let state = cx.global_mut::<State>();
    let Some((op, rx)) = state.pending.as_ref() else {
        return;
    };
    let result = match rx.try_recv() {
        Ok(value) => value,
        Err(TryRecvError::Empty) => return,
        Err(TryRecvError::Disconnected) => Err("io"),
    };
    state.note = None;
    match result {
        Ok(data) => {
            state.data = data;
            match op {
                Operation::Load => state.revision += 1,
                Operation::Apply => {
                    state.apply = true;
                    state.note = Some("applied");
                }
                Operation::Save => state.note = Some("saved"),
                Operation::Delete => state.note = Some("deleted"),
            }
        }
        Err(key) => state.error = Some(key),
    }
    state.pending = None;
    cx.refresh_windows();
}

pub(crate) fn blocks(cx: &App) -> Vec<(Block, u32)> {
    cx.global::<State>().data.active.visible().collect()
}

pub(crate) fn take_apply(cx: &mut App) -> bool {
    std::mem::take(&mut cx.global_mut::<State>().apply)
}

fn title() -> String {
    format!("GazChess · {}", label("title"))
}

fn editor_size() -> Size<Pixels> {
    size(px(744.), px(564.))
}

pub(crate) fn open(window: &Window, cx: &mut App) {
    if cx.global::<State>().opening {
        return;
    }
    if let Some(h) = cx.windows().iter().find_map(|h| h.downcast::<Editor>())
        && h.update(cx, |_, w, _| w.activate_window()).is_ok()
    {
        return;
    }
    let id = window.display(cx).map(|d| d.id());
    let opts = WindowOptions {
        display_id: id,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            id,
            editor_size(),
            cx,
        ))),
        titlebar: Some(TitlebarOptions {
            title: Some(title().into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        is_resizable: false,
        window_background: crate::theme::backdrop(&current(cx).appearance),
        ..Default::default()
    };
    cx.global_mut::<State>().opening = true;
    let opened = crate::privacy::open(cx, opts, |w, cx| cx.new(|cx| Editor::new(w, cx)));
    cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
            eprintln!("{}: {e}", tr("settings.failure"));
        }
        cx.update(|cx| cx.global_mut::<State>().opening = false);
    })
    .detach();
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Edit,
    Templates,
    Name,
    Confirm(usize),
}

#[derive(Debug, Copy, Clone)]
enum Action {
    Close,
    Toggle(usize),
    Resize(usize, i32),
    Move(usize, usize),
    Templates,
    Select(Option<usize>),
    SaveAs,
    Save,
    Confirm(usize),
    Delete(usize),
    Reset,
    Apply,
    Reload,
    Cancel,
}

struct Editor {
    focus: FocusHandle,
    draft: Layout,
    page: Page,
    name: String,
    select_all: bool,
    warning: Option<&'static str>,
    revision: u64,
}

impl Editor {
    fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        cx.observe_global_in::<preferences::Active>(w, |_, w, cx| {
            w.set_window_title(&title());
            if w.viewport_size() != editor_size() {
                w.resize(editor_size());
                crate::platform::keep_visible(w);
            }
            crate::theme::effects(w, &current(cx).appearance);
            cx.notify();
        })
        .detach();
        let state = cx.global::<State>();
        Self {
            focus,
            draft: state.data.active.clone(),
            page: Page::Edit,
            name: String::new(),
            select_all: false,
            warning: None,
            revision: state.revision,
        }
    }

    fn act(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        use self::Action::*;
        let state = cx.global_mut::<State>();
        if matches!(action, Close) {
            w.remove_window();
            return;
        }
        if state.pending.is_some() {
            return;
        }
        self.warning = None;
        state.note = None;
        match action {
            Close => unreachable!(),
            Toggle(i) => self.draft.toggle(i),
            Resize(i, delta) => self.draft.resize(i, delta),
            Move(i, j) => self.draft.move_to(i, j),
            Reset => self.draft = Layout::default(),
            Apply => {
                let mut next = state.data.clone();
                next.active = self.draft.clone();
                run(Operation::Apply, next, cx);
            }
            Reload => run(Operation::Load, Library::default(), cx),
            SaveAs => {
                if state.data.templates.len() >= model::LIMIT {
                    self.warning = Some("limit");
                } else {
                    self.name.clear();
                    self.select_all = false;
                    self.page = Page::Name;
                }
            }
            Save => {
                let mut next = state.data.clone();
                match next.append(&self.name, self.draft.clone()) {
                    Ok(()) => {
                        self.page = Page::Edit;
                        run(Operation::Save, next, cx);
                    }
                    Err(key) => self.warning = Some(key),
                }
            }
            Templates => self.page = Page::Templates,
            Select(i) => {
                self.draft = i
                    .and_then(|id| state.data.templates.get(id))
                    .map_or_else(|| state.data.active.clone(), |t| t.blocks.clone());
                self.page = Page::Edit;
            }
            Confirm(i) => self.page = Page::Confirm(i),
            Delete(i) => {
                self.page = Page::Templates;
                if i < state.data.templates.len() {
                    let mut next = state.data.clone();
                    next.templates.remove(i);
                    run(Operation::Delete, next, cx);
                }
            }
            Cancel => {
                self.page = if matches!(self.page, Page::Confirm(_)) {
                    Page::Templates
                } else {
                    Page::Edit
                };
            }
        }
        if !matches!(action, Resize(..) | Toggle(_) | Move(..)) {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let key = k.key.as_str();
        let m = k.modifiers;
        if key == "tab" {
            if m.shift {
                w.focus_prev(cx)
            } else {
                w.focus_next(cx)
            }
        } else if key == "escape" && !e.is_held {
            self.act(
                if self.page == Page::Edit {
                    Action::Close
                } else {
                    Action::Cancel
                },
                w,
                cx,
            );
        } else if self.page == Page::Name {
            if key == "enter" && !e.is_held {
                self.act(Action::Save, w, cx);
            } else if m.control && key == "a" {
                self.select_all = true;
            } else if key == "backspace" || key == "delete" {
                if self.select_all {
                    self.name.clear()
                } else {
                    self.name.pop();
                }
                self.select_all = false;
                self.warning = None;
            } else {
                let input = if m.control && key == "v" {
                    cx.read_from_clipboard().and_then(|i| i.text())
                } else if !m.control && !m.alt && !m.platform {
                    k.key_char.clone()
                } else {
                    None
                };
                if let Some(text) = input {
                    if self.select_all {
                        self.name.clear();
                    }
                    self.select_all = false;
                    let count = model::NAME_LEN.saturating_sub(self.name.chars().count());
                    self.name
                        .extend(text.chars().filter(|c| !c.is_control()).take(count));
                    self.warning = None;
                }
            }
        } else if self.page == Page::Edit && m.control && key == "s" && !e.is_held {
            self.act(Action::SaveAs, w, cx);
        }
        cx.stop_propagation();
        cx.notify();
    }
}
