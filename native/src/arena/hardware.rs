use super::model::Opening;
use std::{path::Path, process::Command, sync::atomic::AtomicBool};
#[derive(Clone, Default)]
pub struct Sample {
    pub cpu: String,
    pub gpu: String,
    pub backend: Option<String>,
    pub linux_path: Option<std::path::PathBuf>,
}
fn command(path: &str, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(path);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd.args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}
pub fn detect() -> Sample {
    let mut s = Sample::default();
    #[cfg(target_arch = "x86_64")]
    for (name, yes) in [
        ("AVX2", std::is_x86_feature_detected!("avx2")),
        ("AVX-512F", std::is_x86_feature_detected!("avx512f")),
        ("BMI2", std::is_x86_feature_detected!("bmi2")),
        ("POPCNT", std::is_x86_feature_detected!("popcnt")),
    ] {
        if yes {
            s.cpu.push_str(name);
            s.cpu.push(' ')
        }
    }
    #[cfg(target_os = "linux")]
    {
        s.linux_path = ["/usr/bin/lc0", "/usr/local/bin/lc0", "/usr/games/lc0"]
            .into_iter()
            .map(std::path::PathBuf::from)
            .find(|p| p.is_file());
    }
    if let Some(row) = nvidia() {
        s.backend = Some(
            if row.contains("RTX") {
                "lc0-cuda12"
            } else {
                "lc0-cudnn"
            }
            .into(),
        );
        s.gpu = row;
    } else {
        #[cfg(windows)]
        if let Some(card) = command(
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
            &[
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "(Get-CimInstance Win32_VideoController).Name -join ', '",
            ],
        ) {
            if is_dml_adapter(&card) {
                s.backend = Some("lc0-dml".into())
            }
            s.gpu = card
        }
        #[cfg(target_os = "linux")]
        {
            let gpus = command("/usr/bin/lspci", &[])
                .map(|cards| {
                    cards
                        .lines()
                        .filter(|l| {
                            l.contains("VGA")
                                || l.contains("3D controller")
                                || l.contains("Display controller")
                        })
                        .collect::<Vec<_>>()
                        .join(", ")
                })
                .unwrap_or_default();
            s.gpu = match amd_stats() {
                Some(stats) if !gpus.is_empty() && is_amd_adapter(&gpus) => {
                    format!("{gpus} · {stats}")
                }
                Some(stats) if gpus.is_empty() => format!("AMD GPU · {stats}"),
                _ => gpus,
            };
        }
    }
    s
}
fn is_amd_adapter(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.contains("amd") || lower.contains("radeon") || lower.contains("advanced micro devices")
}
#[cfg(any(windows, test))]
fn is_dml_adapter(name: &str) -> bool {
    is_amd_adapter(name) || name.to_ascii_lowercase().contains("intel")
}
#[cfg(any(target_os = "linux", test))]
fn parse_amd_sysfs_metrics(
    usage: Option<&str>,
    vram_used: Option<&str>,
    vram_total: Option<&str>,
    temp_milli: Option<&str>,
) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(pct) = usage.and_then(|s| s.trim().parse::<u64>().ok())
        && pct <= 100
    {
        parts.push(format!("{pct}%"));
    }
    if let (Some(used), Some(total)) = (
        vram_used.and_then(|s| s.trim().parse::<u64>().ok()),
        vram_total.and_then(|s| s.trim().parse::<u64>().ok()),
    ) && total >= 1_048_576
    {
        parts.push(format!(
            "VRAM {}/{} MiB",
            used / 1_048_576,
            total / 1_048_576
        ));
    }
    if let Some(milli) = temp_milli.and_then(|s| s.trim().parse::<i64>().ok())
        && (0..140_000).contains(&milli)
    {
        parts.push(format!("{}°C", milli / 1000));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}
