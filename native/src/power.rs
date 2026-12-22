//! The desktop owns execution permissions. A settings import can select an
//! engine but cannot approve an executable or schedule a download.
mod jobs;
mod reports;
use crate::preferences::{current, store};
use gazchess_components::{self as components, Inventory, Kind};
use gazchess_engine::{self as uci, Capabilities, Config};
use gazchess_i18n::tr;
use gazchess_settings::{EngineChoice, ExternalEngine, TASKS, Task};
use gpui::{App, AppContext, Context, EntityId, Global};
pub use jobs::{Action, cancel, enqueue};
pub use reports::{Record, run_benchmark, stop_benchmark};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::{Path, PathBuf},
};

pub const PROFILES: [&str; 5] = ["eco", "balanced", "performance", "deep", "custom"];
pub const BUNDLED: &str = "stockfish";

pub fn msg(key: &str) -> &'static str {
    tr(&format!("power.{key}"))
}
pub fn bytes(n: u64) -> String {
    if n >= 1 << 30 {
        format!("{:.1} GiB", n as f64 / (1u64 << 30) as f64)
    } else if n >= 1 << 20 {
        format!("{:.1} MiB", n as f64 / 1048576.)
    } else if n == 0 {
        "—".into()
    } else {
        format!("{} KiB", n.div_ceil(1024))
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub path: Option<PathBuf>,
    pub sha: Option<String>,
    pub size: u64,
    pub ready: bool,
    pub hardware: String,
    pub version: String,
    pub weights: Option<PathBuf>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    pub id: String,
    pub name: String,
    pub path: Option<PathBuf>,
    pub sha: Option<String>,
    pub weights: Option<PathBuf>,
    pub ready: bool,
    pub threads: u32,
    pub hash_mb: u32,
    pub multipv: u32,
    pub depth: Option<u32>,
    pub ms: u32,
}

impl Plan {
    pub fn config(&self) -> Config {
        Config {
            path: self.path.clone(),
            weights: self.weights.clone(),
            threads: self.threads,
            hash_mb: self.hash_mb,
            multipv: self.multipv,
            depth: self.depth,
            expected_sha256: self.sha.clone(),
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct Machine {
    pub cpu: String,
    pub cores: u32,
    pub ram: u64,
    pub engine_size: u64,
}

impl Machine {
    fn detect() -> Self {
        let mut sys = sysinfo::System::new();
        sys.refresh_memory();
        sys.refresh_cpu_list(sysinfo::CpuRefreshKind::new());
        let cpu = sys
            .cpus()
            .first()
            .map(|c| c.brand().trim().to_owned())
            .unwrap_or_default();
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
        let engine_size = uci::bundled_path().metadata().map_or(0, |x| x.len());
        Self {
            cpu,
            cores,
            ram: sys.total_memory(),
            engine_size,
        }
    }

    pub fn suggestion(&self, result: Option<&Record>) -> &'static str {
        if self.cores <= 2
            || self.ram < 4 << 30
            || result.is_some_and(|r| r.report.latency_ms > 400.)
        {
            "eco"
        } else if self.cores >= 12
            && self.ram >= 16 << 30
            && result.is_some_and(|r| r.report.latency_ms < 50.)
        {
            "performance"
        } else {
            "balanced"
        }
    }
}

fn clamp(cap: Option<&Capabilities>, option: &str, value: u32) -> u32 {
    cap.and_then(|c| c.range(option))
        .map_or(value, |(a, b)| value.clamp(a, b.max(a)))
}
fn make_plan(
    choice: &EngineChoice,
    entry: Entry,
    ms: u32,
    machine: &Machine,
    cap: Option<&Capabilities>,
) -> Plan {
    let cores = machine.cores.max(1);
    let (threads, hash_mb, multipv, depth, ms) = match choice.profile.as_str() {
        "eco" => (1, 16, 1, None, ms.min(300)),
        "performance" => (cores.saturating_sub(1).clamp(1, 8), 256, 1, None, ms),
        "deep" => (
            cores.saturating_sub(1).clamp(1, 12),
            512,
            3,
            None,
            ms.max(8000),
        ),
        "custom" => (
            choice.threads,
            choice.hash_mb,
            choice.multipv,
            (choice.depth > 0).then_some(choice.depth),
            choice.ms,
        ),
        _ => (1, 64, 1, None, ms),
    };
    let max_memory = if machine.ram == 0 {
        64
    } else {
        (machine.ram >> 22).clamp(16, 16384) as u32
    };
    Plan {
        id: entry.id,
        name: entry.name,
        path: entry.path,
        sha: entry.sha,
        weights: entry.weights,
        ready: entry.ready,
        threads: clamp(cap, "Threads", threads.min(cores)),
        hash_mb: clamp(cap, "Hash", hash_mb.min(max_memory)),
        multipv: clamp(cap, "MultiPV", multipv),
        depth,
        ms,
    }
}

/// Records the executable and path approved in the local dialog, independent
/// of exported preferences. The engine verifies the hash again before launch.
#[derive(Clone, Debug)]
pub struct Approval {
    pub external: ExternalEngine,
    pub size: u64,
    pub capabilities: Capabilities,
    canonical: PathBuf,
}
fn digest(path: &Path) -> Result<(String, u64), String> {
    const LIMIT: u64 = 1024 * 1024 * 1024;
    let file = crate::art::open_regular(path).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > LIMIT {
        return Err(path.display().to_string());
    }
    let mut hasher = Sha256::new();
    use std::io::Read;
    let mut file = file.take(LIMIT + 1);
    let mut size = 0;
    let mut buffer = [0; 65536];
    loop {
        let n = file.read(&mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        size += n as u64;
        hasher.update(&buffer[..n]);
    }
    if size > LIMIT {
        return Err(path.display().to_string());
    }
    Ok((hex::encode(hasher.finalize()), size))
}

fn legacy_file(folder: &Path, record: &ExternalEngine) -> PathBuf {
    folder.join(format!(
        "{}.txt",
        hex::encode(Sha256::digest(
            format!("{}\n{}", record.sha256, record.path).as_bytes()
        ))
    ))
}

fn trust_file(folder: &Path, canonical: &Path) -> PathBuf {
    let key = hex::encode(Sha256::digest(canonical.as_os_str().as_encoded_bytes()));
    folder.join(format!("path-{key}.txt"))
}

fn approved_hash(path: &Path, expected: &str) -> std::io::Result<bool> {
    use std::io::Read;
    let mut bytes = Vec::new();
    crate::art::open_regular(path)?
        .take(65)
        .read_to_end(&mut bytes)?;
    Ok(bytes == expected.as_bytes())
}

fn migrate_trust(
    folder: &Path,
    canonical: &Path,
    record: &ExternalEngine,
) -> std::io::Result<bool> {
    use std::io::{ErrorKind, Write};
    let path = trust_file(folder, canonical);
    match approved_hash(&path, &record.sha256) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            if !approved_hash(&legacy_file(folder, record), &record.sha256).unwrap_or(false) {
                return Ok(false);
            }
            let mut file = tempfile::NamedTempFile::new_in(folder)?;
            file.write_all(record.sha256.as_bytes())?;
            file.as_file().sync_all()?;
            match file.persist_noclobber(&path) {
                Ok(_) => Ok(true),
                Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
                    approved_hash(&path, &record.sha256)
                }
                Err(e) => Err(e.error),
            }
        }
        result => result,
    }
}

fn write_trust(folder: &Path, canonical: &Path, hash: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    write_record(&trust_file(folder, canonical), hash.as_bytes())
}

fn write_record(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(std::io::ErrorKind::InvalidInput)?)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

fn local_engine_path(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)|std::path::Prefix::VerbatimDisk(_)))
    {
        return Err("power.bad_path".into());
    }
    if !path.is_absolute() || !crate::art::local_file_path(path) {
        return Err("power.bad_path".into());
    }
    Ok(())
}

