//! Shared local graph. A slot is one exact path node, even when two
//! positions have the same FEN. Cropping affects only the on-screen view.
use super::{Library, Phase, Workbench, preferences, px};
use crate::theme::{MONO, Theme, UI};
use gazchess_i18n::{language, tr};
use gazchess_palette::Role;
use gazchess_pgn::NodeId;
use gpui::{prelude::*, *};
use resvg::{tiny_skia, usvg};
use std::{cell::Cell, fmt::Write as _, io::Write as _, ops::Range, path::PathBuf, rc::Rc};

pub(crate) fn balance(value: &str) -> Option<f32> {
    let s = value.trim().replace('−', "-").replace(',', ".");
    if let Some(distance) = s.trim_start_matches(['-', '+']).strip_prefix('M') {
        distance.parse::<u32>().ok()?;
        return Some(if s.starts_with('-') { 0. } else { 1. });
    }
    let cp = s.parse::<f32>().ok()?;
    cp.is_finite().then(|| 0.5 + 0.5 * (cp / 4.).tanh())
}

fn viewport(n: usize, cursor: usize, zoom: u8) -> Range<usize> {
    let visible = n.div_ceil(1usize << zoom.min(10)).max(3).min(n);
    let first = cursor.saturating_sub(visible / 2).min(n - visible);
    first..first + visible
}

pub(crate) fn zoom(level: u8, delta: i8, count: usize) -> u8 {
    let max = (0..=10)
        .find(|&n| viewport(count, 0, n).len() <= 3)
        .unwrap_or(10);
    level.min(max).saturating_add_signed(delta).min(max)
}

pub(super) fn hit(visible: &Range<usize>, x: f32, width: f32) -> Option<usize> {
    if visible.is_empty() || width <= 0. || !x.is_finite() || !(0. ..=width).contains(&x) {
        return None;
    }
    let n = visible.len();
    Some(visible.start + ((x / width * n as f32) as usize).min(n - 1))
}

struct Datum {
    node: NodeId,
    name: String,
    score: Option<String>,
    mate: bool,
    mistake: bool,
    category: Option<&'static str>,
}

impl Datum {
    fn value(&self) -> Option<f32> {
        self.score.as_deref().and_then(balance)
    }
    fn label(&self) -> String {
        let name = if self.name.is_empty() {
            tr("workbench.start")
        } else {
            &self.name
        };
        let score = self
            .score
            .as_deref()
            .unwrap_or_else(|| tr("workbench.missing"));
        let score = if language().starts_with("en") {
            score.replace(',', ".")
        } else {
            score.to_string()
        };
        let mut label = format!("{name}    {score}");
        if let Some(key) = self.category {
            let _ = write!(label, "    {}", tr(key));
        }
        label
    }
}

struct Plot {
    data: Vec<Datum>,
    cursor: usize,
    zoom: u8,
    t: Theme,
}

struct Hint(String);
impl Render for Hint {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = preferences::theme(cx);
        div()
            .px(px(8.))
            .py(px(4.))
            .max_w(px(310.))
            .rounded(px(3.))
            .bg(rgb(t.panel))
            .text_size(px(12.))
            .text_color(rgb(t.text))
            .border_1()
            .border_color(rgb(t.rule))
            .child(self.0.clone())
    }
}

