//! Controls shared by the Appearance and Board sections.
use super::px;
use super::*;
use gazchess_palette::{Color, Role};
use gazchess_settings::FontStyle as Typeface;

const FONTS: [&str; 3] = ["ui", "notation", "numbers"];
const PAGE_SIZE: usize = 10;
const SAMPLE: &str = "Aa0ЖяЁҐґЇїІіЄєЎўĀāČčĒēĢģĪīĶķĻļŅņŠšŪūŽž−→";
const EFFECTS: &[&str] = &[
    "typography",
    "scale",
    "ui",
    "notation",
    "numbers",
    "family",
    "size",
    "weight",
    "effects",
    "blur",
    "acrylic",
    "mica",
    "window_opacity",
    "background_opacity",
    "glass_titlebar",
    "glass_menus",
    "background_image",
    "image_opacity",
    "layout",
    "radius",
    "shadows",
    "animations",
    "spacing",
    "border",
    "sommelier",
];
const BOARD: &[&str] = &[
    "geometry",
    "coordinates",
    "outside",
    "inside",
    "orientation",
    "white",
    "black",
    "piece_size",
    "padding",
    "cell_radius",
    "border",
    "surface",
    "solid",
    "wood",
    "image",
    "signals",
    "last_move",
    "legal",
    "check",
    "animation_ms",
    "annotation",
    "circle",
    "square",
    "arrow",
    "kind",
    "classic",
    "minimal",
    "rounded",
    "neon",
    "dashed",
    "highlight",
    "thickness",
    "opacity",
    "head",
    "outline",
    "color",
    "linked",
    "board_theme",
    "pieces",
];

fn text(key: &str) -> &'static str {
    tr(&format!("display.{key}"))
}

fn arrow_title(index: usize) -> String {
    gazchess_i18n::tr_format("display.arrow", &[("n", &(index + 1).to_string())])
}

pub(super) fn searchable(query: &str, section: &str) -> bool {
    let keys = match section {
        "appearance" => EFFECTS,
        "board" => BOARD,
        _ => return false,
    };
    keys.iter().any(|&key| {
        let name = format!("display.{key}");
        [key, tr(&name), tr_en(&name)]
            .iter()
            .any(|s| s.to_lowercase().contains(query))
    })
}

/// Check the requested weight as well as the family. Fonts in the same family
/// may have different coverage for Cyrillic, Latvian and mathematical symbols.
pub(crate) fn supports(style: &Typeface, cx: &App) -> bool {
    if style.family.is_empty() {
        return true;
    }
    let fonts = cx.text_system();
    let mut font = gpui::font(style.family.clone());
    font.weight = FontWeight(f32::from(style.weight));
    let id = fonts.resolve_font(&font);
    if !fonts
        .get_font_for_id(id)
        .is_some_and(|resolved| resolved.family == font.family)
    {
        return false;
    }
    // DirectWrite can return a successful advance for glyph zero (the missing
    // glyph). Inspect shaped runs to catch that case and any font substitutions.
    thread_local! {
        static COVERAGE: std::cell::RefCell<std::collections::HashMap<FontId, bool>> = Default::default();
    }
    COVERAGE.with_borrow_mut(|checked| {
        *checked.entry(id).or_insert_with(|| {
            let system = WindowTextSystem::new(fonts.clone());
            let run = TextRun {
                font,
                len: SAMPLE.len(),
                ..Default::default()
            };
            let layout = system.layout_line(SAMPLE, gpui::px(f32::from(style.size)), &[run], None);
            !layout.runs.is_empty()
                && layout.runs.iter().all(|run| {
                    run.font_id == id
                        && !run.glyphs.is_empty()
                        && run.glyphs.iter().all(|g| g.id.0 != 0)
                })
        })
    })
}

#[derive(Default)]
pub(super) struct FontPicker {
    open: Option<usize>,
    names: Option<Vec<String>>,
    loading: bool,
    page: usize,
}

impl FontPicker {
    pub(super) fn dismiss(&mut self) -> bool {
        self.open.take().is_some()
    }
}

