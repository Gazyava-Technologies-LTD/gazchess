//! Local build information and an on-demand, all-or-nothing GitHub contributor list.
use crate::{
    preferences,
    theme::{MONO, Theme, scaled as px},
};
use gazchess_i18n::tr;
use gpui::{prelude::*, *};
use serde_json::Value;
use std::{
    env::{self, consts},
    io::Read,
    path::PathBuf,
    sync::{Arc, LazyLock, Mutex, Weak},
    time::{Duration, Instant},
};
use ureq::{
    Body,
    http::{HeaderMap, Response, Uri},
};

const REPO: &str = "https://github.com/Gazyava-Technologies-LTD/gazchess";
const FIRST_PAGE: &str = "https://api.github.com/repos/Gazyava-Technologies-LTD/gazchess/contributors?anon=1&per_page=100";
const CHANNEL: &str = env!("GAZCHESS_CHANNEL");
const VERSION: &str = concat!("GazChess v", env!("CARGO_PKG_VERSION"));
const COMPANY: &str = "Gazyava Technologies LTD";
// Winsock can leave a pending recv blocked after socket shutdown.
const READ_TIMEOUT: Duration = Duration::from_millis(1250);
pub(crate) const SIGNATURE: &str = "gazyava forever.";
pub(crate) static WORDMARK: LazyLock<Arc<RenderImage>> = LazyLock::new(|| {
    let mark = image::load_from_memory(include_bytes!(concat!(env!("OUT_DIR"), "/wordmark.png")))
        .expect("built-in wordmark")
        .into_rgba8();
    let (width, height) = mark.dimensions();
    crate::board::to_image(mark.into_raw(), width, height)
});

#[derive(Debug)]
enum Author {
    Account { login: String, profile: String },
    Anonymous(Option<String>),
}

