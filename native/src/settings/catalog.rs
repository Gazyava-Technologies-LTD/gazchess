//! Theme and piece libraries. Nothing in a draft changes the chess session.
use super::color::ColorEditor;
use super::px;
use super::*;
use crate::{art, board, pieces::Set, theme_store::ThemeStore};
use gazchess_game::Game;
use gazchess_palette::{BUILTINS, Role};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Source {
    Theme,
    Image,
    Pieces,
    Directory,
}

fn dropped_source(path: &Path, section: &str) -> Source {
    let extension = |ext| {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(ext))
    };
    if path
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("pieces.toml"))
        || extension("zip")
    {
        Source::Pieces
    } else if extension("toml") {
        Source::Theme
    } else if section == "board" {
        Source::Pieces
    } else {
        Source::Image
    }
}

pub(crate) fn choice(
    id: impl Into<SharedString>,
    active: bool,
    cx: &mut Context<Settings>,
    f: impl Fn(&mut Settings, &mut Window, &mut Context<Settings>) + 'static,
) -> Stateful<Div> {
    let f = std::rc::Rc::new(f);
    let click = f.clone();
    let t = theme(cx);
    let control = row()
        .h(px(28.))
        .px(px(7.))
        .justify_center()
        .rounded(px(3.))
        .border(px(current(cx).appearance.border as f32))
        .border_color(rgb(if active { t.accent } else { t.rule }))
        .bg(rgb(if active {
            t.selected
        } else {
            t.color(Role::Button)
        }))
        .whitespace_nowrap()
        .id(id.into())
        .cursor_pointer()
        .focusable()
        .tab_stop(true)
        .hover(move |d| d.bg(rgb(t.color(Role::Hover))).border_color(rgb(t.subtle)))
        .active(move |d| d.bg(rgb(t.color(Role::Pressed))))
        .focus_visible(move |d| d.border_2().border_color(rgb(t.color(Role::Focus))))
        .on_click(cx.listener(move |s, _, w, cx| {
            click(s, w, cx);
            cx.notify();
        }))
        .on_key_down(cx.listener(move |s, e: &KeyDownEvent, w, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                if !e.is_held {
                    f(s, w, cx);
                    cx.notify();
                }
                cx.stop_propagation();
            }
        }));
    reveal_on_tab(control, cx)
}
fn menu(
    key: &'static str,
    cx: &mut Context<Settings>,
    f: impl Fn(&mut Settings, &mut Context<Settings>) + 'static,
) -> Stateful<Div> {
    choice(key, false, cx, move |s, _, cx| {
        if let Some(editor) = &mut s.colors {
            editor.stop_edit();
        }
        f(s, cx);
    })
    .child(label(key))
}

fn themes(board: bool, cx: &mut Context<Settings>) -> Div {
    let catalog = cx.global::<ThemeStore>();
    let ids = BUILTINS
        .iter()
        .map(|s| s.to_string())
        .chain(catalog.themes.keys().cloned())
        .collect::<Vec<_>>();
    let choice_id = if board {
        current(cx).board.theme.clone()
    } else {
        current(cx).theme.clone()
    };
    let mut list = row().flex_wrap();
    for id in ids {
        let name = preferences::theme_name(&id, cx);
        let t = Theme::from_palette(
            preferences::palette(&id, cx).unwrap_or_default(),
            id == "carbon",
        );
        let tile = choice(
            format!("palette-{board}-{id}"),
            choice_id == id,
            cx,
            move |_, _, cx| {
                edit(cx, |p| {
                    if board {
                        p.board.theme = id.clone()
                    } else {
                        p.theme = id.clone()
                    }
                });
            },
        )
        .bg(rgb(t.editor))
        .hover(move |d| d.bg(rgb(t.editor)).border_color(rgb(t.text)))
        .text_color(rgb(t.text))
        .w(px(167.))
        .h(px(46.))
        .gap(px(8.))
        .justify_start()
        .child(col().children([0, 1].map(|i| {
            row().gap_0().children([0, 1].map(|j| {
                div()
                    .size(px(13.))
                    .bg(rgb(if i == j { t.light } else { t.dark }))
            }))
        })))
        .child(
            col()
                .min_w_0()
                .flex_1()
                .gap(px(4.))
                .child(div().truncate().child(name))
                .child(
                    row().gap(px(2.)).children(
                        [t.chrome, t.rule, t.subtle, t.accent, t.arrow]
                            .map(|c| div().h(px(4.)).w(px(17.)).bg(rgb(c))),
                    ),
                ),
        );
        list = list.child(tile);
    }
    list
}

fn art_error_text(error: &str) -> &str {
    match error {
        "display.image_error" | "pieces.install" => tr(error),
        _ => error,
    }
}

