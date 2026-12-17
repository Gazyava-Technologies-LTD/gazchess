//! A deterministic benchmark. Fixtures are rendered from public board styles
//! on a worker; no capture stream or user position is involved.
use crate::{
    board::Board,
    pieces::Set,
    power,
    preferences::{self, current, store, theme},
    settings::{Settings, catalog::choice},
    theme::{Theme, scaled as px},
};
use gazchess_game::Game;
use gazchess_i18n::tr;
use gazchess_palette::{BUILTINS, builtin};
use gazchess_vision::{Recognizer, crop, locate};
use gpui::{prelude::*, *};
use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::Instant,
};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

const SUITE: &str = "vision-board-v1";
const VARIANTS: usize = 5;
const TOTAL: usize = BUILTINS.len() * VARIANTS;
const SETS: [&str; 6] = ["classic", "staunton", "minimal", "pixel", "outline", "mono"];

struct Fixture {
    pixels: Vec<u8>,
    width: usize,
    height: usize,
    expected: Option<([char; 64], bool)>,
    covered: bool,
}

fn fixture(index: usize) -> Fixture {
    let (theme_id, variant) = (index / VARIANTS, index % VARIANTS);
    let name = BUILTINS[theme_id];
    let theme = Theme::from_palette(builtin(name).unwrap(), name == "carbon");
    let side = [544, 680, 408, 544, 544][variant];
    let (left, top) = (32 + theme_id * 4, 24 + variant * 6);
    let (width, height) = (side + 120, side + 76);
    let mut pixels = vec![0; width * height * 4];
    // Negative examples resemble application panels with separators.
    for (y, row) in pixels.chunks_exact_mut(width * 4).enumerate() {
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let c = if variant == 4 && (y % 36 < 2 || x < 108) {
                theme.rule
            } else {
                theme.editor
            };
            pixel.copy_from_slice(&[(c >> 16) as u8, (c >> 8) as u8, c as u8, 255]);
        }
    }
    let covered = variant == 3;
    let expected = if variant == 4 {
        None
    } else {
        let flipped = matches!(variant, 1 | 3);
        let mut game = Game::default();
        for &(from, to) in [(52, 36), (12, 28), (62, 45), (1, 18), (61, 34), (6, 21)]
            .iter()
            .take(2 * variant)
        {
            assert!(game.play(from, to));
        }
        let mut board = Board::new(&game, None, "", theme, flipped, side as u32);
        board.set = Set::builtin(SETS[(theme_id + variant) % SETS.len()]).unwrap();
        let image = board.render();
        let bgra = image.as_bytes(0).expect("rendered board");
        for (y, row) in bgra.chunks_exact(side * 4).enumerate() {
            let offset = ((top + y) * width + left) * 4;
            let target = &mut pixels[offset..offset + side * 4];
            target.copy_from_slice(row);
            for p in target.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
            }
            if covered && (side / 4..side / 2).contains(&y) {
                for p in target[side..side * 2].as_chunks_mut::<4>().0 {
                    p.copy_from_slice(&[50, 52, 55, 255]);
                }
            }
        }
        let mut pieces = game.pieces();
        if flipped {
            pieces.reverse();
        }
        Some((pieces, flipped))
    };
    Fixture {
        pixels,
        width,
        height,
        expected,
        covered,
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct Report {
    suite: String,
    #[serde(default)]
    mode: String,
    version: String,
    date: String,
    unix_ms: i64,
    threshold: u8,
    interval_ms: u16,
    frames: u32,
    boards: u32,
    covered: u32,
    missed: u32,
    false_positives: u32,
    correct_cells: u32,
    exact: u32,
    reads: u32,
    search_ms: f64,
    read_ms: f64,
    cpu: Option<f32>,
    peak: Option<u64>,
    suggested_ms: u16,
}

impl Report {
    fn score(&mut self, fixture: &Fixture, found: bool, actual: Option<([char; 64], bool)>) {
        self.frames += 1;
        let Some((expected, flipped)) = fixture.expected else {
            self.false_positives += u32::from(found);
            return;
        };
        self.boards += 1;
        self.covered += u32::from(fixture.covered);
        if let Some((pieces, orientation)) = actual {
            self.correct_cells += expected
                .iter()
                .zip(pieces)
                .filter(|(a, b)| **a == *b)
                .count() as u32;
            self.exact += u32::from(pieces == expected && orientation == flipped);
        } else {
            self.missed += 1;
        }
    }

    fn load_profile(&self) -> &'static str {
        match self.suggested_ms {
            0..=80 => "performance",
            81..=180 => "balanced",
            _ => "eco",
        }
    }
}