impl Author {
    fn parse(value: Value) -> Option<Self> {
        let fields = value.as_object()?;
        if let Some(login) = value["login"].as_str() {
            if login.is_empty()
                || !login
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_[]".contains(&c))
            {
                return None;
            }
            let profile = value["html_url"]
                .as_str()
                .filter(|url| url.starts_with("https://github.com/"))
                .map(str::to_owned)
                .unwrap_or_else(|| format!("https://github.com/{login}"));
            return Some(Self::Account {
                login: login.into(),
                profile,
            });
        }
        if value["type"] != "Anonymous"
            && !fields.contains_key("name")
            && !fields.contains_key("email")
        {
            return None;
        }
        // Never keep the API's email field. Some authors also put it in their name.
        let name = value["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.contains('@') && !s.contains(char::is_control));
        Some(Self::Anonymous(name.map(str::to_owned)))
    }
}

// GitHub can switch from the repository slug to its numeric ID in the Link header.
// Only follow consecutive pages on the original HTTPS API, never a redirect or a loop.
fn next_page(headers: &HeaderMap, page: usize) -> Result<Option<String>, ()> {
    for header in headers.get_all("link") {
        for link in header.to_str().map_err(|_| ())?.split(',') {
            let mut fields = link.split(';').map(str::trim);
            let address = fields.next().ok_or(())?;
            if !fields.any(|f| matches!(f, "rel=\"next\"" | "rel=next")) {
                continue;
            }
            let url = address
                .strip_prefix('<')
                .and_then(|s| s.strip_suffix('>'))
                .ok_or(())?;
            let uri = url.parse::<Uri>().map_err(|_| ())?;
            if uri.scheme_str() != Some("https")
                || uri.authority().map(|a| a.as_str()) != Some("api.github.com")
                || !uri.path().ends_with("/contributors")
                || !uri
                    .query()
                    .ok_or(())?
                    .split('&')
                    .any(|p| p.strip_prefix("page=").and_then(|n| n.parse().ok()) == Some(page + 1))
            {
                return Err(());
            }
            return Ok(Some(url.to_owned()));
        }
    }
    Ok(None)
}

fn contributors(
    open: Weak<()>,
    mut get: impl FnMut(&str, Duration) -> Option<Response<Body>>,
) -> Option<Arc<[Author]>> {
    const LIMIT: usize = 2 * 1024 * 1024;
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut url = FIRST_PAGE.to_owned();
    let mut authors = Vec::new();
    for page in 1.. {
        if open.strong_count() == 0 {
            return None;
        }
        let timeout = deadline
            .checked_duration_since(Instant::now())?
            .min(Duration::from_secs(6));
        let mut response = get(&url, timeout)?;
        if response.status() != 200 || open.strong_count() == 0 {
            return None;
        }
        let mut body = Vec::new();
        let mut chunk = [0; 8192];
        let mut reader = response.body_mut().as_reader().take(LIMIT as u64 + 1);
        loop {
            if open.strong_count() == 0 {
                return None;
            }
            let count = reader.read(&mut chunk).ok()?;
            if count == 0 {
                break;
            }
            body.extend_from_slice(&chunk[..count]);
        }
        if body.len() > LIMIT || open.strong_count() == 0 {
            return None;
        }
        let entries: Vec<Value> = serde_json::from_slice(&body).ok()?;
        if entries.is_empty() {
            return None;
        }
        for entry in entries {
            authors.push(Author::parse(entry)?);
        }
        let Some(next) = next_page(response.headers(), page).ok()? else {
            return Some(authors.into());
        };
        url = next;
    }
    unreachable!()
}

fn github(open: Weak<()>, agent: &ureq::Agent) -> Option<Arc<[Author]>> {
    contributors(open, |url, timeout| {
        agent
            .get(url)
            .header(
                "User-Agent",
                concat!("GazChess/", env!("CARGO_PKG_VERSION")),
            )
            .header("Accept", "application/vnd.github+json")
            .config()
            .max_redirects(0)
            .timeout_global(Some(timeout))
            .timeout_per_read(Some(READ_TIMEOUT))
            .build()
            .call()
            .ok()
    })
}

struct ContributorRequest {
    open: Option<Arc<()>>,
    agent: ureq::Agent,
}

impl Drop for ContributorRequest {
    fn drop(&mut self) {
        drop(self.open.take());
        self.agent.clone().shutdown();
    }
}

fn try_github(open: &Weak<()>, agent: &ureq::Agent) -> Option<Option<Arc<[Author]>>> {
    static FETCH: Mutex<()> = Mutex::new(());
    let _active = FETCH.try_lock().ok()?;
    Some(github(open.clone(), agent))
}

#[derive(Default)]
struct Bundle {
    engine: bool,
    vision: bool,
    notices: Option<PathBuf>,
    stockfish_license: Option<PathBuf>,
}

impl Bundle {
    fn inspect() -> Self {
        let Ok(exe) = env::current_exe() else {
            return Self::default();
        };
        let engine = exe.with_file_name("engine");
        let licenses = exe.with_file_name("licenses");
        let stockfish_license = engine.join("Copying.txt");
        let stockfish = format!("stockfish{}", consts::EXE_SUFFIX);
        let ort = format!("{}onnxruntime{}", consts::DLL_PREFIX, consts::DLL_SUFFIX);
        let installed = |path: PathBuf, component: &str, name: &str| {
            path.is_file()
                || (cfg!(any(debug_assertions, test))
                    && PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                        .join("crates")
                        .join(component)
                        .join("runtime")
                        .join(name)
                        .is_file())
        };
        Self {
            engine: installed(engine.join(&stockfish), "engine", &stockfish),
            vision: installed(exe.with_file_name(&ort), "vision", &ort),
            notices: licenses.is_dir().then_some(licenses),
            stockfish_license: stockfish_license.is_file().then_some(stockfish_license),
        }
    }
}

// Only these public facts enter both the on-screen preview and the clipboard.
fn facts(bundle: Option<&Bundle>) -> [(&'static str, String); 5] {
    let status = |ok| match ok {
        None => "…",
        Some(true) => tr("about.installed"),
        Some(false) => tr("about.missing"),
    };
    let engine = match bundle.map(|b| b.engine) {
        Some(true) => "Stockfish 19".to_owned(),
        state => format!("Stockfish · {}", status(state)),
    };
    let os = if cfg!(windows) { "Windows" } else { "Linux" };
    [
        (
            tr("about.build"),
            concat!(env!("GAZCHESS_COMMIT"), " · ", env!("GAZCHESS_DATE")).into(),
        ),
        (tr("about.channel"), CHANNEL.into()),
        (tr("about.platform"), format!("{os} · {}", consts::ARCH)),
        (tr("about.engine"), engine),
        ("Vision", status(bundle.map(|b| b.vision)).into()),
    ]
}

fn diagnostics(bundle: Option<&Bundle>) -> String {
    let mut report = format!("{VERSION} · Rust + GPUI");
    for (label, value) in facts(bundle) {
        report.push_str(&format!("\n{label} · {value}"));
    }
    report
}

enum Contributors {
    Loading,
    Offline,
    Ready(Arc<[Author]>),
}

#[derive(Default)]
struct Crown {
    last: Option<Instant>,
    taps: u8,
    started: Option<Instant>,
}

impl Crown {
    fn tap(&mut self, now: Instant) {
        if self
            .last
            .is_none_or(|last| now.duration_since(last) > Duration::from_millis(650))
        {
            self.taps = 0;
        }
        self.last = Some(now);
        self.taps += 1;
        if self.taps == 3 {
            self.started = Some(now);
            self.taps = 0;
        }
    }

    fn frame(&mut self, now: Instant, enabled: bool) -> Option<f32> {
        if !enabled {
            *self = Self::default();
            return None;
        }
        let progress = now.duration_since(self.started?).as_secs_f32() / 0.68;
        if progress >= 1. {
            self.started = None;
            return None;
        }
        Some(progress)
    }
}

pub(crate) struct About {
    bundle: Option<Bundle>,
    authors: Contributors,
    preview: bool,
    copied: Option<String>,
    show_license: bool,
    crown: Crown,
    _request: ContributorRequest,
}

impl About {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let open = Arc::new(());
        let alive = Arc::downgrade(&open);
        let agent = ureq::agent();
        let worker_agent = agent.clone();
        let executor = cx.background_executor().clone();
        let local = cx.background_spawn(async { Bundle::inspect() });
        let remote = cx.background_spawn(async move {
            while alive.strong_count() != 0 {
                if let Some(result) = try_github(&alive, &worker_agent) {
                    return result;
                }
                executor.timer(Duration::from_millis(25)).await;
            }
            None
        });
        cx.spawn(async move |view, cx| {
            let bundle = local.await;
            if view
                .update(cx, |panel, cx| {
                    panel.bundle = Some(bundle);
                    cx.notify();
                })
                .is_err()
            {
                return;
            }
            let result = remote.await;
            let _ = view.update(cx, |panel, cx| {
                panel.authors = result.map_or(Contributors::Offline, Contributors::Ready);
                cx.notify();
            });
        })
        .detach();
        Self {
            bundle: None,
            authors: Contributors::Loading,
            preview: false,
            copied: None,
            show_license: false,
            crown: Crown::default(),
            _request: ContributorRequest {
                open: Some(open),
                agent,
            },
        }
    }

    fn crown(&mut self, w: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = preferences::theme(cx);
        let animate = preferences::current(cx).appearance.animations && !cx.reduce_motion();
        let progress = self.crown.frame(Instant::now(), animate);
        let mut face = div()
            .id("about-crown")
            .relative()
            .size(px(54.))
            .flex_shrink_0()
            .rounded(px(7.))
            .when(animate, |d| {
                d.cursor_pointer()
                    .focusable()
                    .tab_stop(true)
                    .focus_visible(move |s| s.border_1().border_color(rgb(t.accent)))
                    .on_click(cx.listener(|v, _, _, cx| {
                        v.crown.tap(Instant::now());
                        cx.notify();
                    }))
                    .on_key_down(cx.listener(|v, e: &KeyDownEvent, _, cx| {
                        if !e.is_held && matches!(e.keystroke.key.as_str(), "enter" | "space") {
                            v.crown.tap(Instant::now());
                            cx.stop_propagation();
                            cx.notify();
                        }
                    }))
            });
        let mut top = 11.;
        if let Some(p) = progress {
            w.request_animation_frame();
            // Two short, progressively lower hops. Keep the approved artwork intact.
            let (turn, height) = if p < 0.63 {
                (p / 0.63, 10.)
            } else {
                ((p - 0.63) / 0.37, 3.5)
            };
            top -= height * 4. * turn * (1. - turn);
            let alpha = (100. * (std::f32::consts::PI * p).sin()) as u8;
            for i in 0..8 {
                let angle = std::f32::consts::TAU * (i as f32 / 8. + p / 12.);
                let radius = 17. + p * 10.;
                let color = if i % 2 == 0 { t.accent } else { t.text };
                face = face.child(
                    div()
                        .absolute()
                        .left(px(25.5 + angle.cos() * radius))
                        .top(px(25.5 + angle.sin() * radius))
                        .size(px(3.))
                        .rounded(px(1.))
                        .bg(crate::theme::background(color, alpha)),
                );
            }
        }
        face.child(
            div()
                .absolute()
                .left(px(11.))
                .top(px(top))
                .child(crate::ui::crown(32., w.scale_factor())),
        )
    }
}

fn row() -> Div {
    div().flex().flex_row().items_center().flex_shrink_0()
}

fn column() -> Div {
    div().flex().flex_col().flex_shrink_0().w_full()
}

fn button(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    t: Theme,
    activate: impl Fn(&mut App) + Clone + 'static,
) -> Stateful<Div> {
    let click = activate.clone();
    row()
        .id(id)
        .h(px(28.))
        .px(px(6.))
        .rounded(px(3.))
        .text_color(rgb(t.accent))
        .cursor_pointer()
        .focusable()
        .tab_stop(true)
        .hover(move |s| s.bg(rgb(t.selected)).text_color(rgb(t.text)))
        .active(move |s| s.bg(rgb(t.editor)))
        .focus_visible(move |s| s.border_2().border_color(rgb(t.accent)))
        .on_click(move |_, _, cx| click(cx))
        .on_key_down(move |e, _, cx| {
            if !e.is_held && matches!(e.keystroke.key.as_str(), "enter" | "space") {
                cx.stop_propagation();
                activate(cx);
            }
        })
        .child(div().truncate().child(title.into()))
}

fn author_list(authors: &Contributors, t: Theme) -> Div {
    let title = tr("about.contributors");
    let Contributors::Ready(list) = authors else {
        let note = if matches!(authors, Contributors::Loading) {
            tr("about.loading")
        } else {
            COMPANY
        };
        return row().h(px(28.)).child(format!("{title} · {note}"));
    };
    let list = list.clone();
    let height = list.len().min(4) as f32 * 28.;
    column().child(format!("{title} · {}", list.len())).child(
        uniform_list("authors", list.len(), move |range, _, _| {
            range
                .map(|i| match &list[i] {
                    Author::Account { login, profile } => {
                        let url = profile.clone();
                        button(("author", i), login.clone(), t, move |cx| cx.open_url(&url))
                            .into_any_element()
                    }
                    Author::Anonymous(name) => {
                        row()
                            .h(px(28.))
                            .px(px(6.))
                            .child(div().truncate().child(
                                name.clone().unwrap_or_else(|| tr("about.anonymous").into()),
                            ))
                            .into_any_element()
                    }
                })
                .collect()
        })
        .h(px(height))
        .w_full(),
    )
}

// The extensionless LICENSE in a portable install may have no system file handler.
fn license_text(t: Theme) -> Stateful<Div> {
    div()
        .id("agpl-text")
        .h(px(150.))
        .flex_shrink_0()
        .overflow_y_scroll()
        .bg(rgb(t.editor))
        .rounded(px(3.))
        .p(px(8.))
        .font_family(MONO)
        .text_size(px(11.))
        .line_height(px(15.))
        .child(include_str!("../../LICENSE"))
}

impl Render for About {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = preferences::theme(cx);
        let crown = self.crown(w, cx);
        let bundle = self.bundle.as_ref();
        let header = row()
            .gap(px(16.))
            .pb(px(8.))
            .border_b_1()
            .border_color(rgb(t.rule))
            .child(
                img(WORDMARK.clone())
                    .w(px(126.))
                    .h(px(54.))
                    .object_fit(ObjectFit::Contain),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .text_size(px(15.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(VERSION),
                    )
                    .child(div().text_color(rgb(t.subtle)).child("Rust + GPUI")),
            )
            .child(div().flex_1())
            .child(crown);
        let info = column().children(facts(bundle).into_iter().map(|(label, value)| {
            row()
                .h(px(21.))
                .child(div().w(px(124.)).text_color(rgb(t.subtle)).child(label))
                .child(value)
        }));
        let notices = bundle.and_then(|b| b.notices.clone());
        let stockfish = bundle.and_then(|b| b.stockfish_license.clone());
        let license_panel = cx.weak_entity();
        let panel = cx.weak_entity();
        let links = row().flex_wrap().gap_x(px(4.))
            .children([
                ("github", "GitHub", ""),
                ("report", tr("about.report"), "/issues/new"),
            ].into_iter().map(|(id, title, path)| {
                button(id, title, t, move |cx| cx.open_url(&format!("{REPO}{path}")))
            }))
            .child(button("changelog", tr("about.changelog"), t, |cx| {
                crate::guide::request(crate::guide::Page::Changes,cx);
            }))
            .child(button("updates", tr("about.updates"), t, |cx| {
                crate::updates::check(cx);
                cx.defer(|cx|{
                    if let Some(h)=cx.windows().iter().find_map(|h|h.downcast::<crate::settings::Settings>()){
                        let _=h.update(cx,|v,w,cx| {
                            v.go_to(("updates",gazchess_settings::Task::Manual,false),cx);
                            w.activate_window();
                            cx.notify();
                        });
                    }
                });
            }))
            .child(button("licenses", tr("about.licenses"), t, move |cx| {
                if let Some(path) = &notices {
                    cx.open_with_system(path);
                } else {
                    cx.open_url(&format!("{REPO}/network/dependencies"));
                }
            }))
            .child(button("agpl", env!("CARGO_PKG_LICENSE"), t, move |cx| {
                let _ = license_panel.update(cx, |panel, cx| {
                    panel.show_license = !panel.show_license;
                    cx.notify();
                });
            }))
            .child(button("stockfish-license", "Stockfish · GPL-3.0", t, move |cx| {
                if let Some(path) = &stockfish {
                    cx.open_with_system(path);
                } else {
                    cx.open_url("https://github.com/official-stockfish/Stockfish/blob/master/Copying.txt");
                }
            }))
            .child(button("preview", tr(if self.preview { "about.hide" } else { "about.preview" }), t, move |cx| {
                let _ = panel.update(cx, |panel, cx| {
                    panel.preview = !panel.preview;
                    panel.copied = None;
                    cx.notify();
                });
            }));

        column()
            .gap(px(8.))
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(rgb(t.text))
            .child(header)
            .child(info)
            .child(links)
            .when(self.show_license, |view| view.child(license_text(t)))
            .when(self.preview, |view| {
                let panel = cx.weak_entity();
                let report = diagnostics(bundle);
                let copy_label = tr(if self.copied.as_ref() == Some(&report) {
                    "about.copied"
                } else {
                    "about.copy"
                });
                view.child(
                    column()
                        .bg(rgb(t.editor))
                        .rounded(px(3.))
                        .p(px(8.))
                        .child(
                            div()
                                .font_family(MONO)
                                .text_size(px(12.))
                                .child(report.clone()),
                        )
                        .child(button("copy", copy_label, t, move |cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(report.clone()));
                            let _ = panel.update(cx, |panel, cx| {
                                panel.copied = Some(report.clone());
                                cx.notify();
                            });
                        })),
                )
            })
            .child(author_list(&self.authors, t))
            .children(capture_warning(cx, t))
            .child(
                column()
                    .border_t_1()
                    .border_color(rgb(t.rule))
                    .pt(px(4.))
                    .text_color(rgb(t.subtle))
                    .child(row().h(px(28.)).child(format!(
                        "© {} {COMPANY} · {}",
                        env!("GAZCHESS_YEAR"),
                        env!("CARGO_PKG_LICENSE")
                    )))
                    .child(div().font_family(MONO).text_size(px(11.5)).child(SIGNATURE)),
            )
    }
}