impl Plot {
    fn studio(view: &Workbench) -> Self {
        let line = &view.timeline;
        let data = line
            .scores
            .iter()
            .enumerate()
            .map(|(i, score)| {
                let node = line.nodes.get(i).copied().unwrap_or(i as u32);
                let name = if i == 0 {
                    String::new()
                } else {
                    line.moves.get(i - 1).cloned().unwrap_or_default()
                };
                let category = line.mistakes.get(&node).copied();
                Datum {
                    node,
                    name,
                    score: score.clone(),
                    mate: score.as_ref().is_some_and(|s| s.contains('M')),
                    mistake: category.is_some(),
                    category,
                }
            })
            .collect();
        Self {
            data,
            cursor: line.cursor,
            zoom: line.zoom,
            t: view.theme,
        }
    }
    fn library(view: &Library, t: Theme) -> Option<Self> {
        let e = view.entry.as_ref()?;
        let same = view.review.matches(&e.nodes);
        let data = e
            .nodes
            .iter()
            .enumerate()
            .map(|(i, &node)| {
                let point = same.then(|| view.review.point(i)).flatten();
                let name = e.doc.nodes[node as usize].san.clone();
                Datum {
                    node,
                    name,
                    mate: point.as_ref().is_some_and(|p| p.mate),
                    mistake: point.as_ref().is_some_and(|p| p.mistake),
                    category: point.as_ref().and_then(|p| p.category),
                    score: point.map(|p| p.score),
                }
            })
            .collect();
        Some(Self {
            data,
            cursor: e.ply,
            zoom: e.zoom,
            t,
        })
    }
    fn view<T: 'static>(
        self,
        height: f32,
        interactive: bool,
        cx: &mut Context<T>,
        select: impl Fn(&mut T, usize, &mut Context<T>) + 'static,
    ) -> Div {
        let t = self.t;
        let view = viewport(self.data.len(), self.cursor, self.zoom);
        let origin = Rc::new(Cell::new((0f32, 0f32)));
        let geometry = origin.clone();
        let data = Rc::new(self.data);
        let chart = data.clone();
        let area = view.clone();
        let active = self.cursor;
        let body = canvas(
            move |bounds, _, _| {
                geometry.set((f32::from(bounds.origin.x), f32::from(bounds.size.width)))
            },
            move |bounds, _, w, _| {
                let mut axis = PathBuilder::stroke(px(1.));
                let mut cursor = PathBuilder::stroke(px(1.5));
                let mut line = PathBuilder::stroke(px(1.5));
                let mut marks = PathBuilder::fill();
                let mut mates = PathBuilder::fill();
                let mut errors = PathBuilder::fill();
                let center = bounds.center().y - px(1.5);
                axis.move_to(point(bounds.left(), center));
                axis.line_to(point(bounds.right(), center));
                let step = bounds.size.width / area.len().max(1) as f32;
                let mut previous = None;
                for (offset, i) in area.enumerate() {
                    let x = bounds.left() + step * (offset as f32 + 0.5);
                    let d = &chart[i];
                    if active == i {
                        cursor.move_to(point(x, bounds.top()));
                        cursor.line_to(point(x, bounds.bottom()));
                    }
                    let Some(v) = d.value() else {
                        previous = None;
                        continue;
                    };
                    let y = bounds.top() + px(8.) + (bounds.size.height - px(19.)) * (1. - v);
                    let pos = point(x, y);
                    if let Some(last) = previous {
                        line.move_to(last);
                        line.line_to(pos);
                    }
                    previous = Some(pos);
                    if d.mate {
                        let r = px(4.);
                        mates.add_polygon(
                            &[
                                point(x - r, y),
                                point(x, y - r),
                                point(x + r, y),
                                point(x, y + r),
                            ],
                            true,
                        );
                    } else {
                        let r = px(if active == i { 3. } else { 1.65 });
                        marks.add_polygon(
                            &[
                                point(x - r, y - r),
                                point(x + r, y - r),
                                point(x + r, y + r),
                                point(x - r, y + r),
                            ],
                            true,
                        );
                    }
                    if d.mistake {
                        let bottom = bounds.bottom() - px(1.);
                        errors.add_polygon(
                            &[
                                point(x - px(3.), bottom),
                                point(x, bottom - px(6.)),
                                point(x + px(3.), bottom),
                            ],
                            true,
                        );
                    }
                }
                for (path, color) in [
                    (axis, t.rule),
                    (cursor, t.subtle),
                    (line, t.color(Role::Evaluation)),
                    (marks, t.text),
                    (mates, t.accent),
                    (errors, t.warning),
                ] {
                    if let Ok(path) = path.build() {
                        w.paint_path(path, rgb(color));
                    }
                }
            },
        )
        .size_full();
        let pick = move |x: Pixels| {
            let (left, width) = origin.get();
            hit(&view, f32::from(x) - left, width)
        };
        let hover = pick.clone();
        let mut frame = div()
            .h(px(height.max(28.)))
            .w_full()
            .overflow_hidden()
            .bg(rgb(t.editor))
            .child(body)
            .id("review-graph")
            .tooltip(move |w, cx| {
                let tip = hover(w.mouse_position().x)
                    .and_then(|i| data.get(i))
                    .map_or_else(|| tr("review.graph_key").into(), Datum::label);
                cx.new(|_| Hint(tip)).into()
            });
        if interactive {
            frame = frame.cursor_pointer().on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    if let Some(i) = pick(e.position.x) {
                        select(s, i, cx);
                        cx.notify();
                    }
                }),
            );
        }
        div().w_full().flex_shrink_0().child(frame)
    }
}