#[cfg(target_os = "linux")]
fn amd_stats() -> Option<String> {
    let entries = std::fs::read_dir("/sys/class/drm").ok()?;
    let mut cards: Vec<_> = entries
        .filter_map(Result::ok)
        .filter_map(|e| {
            let name = e.file_name();
            let id = name.to_str()?.strip_prefix("card")?.parse::<u32>().ok()?;
            Some((id, e.path()))
        })
        .collect();
    cards.sort_by_key(|(id, _)| *id);
    let mut best: Option<(u64, String)> = None;
    for (_, path) in cards {
        let device = path.join("device");
        let Ok(vendor) = std::fs::read_to_string(device.join("vendor")) else {
            continue;
        };
        if !vendor.trim().eq_ignore_ascii_case("0x1002") {
            continue;
        }
        let usage = std::fs::read_to_string(device.join("gpu_busy_percent")).ok();
        let vram_used = std::fs::read_to_string(device.join("mem_info_vram_used")).ok();
        let vram_total = std::fs::read_to_string(device.join("mem_info_vram_total")).ok();
        let temp = std::fs::read_dir(device.join("hwmon"))
            .ok()
            .and_then(|mut dirs| {
                dirs.find_map(|d| {
                    let dir = d.ok()?.path();
                    std::fs::read_to_string(dir.join("temp1_input"))
                        .or_else(|_| std::fs::read_to_string(dir.join("temp2_input")))
                        .ok()
                })
            });
        let total_bytes = vram_total
            .as_deref()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let Some(formatted) = parse_amd_sysfs_metrics(
            usage.as_deref(),
            vram_used.as_deref(),
            vram_total.as_deref(),
            temp.as_deref(),
        ) else {
            continue;
        };
        if best.as_ref().is_none_or(|(vram, _)| total_bytes > *vram) {
            best = Some((total_bytes, formatted));
        }
    }
    best.map(|(_, formatted)| formatted)
}
#[cfg(not(target_os = "linux"))]
fn amd_stats() -> Option<String> {
    None
}
fn nvidia() -> Option<String> {
    let exe = if cfg!(windows) {
        r"C:\Windows\System32\nvidia-smi.exe"
    } else {
        "/usr/bin/nvidia-smi"
    };
    let rows = command(
        exe,
        &[
            "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu",
            "--format=csv,noheader,nounits",
        ],
    )?;
    let fields = rows.lines().next()?.split(", ").collect::<Vec<_>>();
    let [name, usage, used, mem, temp] = fields.as_slice() else {
        return None;
    };
    Some(format!(
        "{name} · {usage}% · VRAM {used}/{mem} MiB · {temp}°C"
    ))
}
pub fn monitor() -> String {
    let mut sys = sysinfo::System::new();
    sys.refresh_cpu_usage();
    std::thread::sleep(std::time::Duration::from_millis(250));
    sys.refresh_cpu_usage();
    sys.refresh_memory();
    let mut line = format!(
        "CPU {:.0}% · RAM {:.1}/{:.1} GiB",
        sys.global_cpu_usage(),
        sys.used_memory() as f64 / 1073741824.,
        sys.total_memory() as f64 / 1073741824.
    );
    let sensors = sysinfo::Components::new_with_refreshed_list();
    if let Some(temp) = sensors
        .iter()
        .filter(|s| {
            let name = s.label().to_ascii_lowercase();
            ["cpu", "package", "tctl", "tdie", "coretemp"]
                .iter()
                .any(|key| name.contains(key))
        })
        .map(|s| s.temperature())
        .filter(|v| (0.0..140.).contains(v))
        .max_by(f32::total_cmp)
    {
        line.push_str(&format!(" · CPU {temp:.0}°C"));
    }
    if let Some(card) = nvidia() {
        line.push_str(" · ");
        line.push_str(&card)
    } else if let Some(card) = amd_stats() {
        line.push_str(" · AMD GPU · ");
        line.push_str(&card)
    }
    line
}
pub fn imported(path: &Path) -> Result<Vec<Opening>, gazchess_pgn::Error> {
    let mut book = vec![];
    if path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("fen"))
    {
        if path.metadata().is_ok_and(|m| m.len() <= 2_097_152)
            && let Ok(text) = std::fs::read_to_string(path)
        {
            for (i, line) in text.lines().take(10000).enumerate() {
                if let Ok(g) = crate::Game::from_fen(line.trim())
                    && let Some(o) = Opening::new(&format!("FEN {}", i + 1), g)
                {
                    book.push(o)
                }
            }
        }
    } else {
        gazchess_pgn::scan(path, &AtomicBool::new(false), |i, r| {
            if let Ok(doc) = r {
                let line = doc.mainline();
                if let Some(&node) = line.get(16).or(line.last())
                    && let Ok(g) = doc.game(node)
                    && let Some(o) = Opening::new(
                        doc.tags
                            .get("Opening")
                            .map_or(&format!("PGN {i}"), String::as_str),
                        g,
                    )
                {
                    book.push(o)
                }
            }
        })?;
    }
    Ok(book)
}

