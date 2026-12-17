//! Explicit UI performance run. No desktop capture, disk profile or external
//! event injection. A render is acknowledged on GPUI's *following* frame.
use crate::{
    Command, Workbench, power,
    settings::{Control, Settings},
};
use gpui::{App, AsyncApp, Global, Window, WindowHandle};
use serde_json::{Value, json};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    Widget,
    Settings,
    Theme(bool),
}
#[derive(Default)]
struct Probe {
    pending: Option<Target>,
    ready: Option<Instant>,
    motion: Option<Vec<Instant>>,
}
impl Global for Probe {}
pub(crate) fn install(cx: &mut App) {
    cx.set_global(Probe {
        pending: Some(Target::Widget),
        ..Default::default()
    });
}
fn acknowledge(w: &Window, cx: &mut App) {
    cx.global_mut::<Probe>().pending = None;
    w.on_next_frame(|_, cx| {
        cx.global_mut::<Probe>().ready = Some(Instant::now());
    });
}
pub(crate) fn settings(focused: bool, w: &Window, cx: &mut App) {
    if focused
        && cx
            .try_global::<Probe>()
            .is_some_and(|p| p.pending == Some(Target::Settings))
    {
        acknowledge(w, cx);
    }
}
pub(crate) fn widget(carbon: bool, w: &Window, cx: &mut App) {
    if !cx.has_global::<Probe>() {
        return;
    }
    let p = cx.global_mut::<Probe>();
    if let Some(times) = &mut p.motion {
        times.push(Instant::now());
        w.request_animation_frame();
    }
    if matches!(p.pending, Some(Target::Widget)) || p.pending == Some(Target::Theme(carbon)) {
        acknowledge(w, cx);
    }
}
fn begin(target: Target, cx: &mut AsyncApp) -> Instant {
    cx.update(|cx| {
        let p = cx.global_mut::<Probe>();
        p.ready = None;
        p.pending = Some(target);
    });
    Instant::now()
}
fn millis(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.
}
async fn elapsed(start: Instant, cx: &mut AsyncApp) -> Result<f64, String> {
    loop {
        if let Some(time) = cx.update(|cx| cx.global::<Probe>().ready) {
            return Ok(millis(time.duration_since(start)));
        }
        if start.elapsed() > Duration::from_secs(8) {
            return Err(cx.update(|cx| {
                format!("no visible GPUI frame: {:?}", cx.global::<Probe>().pending)
            }));
        }
        cx.background_executor()
            .timer(Duration::from_millis(4))
            .await;
    }
}
fn idle(cores: u32) -> Option<Value> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, get_current_pid};
    let pid = get_current_pid().ok()?;
    let mut system = System::new();
    let ids = [pid];
    let mut sample = || {
        system.refresh_processes_specifics(
            ProcessesToUpdate::Some(&ids),
            ProcessRefreshKind::new().with_cpu().with_memory(),
        );
        system.process(pid).map(|p| (p.cpu_usage(), p.memory()))
    };
    let (_, before) = sample()?;
    let start = Instant::now();
    std::thread::sleep(Duration::from_secs(60));
    let (cpu, after) = sample()?;
    Some(
        json!({"seconds":start.elapsed().as_secs_f64(),"rss_start_bytes":before,"rss_end_bytes":after,
        "cpu_percent_of_core":cpu,"cpu_percent_of_machine":cpu/cores.max(1) as f32}),
    )
}

fn motion(times: &[Instant]) -> Result<Value, String> {
    if times.len() < 3 {
        return Err("not enough frames".into());
    }
    let mut intervals: Vec<f64> = times.windows(2).map(|p| millis(p[1] - p[0])).collect();
    intervals.sort_by(f64::total_cmp);
    let n = intervals.len();
    let span = millis(times[n] - times[0]);
    Ok(
        json!({"frames":times.len(),"elapsed_ms":span,"fps":n as f64*1000./span,
        "median_ms":intervals[n/2],"p95_ms":intervals[(n*95/100).min(n-1)],"max_ms":intervals[n-1]}),
    )
}

