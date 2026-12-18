//! Source editor for the two profile files. Only validated, reversible visual
//! settings are overlaid on open windows. File writes use Store's FIFO queue.
mod buffer;
mod input;
mod syntax;
mod view;

use crate::{
    preferences::{self, store},
    theme::scaled as px,
};
use buffer::Buffer;
use gazchess_i18n::tr;
use gazchess_settings::{
    Preferences,
    editor::{Document, Error, File, Reply, Response},
};
use gpui::{prelude::*, *};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::TryRecvError,
    time::{Duration, Instant},
};
use syntax::{Schema, Suggestions};

fn msg(id: &str) -> &'static str {
    tr(&format!("config_editor.{id}"))
}

enum Status {
    Saved(Option<PathBuf>),
    Exported(PathBuf),
    Text(String),
}

impl From<&str> for Status {
    fn from(text: &str) -> Self {
        Self::Text(text.into())
    }
}

impl Status {
    fn text(&self) -> String {
        let exported = |path: &Path| format!("{} · {}", msg("exported"), path.display());
        match self {
            Self::Saved(Some(path)) => format!("{} · {}", msg("saved"), exported(path)),
            Self::Saved(None) => msg("saved").into(),
            Self::Exported(path) => exported(path),
            Self::Text(text) => text.clone(),
        }
    }
}

struct Opening(bool);
impl Global for Opening {}

struct Preview {
    file: File,
    revision: (u64, u64),
    candidate: Preferences,
}
impl Global for Preview {}

impl Preview {
    fn apply(&self, target: &mut Preferences) {
        let next = &self.candidate;
        match self.file {
            File::Settings => {
                target.language.clone_from(&next.language);
                target.theme.clone_from(&next.theme);
                let background = std::mem::take(&mut target.appearance.background_image);
                let image = std::mem::take(&mut target.board.image);
                target.appearance.clone_from(&next.appearance);
                target.board.clone_from(&next.board);
                // Resource paths, engines, capture and system settings need a
                // real save. Never open a path while it is still being typed.
                target.appearance.background_image = background;
                target.board.image = image;
            }
            File::Keybinds => target.bindings.clone_from(&next.bindings),
        }
    }
}

pub(crate) fn apply_preview(target: &mut Preferences, cx: &App) {
    if let Some(preview) = cx.try_global::<Preview>()
        && preview.revision == store(cx).editor_revision()
    {
        preview.apply(target);
    }
}
fn clear_preview(cx: &mut App) {
    if cx.has_global::<Preview>() {
        cx.remove_global::<Preview>();
        if preferences::installed(cx) {
            preferences::publish(cx);
        }
    }
}

fn handle(cx: &App) -> Option<WindowHandle<Editor>> {
    cx.windows().iter().find_map(|h| h.downcast::<Editor>())
}

pub(crate) fn hold_exit(cx: &mut App) -> bool {
    handle(cx).is_some_and(|handle| {
        handle
            .update(cx, |v, w, cx| {
                let hold = v.dirty() || v.busy();
                if hold {
                    w.activate_window();
                    v.request(Goal::Close, w, cx);
                    cx.notify();
                }
                hold
            })
            .unwrap_or(false)
    })
}

