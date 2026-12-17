use super::*;
use serde::{Deserialize, Serialize};
use std::fs;
use uci::{Benchmark, Report};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub id: String,
    pub version: String,
    pub size: u64,
    pub hardware: String,
    pub weights: Option<String>,
    pub date: String,
    pub unix_ms: i64,
    pub suite: String,
    pub profile: String,
    pub cpu: String,
    pub cores: u32,
    pub ram: u64,
    pub report: Report,
}
impl Record {
    pub fn efficiency(&self) -> Option<f64> {
        let cpu = self.report.cpu_ms?;
        if cpu == 0 || self.report.runs.is_empty() {
            return None;
        }
        Some(1000. * self.report.runs.len() as f64 / cpu as f64)
    }
}
fn save(folder: &Path, record: &Record) -> std::io::Result<()> {
    fs::create_dir_all(folder)?;
    let mut tmp = tempfile::Builder::new()
        .prefix("writing-")
        .tempfile_in(folder)?;
    serde_json::to_writer_pretty(tmp.as_file_mut(), record)?;
    tmp.as_file_mut().sync_all()?;
    for n in 0..1000 {
        let path = folder.join(format!("uci-{}-{n}.json", record.unix_ms));
        match tmp.persist_noclobber(path) {
            Ok(_) => return Ok(()),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => tmp = e.file,
            Err(e) => return Err(e.error),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}
pub(super) fn read(folder: &Path) -> Vec<Record> {
    let Ok(items) = fs::read_dir(folder) else {
        return vec![];
    };
    let mut paths = items
        .flatten()
        .filter(|e| {
            e.file_type().is_ok_and(|t| t.is_file())
                && e.file_name().to_string_lossy().starts_with("uci-")
                && e.path().extension().is_some_and(|s| s == "json")
        })
        .collect::<Vec<_>>();
    paths.sort_unstable_by_key(|e| std::cmp::Reverse(e.file_name()));
    let mut rows: Vec<Record> = paths
        .into_iter()
        .take(250)
        .filter_map(|e| {
            if e.metadata().ok()?.len() > 2_000_000 {
                return None;
            }
            serde_json::from_slice(&fs::read(e.path()).ok()?).ok()
        })
        .collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.unix_ms));
    rows
}

struct Candidate {
    entry: Entry,
    config: Config,
}
pub struct Series {
    pub name: String,
    pub progress: (usize, usize),
    active: Candidate,
    remaining: VecDeque<Candidate>,
    job: Benchmark,
    budget: u32,
    profile: String,
    done: usize,
    stopped: bool,
}
impl Series {
    pub fn contains(&self, id: &str) -> bool {
        self.active.entry.id == id || self.remaining.iter().any(|e| e.entry.id == id)
    }
}

pub fn run_benchmark(cx: &mut App, task: Task, ids: Vec<String>, ms: u32) {
    let h = hub(cx);
    if h.series.is_some() || !h.loaded {
        return;
    }
    let choice = current(cx).engines.choice(task);
    let mut selected = entries(cx)
        .into_iter()
        .filter(|e| ids.contains(&e.id) && e.ready)
        .map(|entry| {
            let config =
                make_plan(choice, entry.clone(), ms, &h.machine, h.caps.get(&entry.id)).config();
            Candidate { entry, config }
        })
        .collect::<VecDeque<_>>();
    let Some(active) = selected.pop_front() else {
        return;
    };
    let profile = choice.profile.clone();
    let job = Benchmark::start(active.config.clone(), ms);
    let total = job.progress().1 * (1 + selected.len());
    let h = cx.global_mut::<Hub>();
    h.series = Some(Series {
        name: active.entry.name.clone(),
        progress: (0, total),
        active,
        remaining: selected,
        job,
        budget: ms,
        profile,
        done: 0,
        stopped: false,
    });
    h.feedback = None;
    h.revision += 1;
    cx.refresh_windows();
}