impl Workbench {
    pub(crate) fn graph_view(&self, height: f32, cx: &mut Context<Self>) -> Div {
        Plot::studio(self).view(height, self.phase == Phase::Manual, cx, |v, i, _| v.seek(i))
    }
    pub(crate) fn export_graph(&self, png: bool, cx: &mut Context<Self>) {
        let stamp = self.timeline.stamp;
        prompt(Plot::studio(self), png, cx, move |v, key| {
            if v.timeline.stamp == stamp {
                v.message = key.to_owned();
            }
        })
    }
}

fn control(
    id: &'static str,
    title: &'static str,
    cx: &mut Context<Library>,
    invoke: fn(&mut Library, &mut Context<Library>),
) -> Stateful<Div> {
    super::button(id, title, false, cx, move |v, _, cx| invoke(v, cx))
        .h(px(24.))
        .px(px(6.))
        .text_size(px(11.5))
        .tooltip(move |_, cx| cx.new(|_| Hint(tr(id).to_owned())).into())
}

impl Library {
    pub(super) fn chart_jump(&mut self, ply: usize) {
        if let Some(e) = &mut self.entry
            && ply < e.nodes.len()
        {
            e.jump(ply);
            if self.review.matches(&e.nodes) {
                self.review.select(e.node());
            }
        }
    }
    fn graph_zoom(&mut self, delta: i8) {
        if let Some(e) = &mut self.entry {
            e.zoom = zoom(e.zoom, delta, e.nodes.len());
        }
    }
    fn export_plot(&self, png: bool, cx: &mut Context<Self>) {
        if let Some(plot) = Plot::library(self, preferences::theme(cx)) {
            let id = self.entry.as_ref().map(|e| e.row.id);
            prompt(plot, png, cx, move |v, key| {
                if v.entry.as_ref().map(|e| e.row.id) == id {
                    v.notice = None;
                    v.status = key.to_owned();
                }
            });
        }
    }
    pub(crate) fn chart(&self, cx: &mut Context<Self>) -> Div {
        let t = preferences::theme(cx);
        let Some(plot) = Plot::library(self, t) else {
            return div();
        };
        let info = plot
            .data
            .get(plot.cursor)
            .map_or_else(String::new, Datum::label);
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.))
            .h(px(28.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_family(MONO)
                    .text_size(px(11.5))
                    .child(info),
            )
            .child(control("review.zoom_out", "−", cx, |v, _| {
                v.graph_zoom(-1)
            }))
            .child(control("review.zoom_in", "+", cx, |v, _| v.graph_zoom(1)))
            .child(control("review.svg", "SVG", cx, |v, cx| {
                v.export_plot(false, cx)
            }))
            .child(control("review.png", "PNG", cx, |v, cx| {
                v.export_plot(true, cx)
            }));
        let plot = plot.view(78., true, cx, |v, i, _| v.chart_jump(i));
        div()
            .flex()
            .flex_col()
            .flex_shrink_0()
            .h(px(128.))
            .w_full()
            .child(header)
            .child(plot)
            .child(
                div()
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .text_color(rgb(t.subtle))
                    .text_size(px(10.5))
                    .child(tr("review.graph_key")),
            )
    }
}

fn prompt<T: 'static>(
    plot: Plot,
    png: bool,
    cx: &mut Context<T>,
    done: impl FnOnce(&mut T, &'static str) + 'static,
) {
    let name = if png { "GazChess.png" } else { "GazChess.svg" };
    let dialog = cx.prompt_for_new_path(preferences::store(cx).config_dir(), Some(name));
    cx.spawn(async move |view, cx| {
        let result = match dialog.await {
            Ok(Ok(Some(path))) => {
                cx.background_spawn(async move { plot.save(path, png) })
                    .await
            }
            Ok(Ok(None)) => return,
            _ => Err(()),
        };
        let _ = view.update(cx, |v, cx| {
            done(v, export_status(result));
            cx.notify();
        });
    })
    .detach();
}