fn sample(system: &mut System, pid: Pid, cpu: bool) -> (Option<u64>, Option<f32>) {
    let refresh = ProcessRefreshKind::new().with_memory();
    let refresh = if cpu { refresh.with_cpu() } else { refresh };
    if system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), refresh) == 0 {
        return (None, None);
    }
    let process = system.process(pid);
    (
        process.map(|p| p.memory()).filter(|&b| b > 0),
        process
            .map(|p| p.cpu_usage())
            .filter(|v| v.is_finite() && *v >= 0.),
    )
}

fn run(
    threshold: u8,
    interval_ms: u16,
    stop: &AtomicBool,
    progress: impl Fn(usize),
) -> Result<Report, String> {
    let check = || {
        if stop.load(Ordering::Acquire) {
            Err("cancel".to_owned())
        } else {
            Ok(())
        }
    };
    check()?;
    let now = time::OffsetDateTime::now_utc();
    let mut report = Report {
        suite: SUITE.into(),
        mode: "rendered".into(),
        version: gazchess_components::vision::PACKAGE.version.into(),
        date: format!(
            "{} {:02}:{:02}:{:02} UTC",
            now.date(),
            now.hour(),
            now.minute(),
            now.second()
        ),
        unix_ms: (now.unix_timestamp_nanos() / 1_000_000) as i64,
        threshold,
        interval_ms,
        ..Default::default()
    };
    let mut system = System::new();
    let pid = Pid::from_u32(std::process::id());
    let mut reader = Recognizer::new()?;
    reader.set_reference(Game::default().pieces());
    let mut times = Vec::with_capacity(TOTAL);
    let started = Instant::now();
    report.peak = sample(&mut system, pid, true).0;
    for i in 0..TOTAL {
        check()?;
        let case = fixture(i);
        reader.configure(threshold, None);
        check()?;
        let search = Instant::now();
        let bounds = locate(&case.pixels, case.width, case.height).ok();
        report.search_ms += search.elapsed().as_secs_f64() * 1000.;
        let actual = if let Some(area) = bounds {
            check()?;
            let read = Instant::now();
            let position = crop(&case.pixels, case.width, case.height, area)
                .and_then(|pixels| reader.read(&pixels, area.2).ok());
            report.read_ms += read.elapsed().as_secs_f64() * 1000.;
            report.reads += 1;
            position.map(|r| (r.pieces, r.flipped))
        } else {
            None
        };
        times.push(search.elapsed().as_secs_f64() * 1000.);
        report.score(&case, bounds.is_some(), actual);
        report.peak = report.peak.max(sample(&mut system, pid, false).0);
        progress(i + 1);
    }
    check()?;
    let (peak, cpu) = sample(&mut system, pid, true);
    report.peak = report.peak.max(peak);
    if started.elapsed() >= sysinfo::MINIMUM_CPU_UPDATE_INTERVAL {
        report.cpu = cpu;
    }
    // Leave room for both the UI and the engine. A slow outlier should not
    // dictate the polling frequency, so use twice the 90th percentile.
    times.sort_by(f64::total_cmp);
    report.suggested_ms = (times[(times.len() * 9).div_ceil(10) - 1] * 2.)
        .ceil()
        .clamp(40., 2000.) as u16;
    Ok(report)
}