fn describe(key: &str, value: String) -> String {
    if value.is_empty() {
        return match key {
            "family" => text("system"),
            "color" => text("inherit"),
            _ => "—",
        }
        .into();
    }
    if matches!(
        key,
        "blur" | "coordinates" | "orientation" | "annotation" | "surface" | "kind"
    ) {
        return text(&value).into();
    }
    match (key, value.as_str()) {
        ("family" | "image" | "background_image", _) => value,
        (_, "true") => text("enabled").into(),
        (_, "false") => text("off").into(),
        _ => value,
    }
}

pub(super) fn differences(a: &Preferences, b: &Preferences) -> Vec<String> {
    let mut lines = Vec::new();
    macro_rules! fields {
        ($scope:expr, $old:expr, $new:expr, $($field:ident),+) => {{
            let scope = $scope;
            $(
                if $old.$field != $new.$field {
                    let key = stringify!($field);
                    let label = if key == "theme" { text("board_theme") } else { text(key) };
                    let before = describe(key, $old.$field.to_string());
                    let after = describe(key, $new.$field.to_string());
                    lines.push(format!("{scope} · {label}    {before}  →  {after}"));
                }
            )+
        }};
    }
    fields!(
        text("effects"),
        a.appearance,
        b.appearance,
        sommelier,
        scale,
        blur,
        opacity,
        background_opacity,
        glass_titlebar,
        glass_menus,
        background_image,
        image_opacity,
        radius,
        shadows,
        animations,
        spacing,
        border
    );
    for (index, key) in FONTS.into_iter().enumerate() {
        fields!(
            text(key),
            typeface(a, index),
            typeface(b, index),
            family,
            size,
            weight
        );
    }
    fields!(
        text("geometry"),
        a.board,
        b.board,
        linked,
        theme,
        pieces,
        coordinates,
        orientation,
        piece_size,
        padding,
        radius,
        border,
        surface,
        image,
        last_move,
        legal,
        check,
        animation_ms,
        annotation
    );
    for i in 0..3 {
        fields!(
            arrow_title(i),
            a.board.arrows[i],
            b.board.arrows[i],
            kind,
            thickness,
            opacity,
            head,
            outline,
            color
        );
    }
    lines
}

fn typeface(p: &Preferences, index: usize) -> &Typeface {
    [
        &p.appearance.ui,
        &p.appearance.notation,
        &p.appearance.numbers,
    ][index]
}

fn typeface_mut(p: &mut Preferences, index: usize) -> &mut Typeface {
    match index {
        0 => &mut p.appearance.ui,
        1 => &mut p.appearance.notation,
        _ => &mut p.appearance.numbers,
    }
}

fn press(
    id: String,
    title: impl Into<SharedString>,
    active: bool,
    cx: &mut Context<Settings>,
    action: impl Fn(&mut Settings, &mut Context<Settings>) + Clone + 'static,
) -> Stateful<Div> {
    let t = theme(cx);
    let click = action.clone();
    let control = row()
        .h(px(26.))
        .max_w(relative(1.))
        .px(px(7.))
        .rounded(px(3.))
        .border(px(current(cx).appearance.border as f32))
        .justify_center()
        .whitespace_nowrap()
        .bg(rgb(if active {
            t.selected
        } else {
            t.color(Role::Button)
        }))
        .border_color(rgb(if active { t.accent } else { t.rule }))
        .id(SharedString::from(id))
        .focusable()
        .tab_stop(true)
        .cursor_pointer()
        .hover(move |b| b.bg(rgb(t.color(Role::Hover))).border_color(rgb(t.subtle)))
        .active(move |b| b.bg(rgb(t.color(Role::Pressed))))
        .focus_visible(move |b| b.border_2().border_color(rgb(t.color(Role::Focus))))
        .child(div().min_w_0().truncate().child(title.into()))
        .on_click(cx.listener(move |s, _, _, cx| {
            s.file_error = None;
            click(s, cx);
            cx.notify();
        }))
        .on_key_down(cx.listener(move |s, e: &KeyDownEvent, _, cx| {
            if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                if !e.is_held {
                    s.file_error = None;
                    action(s, cx);
                    cx.notify();
                }
            }
        }));
    super::reveal_on_tab(control, cx)
}

fn group(title: impl Into<SharedString>, t: Theme) -> Div {
    row()
        .mt(px(7.))
        .mb(px(3.))
        .child(div().font_weight(FontWeight::MEDIUM).child(title.into()))
        .child(rule(t).flex_1())
}

