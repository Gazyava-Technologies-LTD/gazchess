//! Developer instruments exist only while this window is open. Do not retain
//! raw UCI lines, paths, pixels, moves or positions, even for the console.
use crate::{
    preferences,
    theme::{self, scaled as px},
    theme_store::ThemeStore,
};
use gazchess_engine::Analysis;
use gazchess_i18n::{preview, tr};
use gpui::{prelude::*, *};
use std::{
    collections::VecDeque,
    path::Path,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Metrics {
    bounds: bool,
    frames: VecDeque<Instant>,
    console: VecDeque<String>,
    memory: Option<u64>,
}
impl Global for Metrics {}
impl Metrics {
    fn sample(&mut self, now: Instant) {
        self.frames.push_back(now);
        while self
            .frames
            .front()
            .is_some_and(|t| now.duration_since(*t) > Duration::from_secs(1))
            || self.frames.len() > 500
        {
            self.frames.pop_front();
        }
    }
    fn rate(&self) -> Option<(f64, f64)> {
        let span = self
            .frames
            .back()?
            .duration_since(*self.frames.front()?)
            .as_secs_f64();
        if span <= 0. || self.frames.back()?.elapsed() > Duration::from_secs(1) {
            return None;
        }
        let fps = (self.frames.len() - 1) as f64 / span;
        Some((fps, 1000. / fps))
    }
    fn record(&mut self, a: &Analysis) {
        if self.console.len() == 80 {
            self.console.pop_front();
        }
        let suffix = if a.error.is_some() {
            " !"
        } else if a.done {
            " · bestmove"
        } else {
            ""
        };
        self.console.push_back(format!(
            "#{}  info depth {}  nodes {}  time {} ms{}",
            a.id,
            a.depth,
            a.nodes.unwrap_or_default(),
            a.elapsed_ms,
            suffix
        ));
    }
}
pub(crate) fn report(a: &Analysis, cx: &mut App) {
    if cx.has_global::<Metrics>() {
        cx.global_mut::<Metrics>().record(a);
    }
}
pub(crate) fn frame(w: &Window, cx: &mut App) {
    if cx.has_global::<Metrics>() {
        cx.global_mut::<Metrics>().sample(Instant::now());
        w.request_animation_frame();
    }
}
pub(crate) fn outline(d: Div, cx: &App) -> Div {
    if cx.try_global::<Metrics>().is_some_and(|m| m.bounds) {
        // No changes to the measured dimensions or mouse targets.
        d.relative().child(
            div()
                .absolute()
                .inset_0()
                .border_1()
                .border_color(rgb(preferences::theme(cx).accent)),
        )
    } else {
        d
    }
}
fn memory() -> Option<u64> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, get_current_pid};
    let pid = get_current_pid().ok()?;
    let mut system = System::new();
    system.refresh_processes_specifics(
        ProcessesToUpdate::Some(&[pid]),
        ProcessRefreshKind::new().with_memory(),
    );
    Some(system.process(pid)?.memory())
}

fn sample_memory(metrics: Option<&mut Metrics>, read: impl FnOnce() -> Option<u64>) -> bool {
    if let Some(metrics) = metrics {
        metrics.memory = read();
        true
    } else {
        false
    }
}
fn translations(path: &Path, lang: &str) -> Result<Option<preview::Draft>, ()> {
    use std::{
        fs::File,
        io::{ErrorKind, Read},
    };
    let file = match File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        _ => return Err(()),
    };
    if !file.metadata().is_ok_and(|m| m.is_file()) {
        return Err(());
    }
    let mut text = String::new();
    file.take(1024 * 1024 + 1)
        .read_to_string(&mut text)
        .map_err(|_| ())?;
    preview::parse(lang, &text).map(Some).map_err(|_| ())
}
struct Developer {
    focus: FocusHandle,
    polling: Option<Task<()>>,
    reload: Option<bool>,
    preview: Option<String>,
    copied: bool,
    busy: bool,
}
struct Opening;
impl Global for Opening {}
fn msg(key: &str) -> &'static str {
    tr(&format!("experience.{key}"))
}

fn window_title() -> String {
    format!("GazChess · {}", msg("dev"))
}