fn capture_warning(_cx: &App, _t: Theme) -> Option<Div> {
    #[cfg(windows)]
    if crate::privacy::capture_failed(_cx) {
        return Some(
            div()
                .text_color(rgb(_t.text))
                .child(tr("settings.capture_failed")),
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use super::{
        Author, Bundle, ContributorRequest, FIRST_PAGE, READ_TIMEOUT, VERSION, contributors,
        diagnostics,
    };
    use gazchess_i18n::tr;
    use serde_json::{Value, json};
    use std::{path::PathBuf, sync::Arc, time::Duration};
    use ureq::{Body, http::Response};

    #[test]
    fn crown_needs_three_quick_taps_and_stops_when_animations_are_disabled() {
        let mut c = super::Crown::default();
        let now = std::time::Instant::now();
        c.tap(now);
        let later = now + Duration::from_secs(2);
        c.tap(later);
        c.tap(later);
        assert_eq!(c.frame(later, true), None);
        c.tap(later);
        assert_eq!(c.frame(later, true), Some(0.));
        assert!(c.frame(later + Duration::from_millis(340), true).is_some());
        assert_eq!(c.frame(later + Duration::from_secs(1), true), None);
        for _ in 0..3 {
            c.tap(later);
        }
        assert_eq!(c.frame(later, false), None);
        assert_eq!(c.frame(later, true), None);
    }

    fn response(status: u16, data: Value, link: &str) -> Response<Body> {
        let mut builder = Response::builder().status(status);
        if !link.is_empty() {
            builder = builder.header("Link", link);
        }
        builder
            .body(Body::builder().data(data.to_string()))
            .unwrap()
    }

    fn page(number: usize) -> String {
        format!(
            "https://api.github.com/repositories/123/contributors?anon=1&per_page=100&page={number}"
        )
    }

    #[test]
    fn follows_github_order_across_100_100_and_one_entries() {
        let open = Arc::new(());
        let mut calls = vec![];
        let authors = contributors(Arc::downgrade(&open), |url, timeout| {
            calls.push(url.to_owned());
            assert!(timeout <= Duration::from_secs(6));
            let number = calls.len();
            if number == 3 {
                return Some(response(
                    200,
                    json!([{"name":"Иван","email":"private@example.org"}]),
                    "<prev>; rel=\"prev\"",
                ));
            }
            assert!(number <= 2);
            let link = format!(
                "<{}>; rel=\"last\", <{}>; rel=\"next\"",
                page(3),
                page(number + 1)
            );
            let users = (0..100)
                .map(|i| json!({"login":format!("u{}", (number-1)*100+i)}))
                .collect();
            Some(response(200, Value::Array(users), &link))
        })
        .unwrap();
        assert_eq!(calls, [FIRST_PAGE.to_owned(), page(2), page(3)]);
        assert_eq!(authors.len(), 201);
        for (i, author) in authors[..200].iter().enumerate() {
            let Author::Account { login, profile } = author else {
                panic!("missing account")
            };
            assert_eq!(login, &format!("u{i}"));
            assert_eq!(profile, &format!("https://github.com/u{i}"));
        }
        assert!(matches!(&authors[200], Author::Anonymous(Some(name)) if name == "Иван"));
        assert!(!format!("{authors:?}").contains('@'));
    }

    #[test]
    fn anonymous_authors_never_expose_emails_and_bots_link_to_github() {
        for value in [
            json!({"type":"Anonymous","email":"abc@example.org"}),
            json!({"name":"A <abc@example.org>"}),
            json!({"type":"Anonymous","name":" "}),
        ] {
            assert!(matches!(
                Author::parse(value),
                Some(Author::Anonymous(None))
            ));
        }
        let bot = Author::parse(json!({"login":"ci[bot]","html_url":"https://github.com/apps/ci"}));
        assert!(
            matches!(bot, Some(Author::Account { profile, .. }) if profile == "https://github.com/apps/ci")
        );
    }

    #[test]
    fn no_partial_results_on_timeout_rate_limit_or_bad_second_page() {
        let open = Arc::new(());
        assert!(contributors(Arc::downgrade(&open), |_, _| None).is_none());
        for mut failure in [
            None,
            Some(response(403, json!({}), "")),
            Some(response(429, json!({}), "")),
            Some(response(500, json!({}), "")),
            Some(response(200, json!([]), "")),
            Some(response(200, json!([{}]), "")),
            Some(response(200, json!({"message":"unexpected"}), "")),
        ] {
            let result = contributors(Arc::downgrade(&open), |url, _| {
                if url == FIRST_PAGE {
                    Some(response(
                        200,
                        json!([{"login":"first"}]),
                        &format!("<{}>; rel=\"next\"", page(2)),
                    ))
                } else {
                    failure.take()
                }
            });
            assert!(result.is_none());
        }
    }

    #[test]
    fn rejects_repeated_pages_and_external_links_before_following() {
        let open = Arc::new(());
        for invalid in [
            page(1),
            page(2).replace("api.github.com", "api.github.com.example.org"),
        ] {
            let mut calls = 0;
            let result = contributors(Arc::downgrade(&open), |_, _| {
                calls += 1;
                assert_eq!(calls, 1);
                Some(response(
                    200,
                    json!([{"login":"user"}]),
                    &format!("<{invalid}>; rel=\"next\""),
                ))
            });
            assert!(result.is_none());
        }
    }

    #[test]
    fn close_during_request_stops_pagination_and_reopening_starts_fresh() {
        let mut first = Some(Arc::new(()));
        let old = Arc::downgrade(first.as_ref().unwrap());
        let second = Arc::new(());
        let result = contributors(old, |url, _| {
            assert_eq!(url, FIRST_PAGE);
            first.take();
            Some(response(
                200,
                json!([{"login":"old"}]),
                &format!("<{}>; rel=\"next\"", page(2)),
            ))
        });
        assert!(result.is_none());
        let current = contributors(Arc::downgrade(&second), |url, _| {
            assert_eq!(url, FIRST_PAGE);
            Some(response(200, json!([{"login":"new"}]), ""))
        })
        .unwrap();
        assert!(matches!(&current[..], [Author::Account {login, ..}] if login == "new"));
    }

    #[test]
    fn closing_about_interrupts_an_active_body_read() {
        use std::{
            io::Read,
            sync::{Mutex, mpsc},
            thread,
        };

        struct StalledBody {
            chunk: usize,
            reading: mpsc::Sender<()>,
            resume: Mutex<mpsc::Receiver<()>>,
        }

        impl Read for StalledBody {
            fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
                self.chunk += 1;
                match self.chunk {
                    1 => (&b"["[..]).read(buf),
                    2 => {
                        self.reading.send(()).unwrap();
                        self.resume
                            .get_mut()
                            .unwrap()
                            .recv_timeout(Duration::from_secs(8))
                            .unwrap();
                        (&br#"{"login":"alice"}]"#[..]).read(buf)
                    }
                    _ => panic!("read continued after About closed"),
                }
            }
        }

        let open = Arc::new(());
        let weak = Arc::downgrade(&open);
        let (reading, started) = mpsc::channel();
        let (resume, paused) = mpsc::channel();
        let (finish, done) = mpsc::channel();
        let worker = thread::spawn(move || {
            let mut response = Some(Response::new(Body::builder().reader(StalledBody {
                chunk: 0,
                reading,
                resume: Mutex::new(paused),
            })));
            let result = contributors(weak, |_, _| response.take());
            finish.send(result.is_none()).unwrap();
        });
        started.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(done.recv_timeout(Duration::from_millis(100)).is_err());
        drop(open);
        resume.send(()).unwrap();
        assert!(done.recv_timeout(Duration::from_secs(2)).unwrap());
        worker.join().unwrap();
    }

    #[test]
    fn stalled_contributor_socket_has_a_read_deadline() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
            sync::mpsc,
            thread,
        };

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (release, stalled) = mpsc::channel();
        let (sent, received) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut reader = BufReader::new(&socket);
            let mut line = String::new();
            loop {
                line.clear();
                if reader.read_line(&mut line).unwrap() == 0 || line == "\r\n" {
                    break;
                }
            }
            socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n[")
                .unwrap();
            sent.send(()).unwrap();
            let _ = stalled.recv_timeout(Duration::from_secs(8));
        });
        let open = Arc::new(());
        let weak = Arc::downgrade(&open);
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().proxy(None).build());
        let client = agent.clone();
        let request = ContributorRequest {
            open: Some(open),
            agent,
        };
        let (finish, done) = mpsc::channel();
        let worker = thread::spawn(move || {
            let result = contributors(weak, |_, timeout| {
                client
                    .get(&url)
                    .config()
                    .timeout_global(Some(timeout))
                    .timeout_per_read(Some(READ_TIMEOUT))
                    .build()
                    .call()
                    .ok()
            });
            finish.send(result.is_none()).unwrap();
        });
        received.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(done.recv_timeout(Duration::from_millis(100)).is_err());
        drop(request);
        let cancelled = done.recv_timeout(Duration::from_secs(2));
        let _ = release.send(());
        worker.join().unwrap();
        server.join().unwrap();
        assert!(cancelled.unwrap());
    }

    #[test]
    fn report_only_contains_build_and_component_facts() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let bundle = Bundle {
            engine: true,
            vision: false,
            notices: Some(PathBuf::from("private/path")),
            ..Default::default()
        };
        let report = diagnostics(Some(&bundle));
        assert!(report.contains(VERSION));
        assert!(report.contains(env!("GAZCHESS_DATE")));
        assert!(report.contains("Stockfish 19"));
        assert!(report.contains(tr("about.missing")));
        assert!(!report.contains("private"));
    }
}