/// Accessors identify the same field on the render snapshot, the factory defaults
/// and the latest preferences at activation time. No callback replaces a stale snapshot.
struct Controls<'a, 'b> {
    cx: &'a mut Context<'b, Settings>,
    current: Preferences,
    defaults: Preferences,
    scope: &'static str,
    t: Theme,
}

fn adjusted(value: u16, min: u16, max: u16, step: u16, up: bool) -> u16 {
    let next = if up {
        value.saturating_add(step)
    } else {
        value.saturating_sub(step)
    };
    next.clamp(min, max)
}

fn image_reference(
    path: &std::path::Path,
    base: Option<&std::path::Path>,
) -> Result<String, String> {
    let relative = base.and_then(|b| path.strip_prefix(b).ok()).unwrap_or(path);
    relative
        .to_str()
        .map(str::to_owned)
        .ok_or_else(|| path.display().to_string())
}

impl<'a, 'b> Controls<'a, 'b> {
    fn new(scope: &'static str, cx: &'a mut Context<'b, Settings>) -> Self {
        Self {
            current: current(cx).clone(),
            defaults: Preferences::default(),
            scope,
            t: theme(cx),
            cx,
        }
    }

    fn reset<T: Clone + 'static>(
        &mut self,
        key: &str,
        field: impl Fn(&mut Preferences) -> &mut T + Copy + 'static,
    ) -> Stateful<Div> {
        let value = field(&mut self.defaults).clone();
        press(
            format!("{}.{}.reset", self.scope, key),
            text("reset"),
            false,
            self.cx,
            move |_, cx| edit(cx, |p| *field(p) = value.clone()),
        )
        .text_size(px(11.5))
        .text_color(rgb(self.t.subtle))
    }

    fn switch(
        &mut self,
        key: &str,
        field: impl Fn(&mut Preferences) -> &mut bool + Copy + 'static,
    ) -> Div {
        let value = *field(&mut self.current);
        let toggle = press(
            format!("{}.{}", self.scope, key),
            text(if value { "enabled" } else { "off" }),
            value,
            self.cx,
            move |_, cx| {
                edit(cx, |p| {
                    let v = field(p);
                    *v = !*v;
                });
            },
        );
        row()
            .flex_wrap()
            .child(text(key))
            .child(space())
            .child(toggle.min_w(px(66.)))
            .child(self.reset(key, field))
    }

    fn number<T: Copy + Into<u16> + TryFrom<u16> + 'static>(
        &mut self,
        key: &str,
        (min, max, step): (u16, u16, u16),
        unit: &str,
        field: impl Fn(&mut Preferences) -> &mut T + Copy + 'static,
    ) -> Div {
        let value = (*field(&mut self.current)).into();
        let mut stepper = |up| {
            let symbol = if up { "+" } else { "−" };
            press(
                format!("{}.{}.{symbol}", self.scope, key),
                symbol,
                false,
                self.cx,
                move |_, cx| {
                    edit(cx, |p| {
                        let slot = field(p);
                        let next = adjusted((*slot).into(), min, max, step, up);
                        if let Ok(v) = T::try_from(next) {
                            *slot = v;
                        }
                    })
                },
            )
            .w(px(27.))
            .text_size(px(13.))
        };
        row()
            .flex_wrap()
            .child(text(key))
            .child(space())
            .child(
                row()
                    .child(stepper(false))
                    .child(
                        div()
                            .w(px(61.))
                            .text_size(px(12.))
                            .text_center()
                            .font_family(MONO)
                            .child(format!("{value}{unit}")),
                    )
                    .child(stepper(true)),
            )
            .child(self.reset(key, field))
    }

    fn choice(
        &mut self,
        key: &str,
        options: &[&'static str],
        field: impl Fn(&mut Preferences) -> &mut String + Copy + 'static,
    ) -> Div {
        let value = field(&mut self.current).clone();
        let mut choices = row().flex_wrap().min_w_0().max_w(relative(1.)).gap(px(4.));
        for &option in options {
            choices = choices.child(press(
                format!("{}.{}.{}", self.scope, key, option),
                text(option),
                value == option,
                self.cx,
                move |_, cx| edit(cx, |p| *field(p) = option.into()),
            ));
        }
        let header = row().flex_wrap().child(text(key)).child(space());
        if options.len() > 4 {
            col()
                .flex_shrink_0()
                .gap(px(4.))
                .child(header.child(self.reset(key, field)))
                .child(choices)
        } else {
            header.child(choices).child(self.reset(key, field))
        }
    }

    fn image(&mut self, board: bool) -> Div {
        let key = if board { "image" } else { "background_image" };
        let field: fn(&mut Preferences) -> &mut String = if board {
            |p| &mut p.board.image
        } else {
            |p| &mut p.appearance.background_image
        };
        let path = field(&mut self.current).clone();
        let select = press(
            format!("{}.pick", self.scope),
            text("choose"),
            false,
            self.cx,
            move |s, cx| {
                s.pick_image(board, cx);
            },
        );
        col()
            .flex_shrink_0()
            .gap(px(4.))
            .child(
                row()
                    .flex_wrap()
                    .child(text(key))
                    .child(space())
                    .child(select)
                    .child(self.reset(key, field)),
            )
            .when(!path.is_empty(), |d| {
                d.child(small(self.t).truncate().child(path))
            })
    }

    fn fonts(&mut self, picker: &FontPicker, index: usize) -> Div {
        let style = typeface(&self.current, index);
        let family = style.family.clone();
        let active = picker.open == Some(index);
        let mut list = col().flex_shrink_0().gap(px(5.));
        let title = if family.is_empty() {
            text("system")
        } else {
            family.as_str()
        };
        let select = press(
            format!("{}.choose", self.scope),
            format!("{title}  ▾"),
            active,
            self.cx,
            move |s, cx| s.open_fonts(index, cx),
        )
        .max_w(px(246.));
        let fallback = !supports(style, self.cx);
        list = list.child(
            row()
                .flex_wrap()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .child(text(self.scope)),
                )
                .child(space())
                .child(select)
                .child(self.reset("family", move |p| &mut typeface_mut(p, index).family)),
        );
        if fallback {
            list = list.child(
                small(self.t)
                    .text_color(rgb(self.t.warning))
                    .child(text("font_fallback")),
            );
        }
        if active {
            if let Some(names) = &picker.names {
                let pages = names.len().div_ceil(PAGE_SIZE).max(1);
                let page = picker.page.min(pages - 1);
                let mut nav = row()
                    .flex_wrap()
                    .child(press(
                        format!("{}.system", self.scope),
                        text("system"),
                        family.is_empty(),
                        self.cx,
                        move |s, cx| {
                            s.fonts.open = None;
                            edit(cx, |p| typeface_mut(p, index).family.clear());
                        },
                    ))
                    .child(space());
                if pages > 1 {
                    nav = nav
                        .child(press(
                            format!("{}.prev", self.scope),
                            "‹",
                            false,
                            self.cx,
                            move |s, _| {
                                s.fonts.page = (page + pages - 1) % pages;
                            },
                        ))
                        .child(small(self.t).child(format!("{} / {pages}", page + 1)))
                        .child(press(
                            format!("{}.next", self.scope),
                            "›",
                            false,
                            self.cx,
                            move |s, _| {
                                s.fonts.page = (page + 1) % pages;
                            },
                        ));
                }
                let mut menu = col()
                    .flex_shrink_0()
                    .p(px(6.))
                    .gap(px(4.))
                    .bg(rgb(self.t.panel))
                    .child(nav);
                for (line, pair) in names[page * PAGE_SIZE..]
                    .chunks(2)
                    .take(PAGE_SIZE / 2)
                    .enumerate()
                {
                    let mut r = row().flex_wrap();
                    for (column, name) in pair.iter().enumerate() {
                        let selected = name.clone();
                        r = r.child(
                            press(
                                format!("{}.fonts.{line}.{column}", self.scope),
                                name.clone(),
                                *name == family,
                                self.cx,
                                move |s, cx| {
                                    s.fonts.open = None;
                                    edit(cx, |p| {
                                        typeface_mut(p, index).family.clone_from(&selected)
                                    });
                                },
                            )
                            .w(px(216.))
                            .justify_start(),
                        );
                    }
                    menu = menu.child(r);
                }
                list = list.child(menu);
            } else {
                list = list.child(small(self.t).child(text("fonts_loading")));
            }
        }
        list.child(self.number("size", (9, 24, 1), text("px"), move |p| {
            &mut typeface_mut(p, index).size
        }))
        .child(self.number("weight", (100, 900, 100), "", move |p| {
            &mut typeface_mut(p, index).weight
        }))
    }

    fn arrow_color(&mut self, index: usize) -> Div {
        let value = self.current.board.arrows[index].color.clone();
        let selected = Color::parse(&value);
        let strip = row()
            .flex_wrap()
            .child(text("color"))
            .child(space())
            .when_some(selected, |r, color| {
                r.child(div().size(px(14.)).bg(rgba(color.0)))
                    .child(small(self.t).font_family(MONO).child(color.hex()))
            })
            .child(press(
                format!("{}.inherit", self.scope),
                text("inherit"),
                selected.is_none(),
                self.cx,
                move |_, cx| {
                    edit(cx, |p| p.board.arrows[index].color.clear());
                },
            ))
            .child(press(
                format!("{}.paste", self.scope),
                text("paste"),
                false,
                self.cx,
                move |s, cx| {
                    let color = cx
                        .read_from_clipboard()
                        .and_then(|item| item.text())
                        .and_then(|raw| Color::parse(&raw));
                    if let Some(color) = color {
                        edit(cx, |p| p.board.arrows[index].color = color.hex());
                    } else {
                        s.file_error = Some(text("bad_color").to_owned());
                    }
                },
            ));
        let mut swatches = row().flex_wrap().gap(px(5.));
        for rgb24 in [
            0xf26b7a, 0xf8997b, 0xffcb66, 0x93d86c, 0x63dbbf, 0x6ad7ee, 0x91c3ff, 0xa593ff,
            0xe29fd3, 0xffffff, 0x141619,
        ] {
            let color = Color::rgb(rgb24);
            let swatch = press(
                format!("{}.color.{rgb24}", self.scope),
                "",
                selected == Some(color),
                self.cx,
                move |_, cx| edit(cx, |p| p.board.arrows[index].color = color.hex()),
            )
            .w(px(29.))
            .px_0()
            .gap_0()
            .child(div().size(px(17.)).rounded(px(2.)).bg(rgb(rgb24)));
            swatches = swatches.child(swatch);
        }
        col()
            .flex_shrink_0()
            .gap(px(5.))
            .child(strip)
            .child(swatches)
    }
}