pub fn stop_benchmark(cx: &mut App) {
    if let Some(s) = &mut cx.global_mut::<Hub>().series {
        s.stopped = true;
        s.job.cancel();
        s.remaining.clear();
    }
}

pub(super) fn poll(cx: &mut App) {
    if hub(cx).series.is_none() {
        return;
    }
    let h = cx.global_mut::<Hub>();
    let series = h.series.as_mut().unwrap();
    let (done, total) = series.job.progress();
    let progress = series.done + done;
    let Some(result) = series.job.poll() else {
        if series.progress.0 != progress {
            series.progress.0 = progress;
            cx.refresh_windows();
        }
        return;
    };
    let mut write = None;
    if series.stopped {
        h.feedback = Some("components.cancelled".into());
    } else {
        match result {
            Ok(report) => {
                let entry = &series.active.entry;
                let now = time::OffsetDateTime::now_utc();
                let record = Record {
                    id: entry.id.clone(),
                    version: entry.version.clone(),
                    size: entry.size,
                    hardware: entry.hardware.clone(),
                    weights: components::package(&entry.id)
                        .and_then(|p| p.weights)
                        .map(|w| format!("{} · {}", w.name, w.sha256)),
                    date: format!(
                        "{} {:02}:{:02}:{:02} UTC",
                        now.date(),
                        now.hour(),
                        now.minute(),
                        now.second()
                    ),
                    unix_ms: (now.unix_timestamp_nanos() / 1_000_000) as i64,
                    suite: uci::SUITE.into(),
                    profile: series.profile.clone(),
                    cpu: h.machine.cpu.clone(),
                    cores: h.machine.cores,
                    ram: h.machine.ram,
                    report,
                };
                h.history.insert(0, record.clone());
                h.history.truncate(250);
                write = Some((h.benchmarks.clone(), record));
            }
            Err(error) => h.feedback = Some(error),
        }
    }
    if let Some(next) = series.remaining.pop_front() {
        series.done += total;
        series.progress.0 = series.done;
        series.name = next.entry.name.clone();
        series.job = Benchmark::start(next.config.clone(), series.budget);
        series.active = next;
    } else {
        h.series = None;
        h.revision += 1;
    }
    if write.is_some() && h.series.is_none() {
        crate::alerts::post("experience.bench", cx);
    }
    if let Some((folder, record)) = write {
        let task = cx.background_spawn(async move { save(&folder, &record) });
        cx.spawn(async move |cx| {
            if let Err(e) = task.await {
                cx.update(|cx| {
                    cx.global_mut::<Hub>().feedback = Some(e.to_string());
                    cx.refresh_windows();
                });
            }
        })
        .detach();
    }
    cx.refresh_windows();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeat_keeps_both_and_ignores_invalid_and_vision_files() {
        let folder = tempfile::tempdir().unwrap();
        let mut record = Record {
            id: "x".into(),
            version: "v1".into(),
            size: 1,
            hardware: "CPU".into(),
            weights: None,
            date: String::new(),
            unix_ms: 999,
            suite: uci::SUITE.into(),
            profile: "eco".into(),
            cpu: String::new(),
            cores: 2,
            ram: 0,
            report: Report {
                name: "Test".into(),
                config: Default::default(),
                ms: 150,
                nps: None,
                latency_ms: 25.,
                depth: None,
                peak_bytes: None,
                cpu_ms: None,
                runs: vec![uci::Measurement::default()],
            },
        };
        assert_eq!(record.efficiency(), None);
        record.report.cpu_ms = Some(50);
        assert_eq!(record.efficiency(), Some(20.));
        save(folder.path(), &record).unwrap();
        save(folder.path(), &record).unwrap();
        fs::write(folder.path().join("uci-bad.json"), "[").unwrap();
        fs::write(
            folder.path().join("vision-test.json"),
            serde_json::to_vec(&record).unwrap(),
        )
        .unwrap();
        assert_eq!(read(folder.path()).len(), 2);
    }
}