fn canonical_engine(path: &Path) -> Result<PathBuf, String> {
    local_engine_path(path)?;
    let canonical = path.canonicalize().map_err(|e| e.to_string())?;
    local_engine_path(&canonical)?;
    Ok(canonical)
}

fn revoke(folder: &Path, canonical: &Path) -> Result<(), String> {
    // Keep an empty record to prevent fallback to any legacy hash for this path.
    write_trust(folder, canonical, "").map_err(|e| e.to_string())
}

fn saved_capabilities(trust: &Path, record: &ExternalEngine) -> Capabilities {
    use std::io::Read;
    const LIMIT: u64 = 1024 * 1024;
    let path = legacy_file(trust, record).with_extension("json");
    let mut bytes = Vec::new();
    if crate::art::open_regular(&path)
        .and_then(|file| file.take(LIMIT + 1).read_to_end(&mut bytes))
        .is_ok_and(|size| size as u64 <= LIMIT)
    {
        return serde_json::from_slice(&bytes).unwrap_or_default();
    }
    Capabilities::default()
}

fn gpu_backend(c: &Capabilities) -> Option<&str> {
    c.option("Backend")?.default.as_deref().filter(|b| {
        let name = b.to_ascii_lowercase();
        [
            "cuda",
            "cudnn",
            "opencl",
            "onnx-dml",
            "onnx-trt",
            "onnx-cuda",
            "onnx-rocm",
            "onnx-migraphx",
            "vulkan",
            "rocm",
            "hip",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
    })
}

fn verify(
    path: &Path,
    existing: Option<&ExternalEngine>,
    trust: &Path,
) -> Result<Approval, String> {
    if let Some(record) = existing
        && path != Path::new(&record.path)
    {
        return Err("power.untrusted".into());
    }
    let canonical = canonical_engine(path)?;
    let (sha256, size) = digest(&canonical)?;
    if let Some(record) = existing {
        if record.sha256 != sha256 || !migrate_trust(trust, &canonical, record).unwrap_or(false) {
            return Err("power.untrusted".into());
        }
        // Startup only reads metadata. A verified but idle engine stays closed.
        return Ok(Approval {
            external: record.clone(),
            size,
            capabilities: saved_capabilities(trust, record),
            canonical,
        });
    }
    let path_str = canonical.to_str().ok_or("power.bad_path")?.to_owned();
    let capabilities = uci::probe_verified(&canonical, &sha256)?;
    if gpu_backend(&capabilities).is_some() {
        let cfg = Config {
            path: Some(canonical.clone()),
            expected_sha256: Some(sha256.clone()),
            ..Default::default()
        };
        gazchess_engine::Player::start(&cfg, &|| false)?.best(
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            500,
            &|| false,
        )?;
    }
    if digest(&canonical)?.0 != sha256 {
        return Err("power.untrusted".into());
    }
    let id = format!(
        "user-{}",
        &hex::encode(Sha256::digest(path_str.as_bytes()))[..16]
    );
    let name: String = capabilities
        .name
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    let external = ExternalEngine {
        id,
        name: if name.trim().is_empty() {
            "UCI".into()
        } else {
            name.trim().to_owned()
        },
        path: path_str,
        sha256,
    };
    write_trust(trust, &canonical, &external.sha256).map_err(|e| e.to_string())?;
    if let Ok(bytes) = serde_json::to_vec(&capabilities) {
        let _ = write_record(
            &legacy_file(trust, &external).with_extension("json"),
            &bytes,
        );
    }
    Ok(Approval {
        external,
        size,
        capabilities,
        canonical,
    })
}

#[derive(Default)]
pub struct Hub {
    pub root: PathBuf,
    pub trust: PathBuf,
    pub benchmarks: PathBuf,
    pub machine: Machine,
    pub inventory: Inventory,
    pub approvals: Vec<Approval>,
    pub caps: BTreeMap<String, Capabilities>,
    pub history: Vec<Record>,
    pub queue: VecDeque<Action>,
    pub running: Option<jobs::Running>,
    pub failed: Option<Action>,
    pub loaded: bool,
    pub feedback: Option<String>,
    pub updates: Vec<String>,
    pub series: Option<reports::Series>,
    window_engines: BTreeMap<EntityId, BTreeSet<String>>,
    report_writes: reports::Writes,
    pub revision: u64,
}
impl Global for Hub {}

pub fn hub(cx: &App) -> &Hub {
    cx.global::<Hub>()
}
pub fn entries(cx: &App) -> Vec<Entry> {
    let h = hub(cx);
    let mut entries = vec![Entry {
        id: BUNDLED.into(),
        name: "Stockfish 19".into(),
        path: None,
        sha: None,
        size: h.machine.engine_size,
        ready: true,
        hardware: "CPU".into(),
        version: "19".into(),
        weights: None,
    }];
    for pkg in components::catalog()
        .iter()
        .filter(|pkg| pkg.kind == Kind::Engine)
    {
        let item = h.inventory.installed.iter().find(|i| i.id == pkg.id);
        let weights = pkg
            .requires
            .and_then(|w| h.inventory.installed.iter().find(|i| i.id == w));
        entries.push(Entry {
            id: pkg.id.into(),
            name: pkg.name.into(),
            path: item.map(|i| i.path.clone()),
            sha: item.map(|i| i.sha256.clone()),
            size: item.map_or(0, |i| i.bytes) + weights.map_or(0, |w| w.bytes),
            ready: item.is_some()
                && pkg.compatible()
                && pkg
                    .requires
                    .is_none_or(|id| weights.is_some() && !h.busy(id))
                && !h.busy(pkg.id),
            hardware: pkg.hardware.into(),
            version: item.map_or(pkg.version, |i| &i.version).into(),
            weights: weights.map(|w| w.path.clone()).or_else(|| {
                let w = pkg.weights?;
                if !w.name.ends_with(".pb.gz") {
                    return None;
                }
                Some(item?.path.with_file_name(w.name))
            }),
        });
    }
    for e in &current(cx).engines.external {
        let trusted = h.approvals.iter().find(|a| a.external == *e);
        entries.push(Entry {
            id: e.id.clone(),
            name: e.name.clone(),
            path: Some(trusted.map_or_else(|| PathBuf::from(&e.path), |a| a.canonical.clone())),
            sha: Some(e.sha256.clone()),
            size: trusted.map_or(0, |a| a.size),
            ready: trusted.is_some() && !h.busy(&e.id),
            hardware: trusted
                .and_then(|a| gpu_backend(&a.capabilities))
                .map_or_else(|| "UCI".into(), |b| format!("GPU · {b}")),
            version: e.sha256.chars().take(12).collect(),
            weights: None,
        });
    }
    entries
}
pub fn plan(cx: &App, task: Task) -> Plan {
    let prefs = current(cx);
    plan_for(
        hub(cx),
        &entries(cx),
        prefs.engines.choice(task),
        prefs.analysis_ms,
    )
}

fn plan_for(hub: &Hub, entries: &[Entry], choice: &EngineChoice, time: u32) -> Plan {
    let e = entries
        .iter()
        .find(|e| e.id == choice.engine)
        .cloned()
        .unwrap_or_else(|| Entry {
            id: choice.engine.clone(),
            name: choice.engine.clone(),
            path: None,
            sha: None,
            size: 0,
            ready: false,
            hardware: String::new(),
            version: String::new(),
            weights: None,
        });
    make_plan(choice, e, time, &hub.machine, hub.caps.get(&choice.engine))
}

pub(crate) fn tab_plans(cx: &App, analysis: &crate::tabs::TabAnalysis) -> [Plan; 2] {
    analysis_plans(hub(cx), &entries(cx), analysis)
}

fn analysis_plans(hub: &Hub, entries: &[Entry], analysis: &crate::tabs::TabAnalysis) -> [Plan; 2] {
    [
        plan_for(hub, entries, &analysis.manual, analysis.time),
        plan_for(hub, entries, &analysis.session, analysis.time),
    ]
}

pub(crate) fn track_window_engines<T: 'static>(cx: &Context<T>) {
    let id = cx.entity_id();
    cx.on_release(move |_, cx| {
        cx.global_mut::<Hub>().window_engines.remove(&id);
    })
    .detach();
}