pub(crate) fn open(w: &Window, cx: &mut App) {
    if let Some(h) = cx.windows().iter().find_map(|h| h.downcast::<Developer>()) {
        let _ = h.update(cx, |_, w, _| w.activate_window());
        return;
    }
    if cx.has_global::<Opening>() {
        return;
    }
    cx.set_global(Opening);
    let display = w.display(cx).map(|d| d.id());
    let opts = WindowOptions {
        display_id: display,
        titlebar: Some(TitlebarOptions {
            title: Some(window_title().into()),
            ..Default::default()
        }),
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
            display,
            size(px(586.), px(464.)),
            cx,
        ))),
        ..Default::default()
    };
    let task = crate::privacy::open(cx, opts, |w, cx| {
        cx.new(|cx| {
            cx.set_global(Metrics::default());
            let focus = cx.focus_handle();
            focus.focus(w, cx);
            let mut language = gazchess_i18n::language();
            cx.observe_global_in::<preferences::Active>(w, move |_, w, cx| {
                let next = gazchess_i18n::language();
                if next != language {
                    language = next;
                    w.set_window_title(&window_title());
                    cx.notify();
                }
            })
            .detach();
            cx.on_release(|view: &mut Developer, cx| {
                view.polling = None;
                preview::clear();
                if cx.has_global::<Metrics>() {
                    cx.remove_global::<Metrics>();
                }
                cx.refresh_windows();
            })
            .detach();
            let polling = cx.spawn_in(w, async move |this, cx| {
                loop {
                    let sampled = this.update_in(cx, |_: &mut Developer, _, cx| {
                        // Keep the process query in the same foreground turn as the window check.
                        let metrics = cx
                            .has_global::<Metrics>()
                            .then(|| cx.global_mut::<Metrics>());
                        let sampled = sample_memory(metrics, memory);
                        if sampled {
                            cx.notify();
                        }
                        sampled
                    });
                    if !matches!(sampled, Ok(true)) {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                }
            });
            Developer {
                focus,
                polling: Some(polling),
                reload: None,
                preview: None,
                copied: false,
                busy: false,
            }
        })
    });
    cx.spawn(async move |cx| {
        let opened = task.await.is_ok();
        cx.update(|cx| {
            cx.remove_global::<Opening>();
            if opened {
                cx.refresh_windows();
            }
        });
    })
    .detach();
}