impl Settings {
    fn open_fonts(&mut self, index: usize, cx: &mut Context<Self>) {
        self.fonts.open = (self.fonts.open != Some(index)).then_some(index);
        if self.fonts.open.is_none() || self.fonts.loading {
            return;
        }
        if self.fonts.names.is_some() {
            self.select_font_page(index, cx);
            return;
        }
        self.fonts.loading = true;
        let fonts = cx.text_system().clone();
        let names = cx.background_spawn(async move {
            let mut names = fonts.all_font_names();
            names.retain(|name| !name.is_empty() && !name.starts_with('@'));
            names.sort_by_cached_key(|name| name.to_lowercase());
            names
        });
        cx.spawn(async move |view, cx| {
            let names = names.await;
            let _ = view.update(cx, |s, cx| {
                s.fonts.names = Some(names);
                s.fonts.loading = false;
                if let Some(i) = s.fonts.open {
                    s.select_font_page(i, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select_font_page(&mut self, index: usize, cx: &App) {
        let active = &typeface(current(cx), index).family;
        self.fonts.page = self
            .fonts
            .names
            .as_ref()
            .and_then(|names| names.iter().position(|name| name == active))
            .unwrap_or(0)
            / PAGE_SIZE;
    }

    fn pick_image(&mut self, board: bool, cx: &mut Context<Self>) {
        let dialogs = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(text("choose").into()),
        });
        let base = store(cx)
            .config_dir()
            .parent()
            .filter(|_| store(cx).portable())
            .map(ToOwned::to_owned);
        cx.spawn(async move |view, cx| {
            let Ok(result) = dialogs.await else { return };
            let selected = match result {
                Ok(Some(paths)) if !paths.is_empty() => {
                    let path = paths[0].clone();
                    cx.background_spawn(async move {
                        crate::art::read_image(&path, if board { 640 } else { 1920 })?;
                        image_reference(&path, base.as_deref())
                    })
                    .await
                }
                Err(e) => Err(e.to_string()),
                _ => return,
            };
            let _ = view.update(cx, |s, cx| {
                match selected {
                    Ok(path) => edit(cx, |p| {
                        if board {
                            p.board.image = path;
                            p.board.surface = "custom".into();
                        } else {
                            p.appearance.background_image = path;
                        }
                    }),
                    Err(error) => s.file_error = Some(format!("{} {error}", text("image_error"))),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn effects(&self, cx: &mut Context<Self>) -> Div {
        let mut ui = Controls::new("appearance", cx);
        let mut page = col()
            .flex_shrink_0()
            .gap(px(7.))
            .child(self.unlock_resize(ui.cx))
            .child(group(text("typography"), ui.t))
            .child(ui.number("scale", (75, 150, 5), "%", |p| &mut p.appearance.scale));
        for (index, key) in FONTS.into_iter().enumerate() {
            ui.scope = key;
            page = page.child(ui.fonts(&self.fonts, index));
        }
        ui.scope = "appearance";
        let a = &ui.current.appearance;
        let unsupported = !crate::theme::supports_glass(a)
            && (a.blur != "off" || a.glass_menus || a.glass_titlebar);
        page.child(group(text("effects"), ui.t))
            .child(ui.choice("blur", &["off", "blur", "acrylic", "mica"], |p| {
                &mut p.appearance.blur
            }))
            .when(unsupported, |d| {
                d.child(small(ui.t).child(if cfg!(windows) {
                    label("unsupported_blur")
                } else {
                    text("no_blur")
                }))
            })
            .child(ui.number("window_opacity", (40, 100, 5), "%", |p| {
                &mut p.appearance.opacity
            }))
            .child(ui.number("background_opacity", (0, 100, 5), "%", |p| {
                &mut p.appearance.background_opacity
            }))
            .child(ui.switch("glass_titlebar", |p| &mut p.appearance.glass_titlebar))
            .child(ui.switch("glass_menus", |p| &mut p.appearance.glass_menus))
            .child(ui.image(false))
            .child(ui.number("image_opacity", (0, 100, 5), "%", |p| {
                &mut p.appearance.image_opacity
            }))
            .child(group(text("layout"), ui.t))
            .child(ui.number("radius", (0, 24, 1), text("px"), |p| {
                &mut p.appearance.radius
            }))
            .child(ui.number("spacing", (0, 16, 1), text("px"), |p| {
                &mut p.appearance.spacing
            }))
            .child(ui.number("border", (0, 4, 1), text("px"), |p| {
                &mut p.appearance.border
            }))
            .child(ui.switch("shadows", |p| &mut p.appearance.shadows))
            .child(ui.switch("animations", |p| &mut p.appearance.animations))
    }

    pub(super) fn board_options(&self, cx: &mut Context<Self>) -> Div {
        let mut ui = Controls::new("board", cx);
        let mut page = col()
            .flex_shrink_0()
            .gap(px(7.))
            .child(group(text("geometry"), ui.t))
            .child(
                ui.choice("coordinates", &["outside", "inside", "off"], |p| {
                    &mut p.board.coordinates
                }),
            )
            .child(ui.choice("orientation", &["auto", "white", "black"], |p| {
                &mut p.board.orientation
            }))
            .child(ui.number("piece_size", (50, 100, 5), "%", |p| &mut p.board.piece_size))
            .child(ui.number("padding", (0, 24, 1), text("px"), |p| &mut p.board.padding))
            .child(ui.number("cell_radius", (0, 16, 1), text("px"), |p| {
                &mut p.board.radius
            }))
            .child(ui.switch("border", |p| &mut p.board.border))
            .child(ui.choice("surface", &["solid", "wood", "custom"], |p| {
                &mut p.board.surface
            }))
            .child(ui.image(true))
            .child(group(text("signals"), ui.t))
            .child(ui.switch("last_move", |p| &mut p.board.last_move))
            .child(ui.switch("legal", |p| &mut p.board.legal))
            .child(ui.switch("check", |p| &mut p.board.check))
            .child(ui.number("animation_ms", (0, 500, 20), text("ms"), |p| {
                &mut p.board.animation_ms
            }))
            .child(ui.choice("annotation", &["circle", "square"], |p| {
                &mut p.board.annotation
            }));
        for (index, key) in ["arrow_1", "arrow_2", "arrow_3"].into_iter().enumerate() {
            ui.scope = key;
            page = page
                .child(group(arrow_title(index), ui.t))
                .child(ui.choice(
                    "kind",
                    &[
                        "classic",
                        "minimal",
                        "rounded",
                        "neon",
                        "dashed",
                        "highlight",
                        "off",
                    ],
                    move |p| &mut p.board.arrows[index].kind,
                ))
                .child(ui.arrow_color(index))
                .child(ui.number("thickness", (1, 18, 1), text("px"), move |p| {
                    &mut p.board.arrows[index].thickness
                }))
                .child(ui.number("opacity", (0, 100, 5), "%", move |p| {
                    &mut p.board.arrows[index].opacity
                }))
                .child(ui.number("head", (4, 28, 1), text("px"), move |p| {
                    &mut p.board.arrows[index].head
                }))
                .child(ui.switch("outline", move |p| &mut p.board.arrows[index].outline));
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::{
        BOARD, EFFECTS, FontPicker, Preferences, adjusted, arrow_title, differences,
        image_reference, searchable, text,
    };
    use std::path::Path;

    #[test]
    fn escape_dismisses_only_a_visible_font_picker() {
        let mut picker = FontPicker::default();
        assert!(!picker.dismiss());
        picker.open = Some(2);
        assert!(picker.dismiss());
        assert!(!picker.dismiss());
    }

    #[test]
    fn localized_search_and_preview_cover_both_sections() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let before = Preferences::default();
        let mut after = before.clone();
        after.appearance.sommelier = true;
        after.appearance.scale = 125;
        after.appearance.blur = "mica".into();
        after.appearance.notation.family = "Rīga".into();
        after.appearance.ui.weight = 700;
        after.appearance.numbers.size = 10;
        after.board.linked = false;
        after.board.theme = "user-harbor".into();
        after.board.pieces = "outline".into();
        after.board.annotation = "square".into();
        after.board.arrows[0].color = "#FEDDBC33".into();
        after.board.arrows[1].kind = "dashed".into();
        after.board.arrows[2].outline = false;
        let current = gazchess_i18n::language();
        for language in gazchess_i18n::LANGUAGES {
            gazchess_i18n::set_language(language);
            assert!(searchable("window opacity", "appearance"));
            assert!(searchable(&text("weight").to_lowercase(), "appearance"));
            assert!(searchable(&text("check").to_lowercase(), "board"));
            assert!(!searchable("coordinates", "appearance"));
            for key in EFFECTS.iter().chain(BOARD) {
                assert_ne!(text(key), "…", "{language}: {key}");
            }
            assert!(differences(&before, &before).is_empty());
            let changes = differences(&before, &after);
            assert_eq!(changes.len(), 13);
            let summary = changes.join("\n");
            for value in [
                "Rīga",
                "user-harbor",
                "#FEDDBC33",
                &arrow_title(1),
                text("square"),
                text("dashed"),
            ] {
                assert!(summary.contains(value), "{language}: {value}");
            }
            assert!(!summary.contains('…'));
        }
        gazchess_i18n::set_language(current);
    }

    #[test]
    fn image_inside_portable_bundle_uses_relative_path() {
        let base = Path::new("GazChess");
        let inside = base.join("data").join("Фон доски.png");
        let outside = Path::new("GazChess-old").join("outside.jpg");
        assert_eq!(
            Path::new(&image_reference(&inside, Some(base)).unwrap()),
            Path::new("data").join("Фон доски.png")
        );
        assert_eq!(
            Path::new(&image_reference(&outside, Some(base)).unwrap()),
            outside
        );
        assert_eq!(Path::new(&image_reference(&inside, None).unwrap()), inside);
    }

    #[test]
    fn incremental_changes_stay_within_toml_limits() {
        assert_eq!(adjusted(149, 75, 150, 5, true), 150);
        assert_eq!(adjusted(40, 40, 100, 5, false), 40);
        assert_eq!(adjusted(4, 0, 500, 20, false), 0);
        assert_eq!(adjusted(100, 100, 900, 100, true), 200);
    }
}