pub(crate) fn sync_window_engines<T: 'static>(engines: BTreeSet<String>, cx: &mut Context<T>) {
    let id = cx.entity_id();
    if hub(cx).window_engines.get(&id) != Some(&engines) {
        cx.global_mut::<Hub>().window_engines.insert(id, engines);
    }
}
pub fn candidate(cx: &App, task: Task, e: Entry) -> Plan {
    let prefs = current(cx);
    let choice = prefs.engines.choice(task);
    let caps = hub(cx).caps.get(&e.id);
    make_plan(choice, e, prefs.analysis_ms, &hub(cx).machine, caps)
}

pub fn in_use(id: &str, cx: &App) -> bool {
    let h = hub(cx);
    let assigned = |name: &str| {
        TASKS
            .iter()
            .any(|&task| current(cx).engines.choice(task).engine == name)
            || h.series.as_ref().is_some_and(|s| s.contains(name))
            || h.window_engines.values().any(|ids| ids.contains(name))
            || crate::arena::in_use(name, cx)
    };
    assigned(id)
        || components::catalog()
            .iter()
            .any(|p| p.requires == Some(id) && assigned(p.id))
}

pub fn install(cx: &mut App) {
    let paths = store(cx).paths();
    let root = paths.data.join("engines");
    let trust = paths.state.join("trusted-uci");
    let benchmarks = paths.data.join("benchmarks");
    let references = current(cx).engines.external.clone();
    cx.set_global(Hub {
        root: root.clone(),
        trust: trust.clone(),
        benchmarks: benchmarks.clone(),
        ..Default::default()
    });
    cx.observe_global::<crate::preferences::Active>(jobs::invalidate_probes)
        .detach();
    let job = cx.background_spawn(async move {
        let machine = Machine::detect();
        // These are also the targets of the "Open folder" buttons.
        for folder in [&root, &benchmarks] {
            let _ = std::fs::create_dir_all(folder);
        }
        let inv = components::inventory(&root);
        let history = reports::read(&benchmarks);

        let mut approvals = vec![];
        for e in references {
            if let Ok(a) = verify(Path::new(&e.path), Some(&e), &trust) {
                approvals.push(a);
            }
        }
        (machine, inv, history, approvals)
    });
    cx.spawn(async move |cx| {
        let (machine, inventory, history, approvals) = job.await;
        cx.update(|cx| {
            let h = cx.global_mut::<Hub>();
            h.machine = machine;
            h.loaded = true;
            match inventory {
                Ok(inv) => h.inventory = inv,
                Err(e) => h.feedback = Some(e.key().into()),
            }
            h.history.extend(history);

            h.approvals.extend(approvals);
            h.revision += 1;
            cx.refresh_windows();
        });
    })
    .detach();
}