pub(crate) fn open(w: &Window, cx: &mut App) {
    if cx.try_global::<Opening>().is_some_and(|s| s.0) {
        return;
    }
    if let Some(h) = handle(cx)
        && h.update(cx, |_, w, _| w.activate_window()).is_ok()
    {
        return;
    }
    let id = w.display(cx).map(|d| d.id());
    let opts = WindowOptions {
        display_id: id,
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            id,
            size(px(850.), px(600.)),
            cx,
        ))),
        window_min_size: Some(size(px(680.), px(400.))),
        titlebar: Some(TitlebarOptions {
            title: Some(msg("title").into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        window_background: crate::theme::backdrop(&preferences::current(cx).appearance),
        ..Default::default()
    };
    cx.set_global(Opening(true));
    let opened = crate::privacy::open(cx, opts, |w, cx| cx.new(|cx| Editor::new(w, cx)));
    cx.spawn(async move |cx| {
        if let Err(e) = opened.await {
            eprintln!("{} · {e}", msg("failed"));
        }
        cx.update(|cx| cx.set_global(Opening(false)));
    })
    .detach();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Goal {
    Close,
    Load(File),
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Open,
    Check,
    Save,
    Export,
}

struct Editor {
    focus: FocusHandle,
    file: File,
    document: Option<Document>,
    buffer: Buffer,
    schema: Schema,
    revision: (u64, u64),
    pending: Option<(Op, Reply)>,
    checking: Option<Instant>,
    ticket: u64,
    candidate: Option<Preferences>,
    problem: Option<Error>,
    conflict: bool,
    preview: bool,
    message: Option<Status>,
    confirm: Option<Goal>,
    after_save: Option<Goal>,
    suggestions: Option<Suggestions>,
    dragging: bool,
    first: usize,
    left: usize,
    height: usize,
    width: usize,
}
impl Editor {
    fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let view = cx.weak_entity();
        w.on_window_should_close(cx, move |w, cx| {
            let _ = view.update(cx, |v, cx| {
                v.request(Goal::Close, w, cx);
                cx.notify();
            });
            false
        });
        cx.on_release(|_, cx| clear_preview(cx)).detach();
        cx.spawn_in(w, async move |view, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(60))
                    .await;
                if view.update_in(cx, Self::tick).is_err() {
                    break;
                }
            }
        })
        .detach();
        let file = File::Settings;
        Self {
            focus,
            file,
            document: None,
            buffer: Buffer::new(""),
            schema: Schema::new(file),
            revision: store(cx).editor_revision(),
            pending: Some((Op::Open, store(cx).open_document(file))),
            checking: None,
            ticket: 0,
            candidate: None,
            problem: None,
            conflict: false,
            preview: true,
            message: None,
            confirm: None,
            after_save: None,
            suggestions: None,
            dragging: false,
            first: 0,
            left: 0,
            height: 20,
            width: 80,
        }
    }

    fn dirty(&self) -> bool {
        self.document
            .as_ref()
            .is_some_and(|d| self.buffer.text != d.source())
    }
    fn busy(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|(op, _)| *op != Op::Check)
    }

    fn request(&mut self, goal: Goal, w: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.suggestions = None;
        if self.dirty() {
            self.confirm = Some(goal);
        } else {
            self.proceed(goal, w, cx);
        }
    }
    fn proceed(&mut self, goal: Goal, w: &mut Window, cx: &mut Context<Self>) {
        self.confirm = None;
        self.after_save = None;
        match goal {
            Goal::Close => {
                clear_preview(cx);
                w.remove_window();
            }
            Goal::Load(file) => {
                // Keep the current buffer until the replacement was read.
                self.pending = Some((Op::Open, store(cx).open_document(file)));
                self.focus.focus(w, cx);
            }
        }
    }
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(doc) = &self.document else {
            return;
        };
        if self.busy() {
            return;
        }
        self.suggestions = None;
        self.after_save = self.confirm.take();
        if self.conflict {
            self.after_save = None;
            return;
        }
        self.message = None;
        self.pending = Some((
            Op::Save,
            store(cx).save_document(doc, self.buffer.text.clone()),
        ));
    }
    fn export(&mut self, cx: &mut Context<Self>) {
        if self.busy() || self.document.is_none() {
            return;
        }
        let text = self.buffer.text.clone();
        let name = if self.file == File::Settings {
            "settings-draft.toml"
        } else {
            "keybinds-draft.toml"
        };
        let dialog = cx.prompt_for_new_path(store(cx).config_dir(), Some(name));
        cx.spawn(async move |view, cx| {
            let result = dialog.await;
            let _ = view.update(cx, |v, cx| {
                match result {
                    Ok(Ok(Some(path))) if !v.busy() => {
                        v.pending = Some((Op::Export, store(cx).export_document(path, text)))
                    }
                    Ok(Ok(None)) => (),
                    _ => v.message = Some(msg("failed").into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn preview_changed(&mut self, cx: &mut Context<Self>) {
        if self.preview
            && self.dirty()
            && !self.conflict
            && self.revision == store(cx).editor_revision()
            && let Some(candidate) = &self.candidate
        {
            cx.set_global(Preview {
                file: self.file,
                revision: self.revision,
                candidate: candidate.clone(),
            });
            preferences::publish(cx);
        } else {
            clear_preview(cx);
        }
    }
    fn check(&mut self, cx: &mut Context<Self>) {
        self.checking = None;
        let text = self.buffer.text.clone();
        let file = self.file;
        let ticket = self.ticket;
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_spawn(async move { file.validate(&text) })
                .await;
            let _ = view.update(cx, |v, cx| {
                if ticket != v.ticket {
                    return;
                }
                match result {
                    Ok(next) => {
                        v.problem = None;
                        v.candidate = Some(next);
                        v.preview_changed(cx);
                    }
                    Err(error) => {
                        v.problem = Some(error);
                        v.candidate = None;
                        clear_preview(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.ticket = self.ticket.wrapping_add(1);
        self.candidate = None;
        self.problem = None;
        self.message = None;
        self.checking = Some(Instant::now() + Duration::from_millis(130));
        if !self.dirty() {
            clear_preview(cx);
        }
    }

    fn load(&mut self, doc: Document, cx: &mut Context<Self>) {
        clear_preview(cx);
        self.file = doc.file();
        self.schema = Schema::new(self.file);
        self.buffer = Buffer::new(doc.source());
        self.document = Some(doc);
        self.first = 0;
        self.left = 0;
        self.conflict = false;
        self.confirm = None;
        self.suggestions = None;
        self.changed(cx);
        self.check(cx);
    }
    fn received(
        &mut self,
        op: Op,
        response: Result<Response, Error>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match response {
            Ok(Response::Opened(doc)) => {
                if op == Op::Check {
                    if self.document.as_ref().is_some_and(|d| d.same(&doc)) {
                        self.preview_changed(cx);
                        return;
                    }
                    if self.dirty() {
                        self.conflict = true;
                        clear_preview(cx);
                        return;
                    }
                }
                self.load(doc, cx);
            }
            Ok(Response::Saved(doc)) => {
                self.message = Some(Status::Saved(doc.ui_draft().map(Path::to_owned)));
                self.document = Some(doc);
                self.conflict = false;
                self.problem = None;
                preferences::poll(cx);
                self.revision = store(cx).editor_revision();
                clear_preview(cx);
                if let Some(goal) = self.after_save.take() {
                    self.proceed(goal, w, cx);
                }
            }
            Ok(Response::Exported(path)) => self.message = Some(Status::Exported(path)),
            Err(error) => {
                self.after_save = None;
                match error {
                    Error::Conflict if op == Op::Save => {
                        self.conflict = true;
                        clear_preview(cx);
                    }
                    Error::Invalid { .. } => {
                        self.problem = Some(error);
                        self.jump_error();
                    }
                    Error::TooLarge => self.message = Some(msg("limit").into()),
                    Error::Io(reason) => {
                        self.message = Some(Status::Text(format!("{} · {reason}", msg("failed"))))
                    }
                    Error::Conflict => self.message = Some(msg("failed").into()),
                }
            }
        }
    }
    fn tick(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.checking.is_some_and(|until| Instant::now() >= until) {
            self.check(cx);
        }
        if let Some((op, rx)) = &self.pending {
            let response = match rx.try_recv() {
                Ok(value) => value,
                Err(TryRecvError::Disconnected) => Err(Error::Io(msg("failed").into())),
                Err(TryRecvError::Empty) => return,
            };
            let op = *op;
            self.pending = None;
            self.received(op, response, w, cx);
            cx.notify();
            return;
        }
        let revision = store(cx).editor_revision();
        if revision != self.revision {
            self.revision = revision;
            self.pending = Some((Op::Check, store(cx).open_document(self.file)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{File, Preferences, Preview, Status, msg};

    #[test]
    fn saved_and_exported_status_follow_the_current_locale() {
        let _locale = crate::LOCALE_TEST.lock().unwrap();
        let statuses = [
            Status::Saved(None),
            Status::Saved(Some("draft.toml".into())),
            Status::Exported("profile.toml".into()),
        ];
        let previous = gazchess_i18n::language();
        gazchess_i18n::set_language("en");
        let before = statuses.each_ref().map(Status::text);
        gazchess_i18n::set_language("ru");
        let after = statuses.each_ref().map(Status::text);
        let expected = [
            msg("saved").to_owned(),
            format!("{} · {} · draft.toml", msg("saved"), msg("exported")),
            format!("{} · profile.toml", msg("exported")),
        ];
        gazchess_i18n::set_language(previous);
        assert_eq!(after, expected);
        assert!(before.iter().zip(after).all(|(a, b)| a != &b));
    }

    #[test]
    fn preview_is_scoped_and_never_arms_automation_or_opens_a_draft_path() {
        let mut candidate = Preferences {
            language: "uk".into(),
            theme: "carbon".into(),
            autosave: true,
            ..Default::default()
        };
        candidate.appearance.background_image = "draft.png".into();
        candidate.board.image = "board.png".into();
        candidate.capture.source = "image".into();
        candidate.bindings.insert("settings".into(), "F8".into());
        candidate.engines.name = "lc0".into();
        let mut target = Preferences::default();
        let mut overlay = Preview {
            file: File::Settings,
            candidate,
            revision: (0, 0),
        };
        overlay.apply(&mut target);
        assert_eq!(target.theme, "carbon");
        assert_eq!(target.language, "uk");
        assert!(!target.autosave);
        assert_eq!(target.appearance.background_image, "");
        assert_eq!(target.board.image, "");
        assert_eq!(target.capture.source, "monitor");
        assert_eq!(target.engines.name, "stockfish");
        assert_eq!(target.bindings["settings"], "Ctrl+,");
        overlay.file = File::Keybinds;
        overlay.apply(&mut target);
        assert_eq!(target.bindings["settings"], "F8");
    }
}