fn export_status(result: Result<(), ()>) -> &'static str {
    if result.is_ok() {
        "review.graph_saved"
    } else {
        "review.graph_error"
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 400;
impl Plot {
    fn svg(&self) -> String {
        let t = self.t;
        let mut svg = format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="{WIDTH}" height="{HEIGHT}" viewBox="0 0 {WIDTH} {HEIGHT}" font-family="Segoe UI, DejaVu Sans, sans-serif" fill="#{:06x}">
<rect width="{WIDTH}" height="{HEIGHT}" fill="#{:06x}"/>
<text x="64" y="36" font-size="21">GazChess · {}</text>
<text x="1216" y="36" font-size="16" text-anchor="end">{}</text>
<path d="M64 64H1216M64 190H1216M64 316H1216" stroke="#{:06x}" fill="none"/>
<g font-size="15" text-anchor="end"><text x="47" y="69">+M</text><text x="47" y="195">0</text><text x="47" y="321">−M</text></g>
"##,
            t.text,
            t.editor,
            escape(tr("layout_editor.graph")),
            escape(tr("review.graph_key")),
            t.rule
        );
        let step = 1152. / self.data.len().max(1) as f32;
        let x = |i: usize| 64. + step * (i as f32 + 0.5);
        let tick = self.data.len().div_ceil(12).max(1);
        let mut line = String::new();
        let mut previous = false;
        for (i, d) in self.data.iter().enumerate() {
            if let Some(v) = d.value() {
                let op = if previous { 'L' } else { 'M' };
                let _ = write!(line, "{op}{:.2} {:.2}", x(i), 316. - v * 252.);
                previous = true;
            } else {
                previous = false;
            }
        }
        if !line.is_empty() {
            let _ = writeln!(
                svg,
                r##"<path d="{line}" fill="none" stroke="#{:06x}" stroke-width="2.5"/>"##,
                t.color(Role::Evaluation)
            );
        }
        for (i, d) in self.data.iter().enumerate() {
            let left = x(i);
            let _ = writeln!(
                svg,
                r#"<g data-ply="{i}" data-node="{}"><title>{}</title>"#,
                d.node,
                escape(&d.label())
            );
            if i == self.cursor {
                let _ = writeln!(
                    svg,
                    r##"<path d="M{left:.2} 52V336" stroke="#{:06x}" stroke-width="1.5"/>"##,
                    t.subtle
                );
            }
            if let Some(v) = d.value() {
                let y = 316. - v * 252.;
                if d.mate {
                    let _ = writeln!(
                        svg,
                        r##"<path d="M{left:.2} {y:.2}m0 -7l7 7-7 7-7-7Z" fill="#{:06x}"/>"##,
                        t.accent
                    );
                } else {
                    let _ = writeln!(
                        svg,
                        r#"<circle cx="{left:.2}" cy="{y:.2}" r="{}"/>"#,
                        if i == self.cursor { 5 } else { 3 }
                    );
                }
                if d.mistake {
                    let _ = writeln!(
                        svg,
                        r##"<path d="M{left:.2} 324l6 10h-12Z" fill="#{:06x}"/>"##,
                        t.warning
                    );
                }
            }
            if i.is_multiple_of(tick) {
                let _ = writeln!(
                    svg,
                    r#"<text x="{left:.2}" y="354" text-anchor="middle" font-size="14">{i}</text>"#
                );
            }
            svg.push_str("</g>\n");
        }
        if let Some(d) = self.data.get(self.cursor) {
            let _ = writeln!(
                svg,
                r#"<text x="64" y="383" font-size="17">{} / {} · {}</text>"#,
                self.cursor,
                self.data.len() - 1,
                escape(&d.label())
            );
        }
        svg.push_str("</svg>");
        svg
    }
    fn save(&self, mut path: PathBuf, png: bool) -> Result<(), ()> {
        #[cfg(windows)]
        {
            use std::path::{Component, Prefix};
            if !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
            {
                return Err(());
            }
        }
        let ext = if png { "png" } else { "svg" };
        if path.extension().is_none() {
            path.set_extension(ext);
        }
        if !path.is_absolute()
            || !path
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case(ext))
        {
            return Err(());
        }
        let svg = self.svg();
        let bytes = if png {
            let fonts = usvg::FontdbResolver::new(|| {
                let mut db = usvg::fontdb::Database::new();
                db.load_system_fonts();
                db.set_sans_serif_family(UI);
                db
            });
            let resolver = usvg::Resolvers {
                font: &fonts,
                ..Default::default()
            };
            let tree =
                usvg::Tree::from_str(&svg, &usvg::Options::default(), &resolver).map_err(|_| ())?;
            let mut image = tiny_skia::Pixmap::new(WIDTH, HEIGHT).ok_or(())?;
            resvg::render(&tree, tiny_skia::Transform::identity(), &mut image.as_mut());
            image.encode_png().map_err(|_| ())?
        } else {
            svg.into_bytes()
        };
        let mut file = tempfile::NamedTempFile::new_in(path.parent().ok_or(())?).map_err(|_| ())?;
        file.write_all(&bytes).map_err(|_| ())?;
        file.as_file().sync_all().map_err(|_| ())?;
        file.persist_noclobber(path).map_err(|_| ())?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Datum, HEIGHT, Plot, Theme, WIDTH, export_status, hit, viewport, zoom};

    #[test]
    fn export_results_keep_notice_keys_until_render() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let original = gazchess_i18n::language();
        let saved = export_status(Ok(())).to_owned();
        let failed = export_status(Err(())).to_owned();
        assert_eq!(saved, "review.graph_saved");
        assert_eq!(failed, "review.graph_error");
        let show = |key| gazchess_i18n::messages::notice(key, false).text;
        gazchess_i18n::set_language("en");
        let english = [show(&saved), show(&failed)];
        gazchess_i18n::set_language("ru");
        assert_ne!(english[0], show(&saved));
        assert_ne!(english[1], show(&failed));
        gazchess_i18n::set_language(original);
    }
    #[test]
    fn zoom_and_pointer_map_the_exact_ply_including_both_edges() {
        assert_eq!(viewport(93, 92, 0), 0..93);
        assert_eq!(viewport(8, 7, 1), 4..8);
        assert_eq!(viewport(8, 0, 1), 0..4);
        assert_eq!(viewport(8, 4, 10), 3..6);
        assert_eq!(zoom(2, 1, 8), 2);
        assert_eq!(zoom(10, -1, 8), 1);
        assert_eq!(zoom(0, 1, 2), 0);
        for dpi in [1., 1.25, 1.5, 2.] {
            assert_eq!(hit(&(4..8), 0., 340. * dpi), Some(4));
            assert_eq!(hit(&(4..8), 170. * dpi, 340. * dpi), Some(6));
            assert_eq!(hit(&(4..8), 340. * dpi, 340. * dpi), Some(7));
        }
        assert_eq!(hit(&(0..0), 0., 0.), None);
        assert_eq!(hit(&(4..8), -1., 340.), None);
    }
    #[test]
    fn export_keeps_the_entire_selected_path_and_real_gaps_in_both_formats() {
        let tmp = tempfile::tempdir().unwrap();
        let data = [
            (0, "", Some("0,00")),
            (4, "e4", None),
            (7, "e5", Some("−M3")),
            (10, "Nf3", Some("+1,25")),
        ]
        .into_iter()
        .map(|(node, name, score)| Datum {
            node,
            name: name.into(),
            score: score.map(str::to_owned),
            mate: node == 7,
            mistake: node == 7,
            category: (node == 7).then_some("review.blunder"),
        })
        .collect();
        let plot = Plot {
            data,
            cursor: 3,
            zoom: 8,
            t: Theme::new(false),
        };
        let base = tmp.path().join("graph");
        plot.save(base.clone(), false).unwrap();
        assert!(plot.save(base.clone(), false).is_err());
        assert!(plot.save(base.with_extension("pgn"), true).is_err());
        let svg = std::fs::read_to_string(base.with_extension("svg")).unwrap();
        let tree = roxmltree::Document::parse(&svg).unwrap();
        let groups = tree
            .descendants()
            .filter(|n| n.has_attribute("data-node"))
            .collect::<Vec<_>>();
        assert_eq!(
            groups
                .iter()
                .map(|g| g.attribute("data-node").unwrap())
                .collect::<Vec<_>>(),
            ["0", "4", "7", "10"]
        );
        assert_eq!(
            groups[1]
                .children()
                .filter(|n| n.has_tag_name("circle"))
                .count(),
            0
        );
        let line = tree
            .descendants()
            .find(|x| x.attribute("stroke-width") == Some("2.5"))
            .unwrap();
        assert_eq!(line.attribute("d").unwrap().matches('M').count(), 2);
        assert_eq!(
            groups[2]
                .children()
                .filter(|n| n.has_tag_name("path"))
                .count(),
            2
        );
        plot.save(base.clone(), true).unwrap();
        let png = image::open(base.with_extension("png")).unwrap();
        assert_eq!((png.width(), png.height()), (WIDTH, HEIGHT));
    }
}