#[cfg(test)]
#[test]
fn amd_adapter_detection_and_sysfs_formatting() {
    assert!(is_amd_adapter("AMD Radeon RX 7900 XTX"));
    assert!(is_amd_adapter("Radeon(TM) Graphics"));
    assert!(is_amd_adapter(
        "Advanced Micro Devices, Inc. [AMD/ATI] Navi 31"
    ));
    assert!(is_amd_adapter("amd radeon rx 6700 xt"));
    assert!(!is_amd_adapter("NVIDIA GeForce RTX 4090"));

    assert!(is_dml_adapter("AMD Radeon RX 7800 XT"));
    assert!(is_dml_adapter("Radeon Vega 8"));
    assert!(is_dml_adapter("Intel(R) Arc(TM) A770 Graphics"));
    assert!(!is_dml_adapter("NVIDIA GeForce RTX 4080"));

    assert_eq!(
        parse_amd_sysfs_metrics(
            Some("42\n"),
            Some("2147483648\n"),
            Some("17179869184\n"),
            Some("61000\n"),
        ),
        Some("42% · VRAM 2048/16384 MiB · 61°C".into())
    );
    assert_eq!(
        parse_amd_sysfs_metrics(Some("15"), None, None, Some("55000")),
        Some("15% · 55°C".into())
    );
    assert_eq!(
        parse_amd_sysfs_metrics(Some("bad"), Some("0"), Some("512"), Some("200000")),
        None
    );
}
#[cfg(test)]
#[test]
fn pgn_import_reports_a_file_limit_even_after_valid_openings() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("openings.pgn");
    std::fs::write(&path, "1. e4 *\n").unwrap();
    assert_eq!(imported(&path).unwrap().len(), 1);
    std::fs::write(
        &path,
        format!("1. e4 *\n{}", "invalid *\n".repeat(gazchess_pgn::MAX_GAMES)),
    )
    .unwrap();
    assert_eq!(imported(&path).unwrap_err(), gazchess_pgn::Error::Large);
}
pub fn download(root: &Path) -> Option<Vec<Opening>> {
    use sha2::{Digest, Sha256};
    let mut all = vec![];
    for (letter, sha) in ('a'..='e').zip([
        "3282e4c9155289a29224f9a85fba0decb46efa35c2fa5e39662d2ac48fb0f793",
        "2744a3890879bd9dce79093147fe5b6c3a9d9d42a3388af698e67b6829be1c48",
        "447bbd4b15d68067b150faf12bf66aa14b18582cf80d736aaa7c0081131806ef",
        "1cf4057a8aece94f27bb3f278ad410ee2844831a642364eeceaafa091dbcceda",
        "48c6f6645b031a5937c8386839debab0e2e48837251687ba1afb6369677f8546",
    ]) {
        let url = format!(
            "https://raw.githubusercontent.com/lichess-org/chess-openings/48a8c0e733facfdc9a3723fe882e51ec28014074/{letter}.tsv"
        );
        let text = ureq::get(&url)
            .config()
            .timeout_global(Some(std::time::Duration::from_secs(30)))
            .build()
            .call()
            .ok()?
            .body_mut()
            .with_config()
            .limit(2_097_152)
            .read_to_string()
            .ok()?;
        if hex::encode(Sha256::digest(text.as_bytes())) != sha {
            return None;
        }
        for row in text.lines().skip(1) {
            let mut fields = row.split('\t');
            let name = format!("{} · {}", fields.next()?, fields.next()?);
            if let Some(opening) = Opening::line(&name, fields.next()?) {
                all.push(opening)
            }
        }
    }
    if all.is_empty() {
        return None;
    }
    std::fs::create_dir_all(root).ok()?;
    let mut file = tempfile::NamedTempFile::new_in(root).ok()?;
    serde_json::to_writer(&mut file, &all).ok()?;
    file.persist(root.join("openings.json")).ok()?;
    Some(all)
}