type View = WindowHandle<Workbench>;
fn action(main: View, cmd: Command, cx: &mut AsyncApp) -> Result<(), String> {
    main.update(cx, |v, w, cx| v.command(cmd, w, cx))
        .map_err(|e| e.to_string())
}
async fn measure(
    main: View,
    start: Instant,
    full: bool,
    cx: &mut AsyncApp,
) -> Result<Value, String> {
    let ready = elapsed(start, cx).await?;
    // The launcher timestamps immediately before spawning the process.
    // Keep this separate from main() and from all monotonic intervals.
    let from_spawn = std::env::var("GAZCHESS_MEASURE_START_NS")
        .ok()
        .and_then(|v| v.parse::<u128>().ok())
        .and_then(|ns| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .ok()?
                .as_nanos()
                .checked_sub(ns)
        })
        .map(|ns| ns as f64 / 1e6 - millis(start.elapsed()) + ready);
    let (dpi, gpu, zoom) = main
        .update(cx, |v, w, _| {
            (
                w.scale_factor(),
                w.gpu_specs().map(|g| g.device_name),
                v.prefs.appearance.scale,
            )
        })
        .map_err(|e| e.to_string())?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while !main.read_with(cx, |v, _| v.analysis.done).unwrap_or(false) {
        if Instant::now() > deadline {
            return Err("no Stockfish result".into());
        }
        cx.background_executor()
            .timer(Duration::from_millis(50))
            .await;
    }
    cx.background_executor()
        .timer(Duration::from_millis(800))
        .await;
    let (cpu, cores) = cx.update(|cx| {
        let machine = &power::hub(cx).machine;
        (machine.cpu.clone(), machine.cores)
    });
    let baseline = if full {
        Some(
            cx.background_executor()
                .spawn(async move { idle(cores) })
                .await
                .ok_or("no process metrics")?,
        )
    } else {
        None
    };
    let mut settings = Vec::new();
    for _ in 0..4 {
        let at = begin(Target::Settings, cx);
        action(main, Command::Settings, cx)?;
        settings.push(elapsed(at, cx).await?);
        let h = cx
            .update(|cx| cx.windows().iter().find_map(|h| h.downcast::<Settings>()))
            .ok_or("no Settings window")?;
        h.update(cx, |v, w, cx| v.act(Control::Close, w, cx))
            .map_err(|e| e.to_string())?;
        cx.background_executor()
            .timer(Duration::from_millis(180))
            .await;
    }
    let mut themes = Vec::new();
    for _ in 0..6 {
        let target = main
            .read_with(cx, |v, _| !v.theme.carbon)
            .map_err(|e| e.to_string())?;
        let at = begin(Target::Theme(target), cx);
        action(main, Command::Theme, cx)?;
        themes.push(elapsed(at, cx).await?);
        cx.background_executor()
            .timer(Duration::from_millis(160))
            .await;
    }
    action(main, Command::Pause, cx)?;
    cx.background_executor()
        .timer(Duration::from_millis(200))
        .await;
    cx.update(|cx| cx.global_mut::<Probe>().motion = Some(Vec::new()));
    for mv in [
        "e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "b5c6", "d7c6",
    ] {
        crate::smoke::play(main, cx, mv)?;
        cx.background_executor()
            .timer(Duration::from_millis(250))
            .await;
    }
    let frames = cx.update(|cx| cx.global_mut::<Probe>().motion.take().unwrap());
    Ok(
        json!({"version":env!("CARGO_PKG_VERSION"),"revision":env!("GAZCHESS_COMMIT"),"os":sysinfo::System::long_os_version(),
        "arch":std::env::consts::ARCH,"cpu":cpu,"logical_processors":cores,"gpu":gpu,"display_scale":dpi,"ui_scale":zoom,
        "capture":false,"widget_ms_from_spawn":from_spawn,"widget_ms_from_main":ready,"settings_ms":settings,"theme_ms":themes,"animation":motion(&frames)?,"idle":baseline}),
    )
}
pub(crate) async fn run(main: View, start: Instant, full: bool, cx: &mut AsyncApp) {
    let result = measure(main, start, full, cx)
        .await
        .unwrap_or_else(|e| json!({"error":e}));
    cx.background_executor()
        .spawn(async move {
            use std::{fs::File, io::Write};
            if let Ok(mut f) = File::create_new("gazchess-performance.json") {
                let _ = writeln!(f, "{result:#}");
            }
        })
        .await;
    cx.update(|cx| cx.quit());
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_distribution_uses_each_interval_once() {
        let now = Instant::now();
        assert!(motion(&[now]).is_err());
        let points = [0, 5, 20, 30].map(|n| now + Duration::from_millis(n));
        let m = motion(&points).unwrap();
        assert_eq!(m["fps"], 100.);
        assert_eq!(m["median_ms"], 10.);
        assert_eq!(m["max_ms"], 15.);
    }
}