pub fn poll(cx: &mut App) {
    jobs::poll(cx);
    reports::poll(cx);
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_tabs_build_distinct_manual_and_session_plans_without_changing_defaults() {
        let prefs = gazchess_settings::Preferences::default();
        let original = prefs.clone();
        let defaults = crate::tabs::TabAnalysis::from(&prefs);
        let overrides = [
            crate::AnalysisOverrides {
                time: Some(300),
                manual: Some(EngineChoice {
                    engine: "engine-a".into(),
                    ..defaults.manual.clone()
                }),
                ..Default::default()
            },
            crate::AnalysisOverrides {
                time: Some(2500),
                session: Some(EngineChoice {
                    engine: "engine-b".into(),
                    ..defaults.session.clone()
                }),
                ..Default::default()
            },
        ];
        let hub = Hub::default();
        for index in [0, 1, 0] {
            let analysis = overrides[index].apply(defaults.clone());
            let [manual, session] = analysis_plans(&hub, &[], &analysis);
            assert_eq!(
                manual.id,
                ["engine-a", defaults.manual.engine.as_str()][index]
            );
            assert_eq!(
                session.id,
                [defaults.session.engine.as_str(), "engine-b"][index]
            );
            assert_eq!((manual.ms, session.ms), [(300, 300), (2500, 2500)][index]);
            assert_eq!(prefs, original);
        }
    }
    #[test]
    fn gpu_backend_recognizes_amd_and_excludes_cpu() {
        let caps = |backend: &str| Capabilities {
            options: vec![uci::UciOption {
                name: "Backend".into(),
                default: Some(backend.into()),
                ..Default::default()
            }],
            ..Default::default()
        };
        for b in [
            "onnx-dml",
            "onnx-rocm",
            "onnx-migraphx",
            "rocm",
            "hip",
            "opencl",
            "vulkan",
        ] {
            assert_eq!(gpu_backend(&caps(b)), Some(b));
        }
        for b in ["eigen", "blas", "cpu"] {
            assert_eq!(gpu_backend(&caps(b)), None);
        }
    }
    #[test]
    fn approval_depends_on_actual_bytes_and_location() {
        let dir = tempfile::tempdir().unwrap();
        let trust = dir.path().join("trusted-uci");
        let binary = dir.path().join("engine");
        std::fs::write(&binary, "fixture only").unwrap();
        #[cfg(unix)]
        let p = {
            let alias = dir.path().join("untrusted");
            std::os::unix::fs::symlink(&binary, &alias).unwrap();
            alias
        };
        #[cfg(windows)]
        let p = binary.clone();
        let record = ExternalEngine {
            id: "user-uci".into(),
            name: "Fixture".into(),
            path: p.display().to_string(),
            sha256: digest(&binary).unwrap().0,
        };
        let profile = format!(
            "[[engine.external]]\nid = {:?}\nname = {:?}\npath = {:?}\nsha256 = {:?}\n",
            record.id, record.name, record.path, record.sha256
        );
        let record = gazchess_settings::editor::File::Settings
            .validate(&profile)
            .unwrap()
            .engines
            .external
            .pop()
            .unwrap();
        assert_eq!(
            verify(&p, Some(&record), &trust).unwrap_err(),
            "power.untrusted"
        );
        std::fs::create_dir_all(&trust).unwrap();
        let canonical = canonical_engine(&p).unwrap();
        std::fs::write(legacy_file(&trust, &record), &record.sha256).unwrap();
        std::fs::write(&binary, "modified before migration").unwrap();
        assert!(verify(&p, Some(&record), &trust).is_err());
        assert!(!trust_file(&trust, &canonical).exists());
        std::fs::write(&binary, "fixture only").unwrap();
        let caps = Capabilities {
            options: vec![
                uci::UciOption {
                    name: "Backend".into(),
                    default: Some("onnx-dml".into()),
                    ..Default::default()
                },
                uci::UciOption {
                    name: "WeightsFile".into(),
                    default: Some("gpu-network.pb.gz".into()),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        write_record(
            &legacy_file(&trust, &record).with_extension("json"),
            &serde_json::to_vec(&caps).unwrap(),
        )
        .unwrap();
        let approved = verify(&p, Some(&record), &trust).unwrap();
        assert_eq!(approved.external, record);
        assert_eq!(gpu_backend(&approved.capabilities), Some("onnx-dml"));
        assert_eq!(
            approved
                .capabilities
                .option("WeightsFile")
                .unwrap()
                .default
                .as_deref(),
            Some("gpu-network.pb.gz")
        );
        assert!(approved_hash(&trust_file(&trust, &canonical), &record.sha256).unwrap());
        std::fs::remove_file(legacy_file(&trust, &record)).unwrap();
        assert_eq!(
            verify(&p, Some(&record), &trust).unwrap().external.id,
            record.id
        );
        assert!(verify(&dir.path().join("other"), Some(&record), &trust).is_err());
        std::fs::write(&binary, "modified").unwrap();
        assert!(verify(&p, Some(&record), &trust).is_err());
        let modified = ExternalEngine {
            sha256: digest(&binary).unwrap().0,
            ..record
        };
        assert!(verify(&p, Some(&modified), &trust).is_err());
    }

    #[test]
    fn replacing_an_approval_and_forgetting_revokes_legacy_hashes() {
        let dir = tempfile::tempdir().unwrap();
        let trust = dir.path().join("trusted-uci");
        let path = dir.path().join("engine");
        std::fs::write(&path, "version 1").unwrap();
        let canonical = canonical_engine(&path).unwrap();
        let v1 = ExternalEngine {
            id: "user-legacy".into(),
            name: "Old engine".into(),
            path: path.to_str().unwrap().into(),
            sha256: digest(&path).unwrap().0,
        };
        std::fs::create_dir_all(&trust).unwrap();
        std::fs::write(legacy_file(&trust, &v1), &v1.sha256).unwrap();
        assert!(verify(&path, Some(&v1), &trust).is_ok());
        write_trust(&trust, &canonical, &v1.sha256).unwrap();
        std::fs::write(&path, "version 2").unwrap();
        let v2 = ExternalEngine {
            path: canonical.to_str().unwrap().into(),
            sha256: digest(&path).unwrap().0,
            ..v1.clone()
        };
        write_trust(&trust, &canonical, &v2.sha256).unwrap();
        assert!(verify(&canonical, Some(&v2), &trust).is_ok());
        assert!(!approved_hash(&trust_file(&trust, &canonical), &v1.sha256).unwrap());
        revoke(&trust, &canonical).unwrap();
        std::fs::write(&path, "version 1").unwrap();
        assert_eq!(
            verify(&path, Some(&v1), &trust).unwrap_err(),
            "power.untrusted"
        );
    }
    #[test]
    fn profiles_obey_cpu_ram_and_uci_limits() {
        let machine = Machine {
            cores: 4,
            ram: 1 << 30,
            ..Default::default()
        };
        let entry = Entry {
            id: BUNDLED.into(),
            name: "Stockfish".into(),
            path: None,
            sha: None,
            size: 0,
            ready: true,
            hardware: "CPU".into(),
            version: "19".into(),
            weights: None,
        };
        let caps = Capabilities {
            name: "test".into(),
            options: vec![uci::UciOption {
                name: "MultiPV".into(),
                kind: "spin".into(),
                min: Some(1),
                max: Some(2),
                ..Default::default()
            }],
        };
        let plan = |profile: &str| {
            make_plan(
                &EngineChoice {
                    profile: profile.into(),
                    threads: 16,
                    hash_mb: 2048,
                    multipv: 4,
                    depth: 12,
                    ms: 222,
                    ..Default::default()
                },
                entry.clone(),
                900,
                &machine,
                Some(&caps),
            )
        };
        assert_eq!(plan("balanced").config(), Config::default());
        let p = plan("custom");
        assert_eq!(
            (p.threads, p.hash_mb, p.multipv, p.depth, p.ms),
            (4, 256, 2, Some(12), 222)
        );
        assert!(plan("eco").ms < plan("balanced").ms);
        assert!(plan("deep").ms > plan("performance").ms);
    }
}