impl Settings {
    fn choose_file(&mut self, source: Source, cx: &mut Context<Self>) {
        let dir = source == Source::Directory;
        let result = cx.prompt_for_paths(PathPromptOptions {
            files: !dir,
            directories: dir,
            multiple: false,
            prompt: Some(label("import").into()),
        });
        cx.spawn(async move |view, cx| {
            if let Ok(result) = result.await {
                let _ = view.update(cx, |s, cx| {
                    match result {
                        Ok(Some(mut list)) => {
                            if let Some(path) = list.pop() {
                                s.read_file(source, path, cx);
                            }
                        }
                        Err(e) => s.file_error = Some(e.to_string()),
                        _ => {}
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn drop_file(&mut self, files: &ExternalPaths, cx: &mut Context<Self>) {
        let [path] = files.paths() else {
            return;
        };
        let source = dropped_source(path, self.section);
        self.query.clear();
        self.select(
            if matches!(source, Source::Theme | Source::Image) {
                "appearance"
            } else {
                "board"
            },
            cx,
        );
        self.read_file(source, path.clone(), cx);
        cx.notify();
    }

    fn read_file(&mut self, source: Source, path: PathBuf, cx: &mut Context<Self>) {
        self.art_error = None;
        self.ticket += 1;
        let ticket = self.ticket;
        match source {
            Source::Theme => cx.global_mut::<ThemeStore>().import(path),
            Source::Image => {
                self.start_editor(cx);
                let Some(editor) = &self.colors else {
                    return;
                };
                let (palette, pins, revision) = editor.palette_request();
                let scan = cx.background_spawn(async move {
                    let image = art::read_image(&path, 240).ok()?;
                    palette.from_pixels(image.pixels().map(|p| p.0), &pins)
                });
                cx.spawn(async move |view, cx| {
                    let result = scan.await;
                    let _ = view.update(cx, |s, cx| {
                        if ticket == s.ticket
                            && let Some(editor) = &mut s.colors
                            && editor.apply_palette(revision, result)
                        {
                            if result.is_none() {
                                s.art_error = Some("display.image_error".into());
                            }
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Source::Pieces | Source::Directory => {
                self.set_preview = None;
                let t = theme(cx);
                let job = cx.background_spawn(async move {
                    Set::load(&path).map(|set| {
                        let mut preview =
                            board::Board::new(&Game::default(), None, "", t, false, 456);
                        preview.set = set.clone();
                        (set, preview.render())
                    })
                });
                cx.spawn(async move |view, cx| {
                    let result = job.await;
                    let _ = view.update(cx, |s, cx| {
                        if ticket == s.ticket {
                            match result {
                                Ok(set) => s.set_preview = Some(set),
                                Err(e) => s.art_error = Some(e),
                            }
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
        }
    }

    fn install_set(&mut self, cx: &mut Context<Self>) {
        if self.installing {
            return;
        }
        let Some((set, _)) = self.set_preview.clone() else {
            return;
        };
        self.installing = true;
        let installed = set.clone();
        let root = store(cx).paths().data.join("pieces");
        let ticket = self.ticket;
        let job = cx.background_spawn(async move {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_micros();
            let id = format!("user-{unique:x}");
            installed
                .install(&root, &id)
                .map(|_| id)
                .map_err(|_| "pieces.install")
        });
        cx.spawn(async move |view, cx| {
            let result = job.await;
            let _ = view.update(cx, |s, cx| {
                s.installing = false;
                if ticket == s.ticket {
                    match result {
                        Ok(id) => {
                            if let Some((_, image)) = s.set_preview.take() {
                                cx.drop_image(image, None);
                            }
                            s.art_error = None;
                            cx.global_mut::<art::Art>().sets.insert(id.clone(), set);
                            edit(cx, |p| p.board.pieces = id);
                            art::load(cx);
                        }
                        Err(key) => s.art_error = Some(key.into()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn start_editor(&mut self, cx: &mut Context<Self>) {
        if self.colors.is_none() {
            let mut active = preferences::active_file(cx);
            active.name = format!("{} · {}", active.name, label("new_copy"));
            self.colors = Some(ColorEditor::new(active));
        }
    }
    fn export_theme(&mut self, cx: &mut Context<Self>) {
        let theme = self
            .colors
            .as_ref()
            .map(|e| e.theme.clone())
            .unwrap_or_else(|| preferences::active_file(cx));
        let path = cx.prompt_for_new_path(store(cx).config_dir(), Some("my-theme.toml"));
        cx.spawn(async move |view, cx| {
            if let Ok(result) = path.await {
                let _ = view.update(cx, |s, cx| {
                    match result {
                        Ok(Some(path)) => cx.global_mut::<ThemeStore>().export(path, theme),
                        Err(e) => s.file_error = Some(e.to_string()),
                        _ => {}
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn dismiss_preview(&mut self, cx: &mut Context<Self>) -> bool {
        if self.section == "appearance" && self.colors.is_some() {
            if self.saving.is_none() {
                self.ticket += 1;
                self.colors = None;
                self.art_error = None;
                cx.global_mut::<ThemeStore>().cancel();
            }
            true
        } else if self.section == "board" && self.set_preview.is_some() {
            if self.installing {
                return true;
            }
            self.ticket += 1;
            if let Some((_, image)) = self.set_preview.take() {
                cx.drop_image(image, None);
            }
            self.art_error = None;
            true
        } else {
            false
        }
    }

    fn notices(&self, cx: &App) -> Div {
        let t = theme(cx);
        let mut d = col().gap(px(4.)).flex_shrink_0();
        let data = cx.global::<ThemeStore>();
        if self.section == "appearance" {
            if let Some(e) = &data.error {
                d = d.child(
                    div()
                        .text_color(rgb(t.color(Role::Warning)))
                        .child(format!("{} · {e}", label("theme_error"))),
                );
            }
            if let Some(file) = &data.exported {
                d = d.child(small(t).child(format!("{} · {}", label("exported"), file.display())));
            }
        }
        for error in self
            .art_error
            .iter()
            .chain(cx.global::<art::Art>().errors.iter())
        {
            d = d.child(
                div()
                    .text_color(rgb(t.color(Role::Warning)))
                    .child(art_error_text(error).to_owned()),
            );
        }
        d
    }

    pub(super) fn styles(&self, cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let mode = current(cx).appearance.sommelier;
        let mut d = col()
            .gap(px(2. + current(cx).appearance.spacing as f32))
            .flex_shrink_0()
            .child(
                row()
                    .child(
                        choice("standard", !mode, cx, |s, _, cx| {
                            if let Some(e) = &mut s.colors {
                                e.stop_edit();
                            }
                            edit(cx, |p| p.appearance.sommelier = false)
                        })
                        .child("Standard"),
                    )
                    .child(
                        choice("sommelier", mode, cx, |s, _, cx| {
                            if let Some(e) = &mut s.colors {
                                e.stop_edit();
                            }
                            edit(cx, |p| p.appearance.sommelier = true)
                        })
                        .child(tr("display.sommelier")),
                    )
                    .when(mode, |d| {
                        d.child(
                            small(t)
                                .text_size(px(10.5))
                                .flex_1()
                                .min_w_0()
                                .whitespace_normal()
                                .child(label("sommelier")),
                        )
                    }),
            )
            .child(self.notices(cx));
        if let Some(editor) = &self.colors {
            let duplicate = cx
                .global::<ThemeStore>()
                .themes
                .values()
                .any(|f| f.name.eq_ignore_ascii_case(&editor.theme.name))
                || BUILTINS.iter().any(|id| {
                    preferences::theme_name(id, cx).eq_ignore_ascii_case(&editor.theme.name)
                });
            d = d
                .child(
                    row()
                        .flex_wrap()
                        .child(label("draft"))
                        .child(space())
                        .child(menu("export", cx, Self::export_theme))
                        .child(menu("discard", cx, |s, cx| {
                            s.dismiss_preview(cx);
                        }))
                        .child(
                            menu("save_theme", cx, |s, cx| {
                                if let Some(e) = &s.colors
                                    && s.saving.is_none()
                                {
                                    let theme = e.theme.clone();
                                    s.saving = Some(current(cx).theme.clone());
                                    cx.global_mut::<ThemeStore>().save_copy(theme);
                                }
                            })
                            .border_color(rgb(t.accent)),
                        ),
                )
                .when(duplicate, |d| d.child(small(t).child(label("duplicate"))))
                .child(
                    row()
                        .flex_wrap()
                        .child(menu("random", cx, |s, _| {
                            if let Some(e) = &mut s.colors {
                                s.ticket += 1;
                                e.randomize();
                            }
                        }))
                        .child(menu("from_color", cx, |s, _| {
                            if let Some(e) = &mut s.colors {
                                s.ticket += 1;
                                e.generate();
                            }
                        }))
                        .child(menu("from_image", cx, |s, cx| {
                            s.choose_file(Source::Image, cx)
                        })),
                )
                .child(self.editor_view(cx));
        } else {
            if preferences::palette(&current(cx).theme, cx).is_none() {
                d = d.child(small(t).child(label("missing_theme")));
            }
            d = d
                .child(heading("theme", Control::Theme("graphite"), cx))
                .child(themes(false, cx))
                .child(
                    row()
                        .flex_wrap()
                        .child(
                            menu("copy_theme", cx, Self::start_editor).border_color(rgb(t.accent)),
                        )
                        .child(menu("import", cx, |s, cx| s.choose_file(Source::Theme, cx)))
                        .child(menu("export", cx, Self::export_theme))
                        .child(menu("folder", cx, |_, cx| {
                            cx.open_with_system(&store(cx).config_dir().join("themes"))
                        })),
                )
                .child(rule(t))
                .child(self.effects(cx));
        }
        d
    }

    pub(super) fn board_page(&self, cx: &mut Context<Self>) -> Div {
        let t = theme(cx);
        let linked = current(cx).board.linked;
        let mut d = col().gap(px(10.)).flex_shrink_0().child(self.notices(cx));
        if let Some((set, image)) = &self.set_preview {
            return d.child(
                row().child(img(image.clone()).size(px(228.))).child(
                    col()
                        .gap(px(10.))
                        .flex_1()
                        .min_w_0()
                        .child(label("draft"))
                        .child(div().truncate().child(set.name().to_owned()))
                        .child(
                            row()
                                .flex_wrap()
                                .child(
                                    menu("install", cx, Self::install_set)
                                        .border_color(rgb(t.accent)),
                                )
                                .child(menu("discard", cx, |s, cx| {
                                    s.dismiss_preview(cx);
                                })),
                        ),
                ),
            );
        }
        d = d.child(
            row().child(tr("display.linked")).child(space()).child(
                choice("linked", linked, cx, |_, _, cx| {
                    edit(cx, |p| p.board.linked = !p.board.linked)
                })
                .child(toggle(linked)),
            ),
        );
        if !linked {
            if preferences::palette(&current(cx).board.theme, cx).is_none() {
                d = d.child(small(t).child(label("missing_theme")));
            }
            d = d.child(themes(true, cx));
        }
        d = d.child(rule(t)).child(
            row()
                .flex_wrap()
                .child(tr("display.pieces"))
                .child(space())
                .child(menu("add_set", cx, |s, cx| {
                    s.choose_file(Source::Pieces, cx)
                }))
                .child(menu("folder", cx, |s, cx| {
                    s.choose_file(Source::Directory, cx)
                })),
        );
        let sets = art::SETS
            .into_iter()
            .filter_map(|id| Some((id.to_string(), Set::builtin(id)?)))
            .chain(
                cx.global::<art::Art>()
                    .sets
                    .iter()
                    .map(|(id, set)| (id.clone(), set.clone())),
            )
            .collect::<Vec<_>>();
        let mut list = row().flex_wrap();
        let mut found = false;
        for (id, set) in sets {
            let active = id == current(cx).board.pieces;
            found |= active;
            let icon = cx.global::<art::Art>().icons.get(&id).cloned();
            list = list.child(
                choice(format!("set-{id}"), active, cx, move |_, _, cx| {
                    edit(cx, |p| p.board.pieces = id.clone())
                })
                .w(px(167.))
                .h(px(38.))
                .justify_start()
                .gap(px(5.))
                .when_some(icon, |d, icon| {
                    d.child(
                        img(icon)
                            .w(px(48.))
                            .h(px(24.))
                            .rounded(px(2.))
                            .flex_shrink_0(),
                    )
                })
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(set.name().to_owned()),
                ),
            );
        }
        d.child(list)
            .when(!found, |d| d.child(small(t).child(label("missing_pieces"))))
            .child(rule(t))
            .child(self.board_options(cx))
    }
}

#[cfg(test)]
mod tests {
    use super::{Path, Source, art_error_text, dropped_source, tr};

    #[test]
    fn exported_theme_dropped_on_board_opens_theme_preview() {
        assert_eq!(
            dropped_source(Path::new("my-theme.TOML"), "board"),
            Source::Theme
        );
        assert_eq!(
            dropped_source(Path::new("pieces.toml"), "appearance"),
            Source::Pieces
        );
        assert_eq!(
            dropped_source(Path::new("pieces.zip"), "appearance"),
            Source::Pieces
        );
    }

    #[test]
    fn image_and_install_errors_follow_language_and_preserve_diagnostics() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let original = gazchess_i18n::language();
        let stored = ["display.image_error", "pieces.install"].map(str::to_owned);
        gazchess_i18n::set_language("en");
        let english = stored.each_ref().map(|error| art_error_text(error));
        gazchess_i18n::set_language("lv");
        for (error, previous) in stored.iter().zip(english) {
            assert_ne!(art_error_text(error), previous);
            assert_eq!(art_error_text(error), tr(error));
        }
        let diagnostic = r"C:\art\{file}.svg · invalid SVG";
        assert_eq!(art_error_text(diagnostic), diagnostic);
        gazchess_i18n::set_language(original);
    }
}