#[derive(Clone, Copy)]
enum Action {
    Bounds,
    Reload,
    Logs,
    Preview,
    Copy,
}
impl Developer {
    fn snapshot(&self, cx: &App) -> String {
        let rate = cx
            .global::<Metrics>()
            .rate()
            .map(|(fps, ms)| format!("{fps:.1} FPS   ·   {}  {ms:.2} ms", msg("frames")))
            .unwrap_or_else(|| "— FPS".into());
        let memory = cx
            .global::<Metrics>()
            .memory
            .map(|v| format!("{:.1} MiB", v as f64 / 1048576.))
            .unwrap_or_else(|| "—".into());
        let vision = crate::vision::metrics(cx).unwrap_or_else(|| "—".into());
        format!(
            "GazChess v{}  ·  {}  ·  {} {}\n{rate}   ·   {}  {memory}\nVision   {vision}",
            env!("CARGO_PKG_VERSION"),
            env!("GAZCHESS_COMMIT"),
            std::env::consts::OS,
            std::env::consts::ARCH,
            msg("memory")
        )
    }
    fn action(&mut self, action: Action, cx: &mut Context<Self>) {
        match action {
            Action::Bounds => {
                let metrics = cx.global_mut::<Metrics>();
                metrics.bounds = !metrics.bounds;
                cx.refresh_windows();
            }
            Action::Reload if !self.busy => {
                cx.global_mut::<ThemeStore>().refresh();
                let lang = gazchess_i18n::language();
                let path = preferences::store(cx)
                    .config_dir()
                    .join("locales")
                    .join(format!("{lang}.toml"));
                self.busy = true;
                let task = cx.background_spawn(async move { translations(&path, lang) });
                cx.spawn(async move |this, cx| {
                    let draft = task.await;
                    let _ = this.update(cx, |v, cx| {
                        v.busy = false;
                        v.reload = Some(match draft {
                            Ok(Some(d)) => d.apply(),
                            Ok(None) => {
                                preview::clear();
                                true
                            }
                            Err(()) => false,
                        });
                        cx.refresh_windows();
                        cx.notify();
                    });
                })
                .detach();
            }
            Action::Reload => return,
            Action::Logs => {
                let path = preferences::store(cx).paths().logs.clone();
                let open = cx.background_spawn(async move {
                    std::fs::create_dir_all(&path).ok().map(|_| path)
                });
                cx.spawn(async move |this, cx| {
                    if let Some(path) = open.await {
                        let _ = this.update(cx, |_, cx| cx.open_with_system(&path));
                    }
                })
                .detach();
            }
            Action::Preview => {
                self.copied = false;
                self.preview = if self.preview.is_none() {
                    Some(self.snapshot(cx))
                } else {
                    None
                };
            }
            Action::Copy => {
                if let Some(report) = &self.preview {
                    cx.write_to_clipboard(ClipboardItem::new_string(report.clone()));
                    self.copied = true;
                }
            }
        }
        cx.notify();
    }
    fn button(
        a: Action,
        name: &'static str,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = preferences::theme(cx);
        div()
            .flex()
            .items_center()
            .h(px(28.))
            .px(px(8.))
            .border_1()
            .border_color(rgb(if selected { t.accent } else { t.rule }))
            .bg(rgb(if selected { t.selected } else { t.panel }))
            .rounded(px(3.))
            .child(name)
            .id(a as usize)
            .cursor_pointer()
            .focusable()
            .tab_stop(true)
            .hover(move |d| d.bg(rgb(t.selected)))
            .focus_visible(move |s| s.border_color(rgb(t.accent)).border_2())
            .on_click(cx.listener(move |v, _, _, cx| v.action(a, cx)))
            .on_key_down(cx.listener(move |v, e: &KeyDownEvent, _, cx| {
                if matches!(e.keystroke.key.as_str(), "enter" | "space") {
                    cx.stop_propagation();
                    if !e.is_held {
                        v.action(a, cx);
                    }
                }
            }))
    }
}
impl Render for Developer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = preferences::theme(cx);
        let m = cx.global::<Metrics>();
        let bounds = m.bounds;
        let console = m
            .console
            .iter()
            .rev()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n");
        let row = || {
            div()
                .flex()
                .flex_wrap()
                .gap(px(7.))
                .items_center()
                .flex_shrink_0()
        };
        let data = || {
            div()
                .bg(rgb(t.panel))
                .font_family(theme::MONO)
                .text_size(px(12.))
                .p(px(9.))
                .flex_shrink_0()
        };
        div()
            .flex()
            .flex_col()
            .size_full()
            .p(px(14.))
            .gap(px(9.))
            .font_family(theme::UI)
            .text_color(rgb(t.text))
            .bg(rgb(t.editor))
            .text_size(px(13.))
            .line_height(px(19.))
            .track_focus(&self.focus)
            .id("dev")
            .overflow_y_scroll()
            .on_key_down(|e, w, cx| match e.keystroke.key.as_str() {
                "escape" => w.remove_window(),
                "tab" if e.keystroke.modifiers.shift => w.focus_prev(cx),
                "tab" => w.focus_next(cx),
                _ => {}
            })
            .child(data().child(self.snapshot(cx)))
            .child(
                row()
                    .child(Self::button(Action::Bounds, msg("bounds"), bounds, cx))
                    .child(Self::button(Action::Reload, msg("reload"), self.busy, cx))
                    .when_some(self.reload, |d, ok| {
                        d.child(if ok { "✓" } else { "⚠ TOML" })
                    }),
            )
            .child(
                row()
                    .child(Self::button(Action::Logs, msg("logs"), false, cx))
                    .child(Self::button(
                        Action::Preview,
                        tr("about.preview"),
                        self.preview.is_some(),
                        cx,
                    ))
                    .when(self.preview.is_some(), |d| {
                        d.child(Self::button(
                            Action::Copy,
                            tr(if self.copied {
                                "about.copied"
                            } else {
                                "about.copy"
                            }),
                            false,
                            cx,
                        ))
                    }),
            )
            .when_some(self.preview.clone(), |d, s| {
                d.child(data().text_color(rgb(t.accent)).child(s))
            })
            .child(div().text_color(rgb(t.subtle)).child(msg("console")))
            .child(data().min_h(px(65.)).child(if console.is_empty() {
                "—".to_string()
            } else {
                console
            }))
    }
}