fn save(root: &Path, report: &Report, stop: &AtomicBool) -> io::Result<()> {
    fs::create_dir_all(root)?;
    let mut file = tempfile::Builder::new()
        .prefix("pending-")
        .tempfile_in(root)?;
    serde_json::to_writer_pretty(file.as_file_mut(), report)?;
    file.as_file().sync_all()?;
    for n in 0..1000 {
        if stop.load(Ordering::Acquire) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        let path = root.join(format!("vision-{}-{n}.json", report.unix_ms));
        match file.persist_noclobber(path) {
            Ok(_) => return Ok(()),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => file = error.file,
            Err(error) => return Err(error.error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

fn history(root: &Path) -> Vec<Report> {
    let Ok(items) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut reports = items
        .flatten()
        .filter_map(|entry| {
            let p = entry.path();
            if !entry.file_type().ok()?.is_file()
                || p.extension()? != "json"
                || !entry.file_name().to_str()?.starts_with("vision-")
                || entry.metadata().ok()?.len() > 32 * 1024
            {
                return None;
            }
            let r: Report = serde_json::from_slice(&fs::read(p).ok()?).ok()?;
            (r.frames > 0
                && r.frames <= 100_000
                && r.boards <= r.frames
                && r.exact <= r.boards
                && r.correct_cells <= r.boards * 64
                && r.missed <= r.boards
                && r.false_positives <= r.frames - r.boards
                && (40..=2000).contains(&r.suggested_ms))
            .then_some(r)
        })
        .collect::<Vec<_>>();
    reports.sort_by_key(|r| std::cmp::Reverse(r.unix_ms));
    reports.truncate(100);
    reports
}

enum Event {
    Progress(usize),
    Done(Result<Report, String>),
}

struct Job {
    events: mpsc::Receiver<Event>,
    stop: Arc<AtomicBool>,
    progress: usize,
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

#[derive(Default)]
struct State {
    root: PathBuf,
    history: Vec<Report>,
    selected: usize,
    job: Option<Job>,
    status: Option<&'static str>,
    error: Option<String>,
}
impl Global for State {}

pub(crate) fn install(cx: &mut App) {
    let root = store(cx).paths().data.join("benchmarks").join("vision");
    cx.set_global(State {
        root: root.clone(),
        ..Default::default()
    });
    let records = cx.background_spawn(async move { history(&root) });
    cx.spawn(async move |cx| {
        let records = records.await;
        cx.update(|cx| {
            let state = cx.global_mut::<State>();
            state.history.extend(records);
            state.history.sort_by_key(|r| std::cmp::Reverse(r.unix_ms));
            state.history.truncate(100);
            cx.refresh_windows();
        });
    })
    .detach();
}

pub(crate) fn busy(cx: &App) -> bool {
    cx.try_global::<State>().is_some_and(|s| s.job.is_some())
}

pub(crate) fn cancel(cx: &mut App) {
    if let Some(job) = cx.global::<State>().job.as_ref() {
        job.stop.store(true, Ordering::Release);
        cx.refresh_windows();
    }
}

fn start(cx: &mut App) {
    if busy(cx) {
        return;
    }
    let current = current(cx);
    let threshold = current.capture.threshold;
    let interval_ms = current.capture.interval_ms;
    let blocked =
        if crate::vision::busy(cx) || crate::recording::busy(cx) || power::hub(cx).series.is_some()
        {
            Some("busy")
        } else if !crate::vision_package::available(cx) {
            Some("missing")
        } else {
            None
        };
    let state = cx.global_mut::<State>();
    state.status = blocked;
    state.error = None;
    if blocked.is_some() {
        cx.refresh_windows();
        return;
    }
    let root = state.root.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, events) = mpsc::channel();
    state.job = Some(Job {
        events,
        stop: stop.clone(),
        progress: 0,
    });
    cx.background_spawn(async move {
        let result = run(threshold, interval_ms, &stop, |n| {
            let _ = tx.send(Event::Progress(n));
        })
        .and_then(|report| {
            save(&root, &report, &stop)
                .map(|_| report)
                .map_err(|why| why.to_string())
        });
        let _ = tx.send(Event::Done(result));
    })
    .detach();
    cx.refresh_windows();
}

pub(crate) fn poll(cx: &mut App) {
    if !busy(cx) {
        return;
    }
    let state = cx.global_mut::<State>();
    let job = state.job.as_mut().unwrap();
    let mut changed = false;
    loop {
        match job.events.try_recv() {
            Ok(Event::Progress(n)) => {
                job.progress = n;
                changed = true;
            }
            Err(mpsc::TryRecvError::Empty) => break,
            result => {
                let cancelled = job.stop.load(Ordering::Acquire);
                state.job = None;
                match result {
                    Ok(Event::Done(Ok(report))) => {
                        state.history.insert(0, report);
                        state.history.truncate(100);
                        state.selected = 0;
                        state.status = Some("done");
                    }
                    _ if cancelled => state.status = None,
                    Ok(Event::Done(Err(why))) => {
                        state.status = Some("failed");
                        state.error = Some(why);
                    }
                    _ => state.status = Some("failed"),
                }
                changed = true;
                break;
            }
        }
    }
    if changed {
        if state.job.is_none() && state.status == Some("done") {
            crate::alerts::post("experience.bench", cx);
        }
        cx.refresh_windows();
    }
}

fn msg(key: &str) -> &'static str {
    tr(&format!("vision_benchmark.{key}"))
}
fn row() -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap(px(7.))
        .flex_shrink_0()
}
fn value(label: &str, number: String, t: Theme) -> Div {
    row()
        .justify_between()
        .child(div().text_color(rgb(t.subtle)).child(msg(label)))
        .child(div().font_weight(FontWeight::MEDIUM).child(number))
}
fn ms(time: f64) -> String {
    format!("{time:.2} {}", power::msg("ms"))
}
fn ratio(n: u32, d: u32) -> String {
    if d == 0 {
        "—".to_string()
    } else {
        format!("{n} / {d}  ·  {:.1}%", 100. * f64::from(n) / f64::from(d))
    }
}

pub(crate) fn panel(cx: &mut Context<Settings>) -> Div {
    let t = theme(cx);
    let state = cx.global::<State>();
    let selected = state.selected;
    let report = state.history.get(selected).cloned();
    let count = state.history.len();
    let progress = state
        .job
        .as_ref()
        .map(|j| (j.progress, j.stop.load(Ordering::Acquire)));
    let status = state.status;
    let error = state.error.clone();
    let threshold = current(cx).capture.threshold;
    let small = || div().text_size(px(11.5)).text_color(rgb(t.subtle));
    let mut head = row()
        .child(div().font_weight(FontWeight::MEDIUM).child(msg("title")))
        .child(div().flex_1());
    if let Some((done, stopping)) = progress {
        head = head.child(format!("{done} / {TOTAL}")).child(
            choice("vision-bench-cancel", false, cx, |_, _, cx| cancel(cx))
                .child(msg(if stopping { "stop" } else { "cancel" })),
        );
    } else {
        head = head.child(
            choice("vision-bench-start", true, cx, |_, _, cx| start(cx)).child(msg("start")),
        );
    }
    let mut page = div()
        .flex()
        .flex_col()
        .flex_shrink_0()
        .gap(px(7.))
        .child(head)
        .child(small().child(msg("intro")))
        .child(value("suite", format!("{SUITE} · {TOTAL}"), t))
        .child(small().child(msg("synthetic")))
        .child(value("threshold", format!("{threshold}%"), t));
    if let Some(key) = status {
        let color = if key == "done" { t.accent } else { t.warning };
        page = page.child(div().text_color(rgb(color)).child(msg(key)));
    }
    if let Some(detail) = error {
        page = page.child(small().child(detail));
    }
    let Some(r) = report else {
        return page;
    };
    let mut nav = row().mt(px(7.)).child(msg("history")).child(div().flex_1());
    if count > 1 {
        nav = nav
            .child(
                choice("vision-bench-newer", false, cx, move |_, _, cx| {
                    cx.global_mut::<State>().selected = (selected + count - 1) % count;
                })
                .child("‹"),
            )
            .child(format!("{} / {count}", selected + 1))
            .child(
                choice("vision-bench-older", false, cx, move |_, _, cx| {
                    cx.global_mut::<State>().selected = (selected + 1) % count;
                })
                .child("›"),
            );
    }
    let mean = |total: f64, n: u32| {
        if n > 0 {
            ms(total / f64::from(n))
        } else {
            "—".into()
        }
    };
    page = page
        .child(nav)
        .child(value("date", r.date.clone(), t))
        .child(value(
            "settings",
            format!(
                "{} · {} · {}% · {} {}",
                r.suite,
                r.version,
                r.threshold,
                r.interval_ms,
                power::msg("ms")
            ),
            t,
        ))
        .child(value(
            "samples",
            format!(
                "{} · {} {} · {} {}",
                r.frames,
                msg("occluded"),
                r.covered,
                msg("empty"),
                r.frames - r.boards
            ),
            t,
        ))
        .child(value("search", mean(r.search_ms, r.frames), t))
        .child(value("read", mean(r.read_ms, r.reads), t))
        .child(value("cells", ratio(r.correct_cells, r.boards * 64), t))
        .child(value("positions", ratio(r.exact, r.boards), t))
        .child(value("misses", ratio(r.missed, r.boards), t))
        .child(value(
            "false",
            ratio(r.false_positives, r.frames - r.boards),
            t,
        ))
        .child(small().child(msg("accuracy")))
        .child(value(
            "cpu",
            r.cpu.map_or_else(|| "—".into(), |v| format!("{v:.1}%")),
            t,
        ))
        .child(value(
            "memory",
            r.peak.map_or_else(|| "—".into(), power::bytes),
            t,
        ))
        .child(small().child(msg("resources")))
        .child(value("preset", power::msg(r.load_profile()).to_owned(), t));
    let recommended = r.suggested_ms;
    page.child(
        row()
            .child(msg("recommend"))
            .child(format!("{recommended} {}", power::msg("ms")))
            .child(div().flex_1())
            .child(
                choice(
                    "vision-bench-apply",
                    current(cx).capture.interval_ms == recommended,
                    cx,
                    move |_, _, cx| {
                        preferences::edit(cx, |p| p.capture.interval_ms = recommended);
                    },
                )
                .child(msg("apply")),
            ),
    )
}

#[cfg(test)]
mod tests {
    use super::{Report, SUITE, TOTAL, fixture, history, ratio, run, save};
    use std::{
        fs,
        path::Path,
        sync::atomic::{AtomicBool, Ordering},
    };

    #[test]
    fn misses_count_in_both_denominators_and_empty_frames_are_separate() {
        let board = fixture(0);
        let blank = fixture(4);
        let mut r = Report::default();
        r.score(&board, true, board.expected);
        r.score(&board, false, None);
        r.score(&blank, true, None);
        assert_eq!(r.missed, 1);
        assert_eq!(r.false_positives, 1);
        assert_eq!(ratio(r.exact, r.boards), "1 / 2  ·  50.0%");
        assert_eq!(ratio(r.correct_cells, r.boards * 64), "64 / 128  ·  50.0%");
        let (pieces, orientation) = board.expected.unwrap();
        r.score(&board, true, Some((pieces, !orientation)));
        assert_eq!(r.exact, 1);
    }

    #[test]
    fn history_retains_repeats_and_skips_partial_or_cancelled_files() {
        let root = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let r = Report {
            suite: SUITE.into(),
            frames: 1,
            boards: 1,
            suggested_ms: 150,
            ..Default::default()
        };
        save(root.path(), &r, &cancel).unwrap();
        save(root.path(), &r, &cancel).unwrap();
        fs::write(root.path().join("vision-broken.json"), "{").unwrap();
        cancel.store(true, Ordering::Release);
        assert!(save(root.path(), &r, &cancel).is_err());
        assert!(run(70, 130, &cancel, |_| panic!("cancelled run advanced")).is_err());
        assert_eq!(history(root.path()).len(), 2);
    }

    #[test]
    #[ignore = "requires the provisioned ONNX runtime, no screen or private corpus"]
    fn generated_suite_runs_offline_with_the_real_recognizer() {
        // The release test binary isn't packaged with the runtime. Isolate
        // the loader and its process-wide environment in a private test copy.
        if std::env::var_os("GAZCHESS_TEST_VISION_BENCH").is_none() {
            let exe = std::env::current_exe().unwrap();
            let folder = tempfile::tempdir_in(exe.parent().unwrap()).unwrap();
            let test = folder
                .path()
                .join(format!("vision-bench{}", std::env::consts::EXE_SUFFIX));
            fs::copy(&exe, &test).unwrap();
            let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("crates/vision/runtime");
            #[cfg(windows)]
            let names = ["onnxruntime.dll"];
            #[cfg(target_os = "linux")]
            let names = ["libonnxruntime.so", "libonnxruntime_providers_shared.so"];
            for name in names {
                fs::copy(runtime.join(name), folder.path().join(name)).unwrap();
            }
            let result = std::process::Command::new(test)
                .env("GAZCHESS_TEST_VISION_BENCH", "1")
                .args(["--ignored", "--nocapture", "--exact"])
                .arg("vision_benchmark::tests::generated_suite_runs_offline_with_the_real_recognizer")
                .status()
                .unwrap();
            assert!(result.success());
            return;
        }
        let stop = AtomicBool::new(false);
        let r = run(70, 130, &stop, |_| {}).unwrap();
        println!("{r:?}");
        assert_eq!(r.frames as usize, TOTAL);
        assert_eq!((r.boards, r.covered, r.frames - r.boards), (36, 9, 9));
        assert!(r.exact >= 27 && r.false_positives == 0);
        assert!(r.read_ms > 0. && r.search_ms > 0.);
        assert!((40..=2000).contains(&r.suggested_ms));
        assert!(
            run(70, 130, &stop, |n| {
                assert_eq!(n, 1);
                stop.store(true, Ordering::Release);
            })
            .is_err()
        );
    }
}