pub(crate) async fn smoke(
    main: WindowHandle<crate::Workbench>,
    cx: &mut AsyncApp,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(5);
    let view = loop {
        if let Some(h) = cx.update(|cx| cx.windows().iter().find_map(|h| h.downcast::<Developer>()))
        {
            break h;
        }
        if Instant::now() > deadline {
            return Err("Developer did not open".into());
        }
        cx.background_executor()
            .timer(Duration::from_millis(40))
            .await;
    };
    view.update(cx, |v, _, cx| {
        v.action(Action::Bounds, cx);
        v.action(Action::Reload, cx);
    })
    .map_err(|e| e.to_string())?;
    cx.background_executor()
        .timer(Duration::from_millis(350))
        .await;
    loop {
        // Windows package smoke launches the widget hidden. Compositors
        // may suspend the renderer entirely for an invisible window.
        let visible = main
            .update(cx, |_, w, _| w.is_visible())
            .map_err(|e| e.to_string())?;
        let ok = view
            .update(cx, |v, w, cx| {
                let m = cx.global::<Metrics>();
                if !m.bounds
                    || (visible && m.frames.is_empty())
                    || v.reload != Some(true)
                    || m.memory.is_none()
                {
                    return false;
                }
                v.action(Action::Preview, cx);
                let safe = v
                    .preview
                    .as_ref()
                    .is_some_and(|s| s.contains("FPS") && !s.contains("bestmove"));
                w.remove_window();
                safe
            })
            .map_err(|e| e.to_string())?;
        if ok {
            return Ok(());
        }
        if Instant::now() > deadline {
            return Err(view.read_with(cx,|v,cx| {
                let m=cx.global::<Metrics>();
                format!("Developer timeout: visible={visible} bounds={} frames={} reload={:?} memory={:?}",m.bounds,m.frames.len(),v.reload,m.memory)
            }).map_err(|e|e.to_string())?);
        }
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_title_keeps_brand_and_translates_developer_label() {
        let _guard = crate::LOCALE_TEST.lock().unwrap();
        let original = gazchess_i18n::language();
        gazchess_i18n::set_language("en");
        let english = super::window_title();
        gazchess_i18n::set_language("ru");
        assert_eq!(
            super::window_title(),
            format!("GazChess · {}", gazchess_i18n::tr("experience.dev"))
        );
        assert_ne!(super::window_title(), english);
        gazchess_i18n::set_language(original);
    }
    use super::{Analysis, Duration, Instant, Metrics, sample_memory};

    #[test]
    fn memory_sampler_runs_only_while_metrics_are_installed() {
        let calls = std::cell::Cell::new(0);
        let read = || {
            calls.set(calls.get() + 1);
            Some(42)
        };
        assert!(!sample_memory(None, read));
        assert_eq!(calls.get(), 0);
        let mut metrics = Metrics::default();
        assert!(sample_memory(Some(&mut metrics), read));
        assert_eq!(metrics.memory, Some(42));
        drop(metrics);
        assert!(!sample_memory(None, read));
        assert_eq!(calls.get(), 1);
    }
    #[test]
    fn console_never_keeps_engine_text() {
        let a = Analysis {
            error: Some("sensitive".into()),
            score: "secret".into(),
            best: "e2e4".into(),
            depth: 12,
            ..Default::default()
        };
        let mut m = Metrics::default();
        for _ in 0..100 {
            m.record(&a);
        }
        assert_eq!(m.console.len(), 80);
        assert!(
            m.console
                .iter()
                .all(|s| s == "#0  info depth 12  nodes 0  time 0 ms !")
        );
    }
    #[test]
    fn rate_uses_intervals_not_frame_count() {
        let mut m = Metrics::default();
        let now = Instant::now();
        m.sample(now - Duration::from_millis(32));
        m.sample(now - Duration::from_millis(16));
        m.sample(now);
        assert_eq!(m.rate(), Some((62.5, 16.)));
    }
}
