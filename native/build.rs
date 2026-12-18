use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn build_info() {
    // HEAD can name a branch, or contain the commit itself in a detached checkout.
    // Ask Git for paths so linked worktrees and packed refs work too.
    for name in ["HEAD", "logs/HEAD", "packed-refs"] {
        if let Some(path) = git(&["rev-parse", "--git-path", name])
            && Path::new(&path).is_file()
        {
            println!("cargo:rerun-if-changed={path}");
        }
    }
    // Watch the nearest existing directory until Git creates the loose ref.
    if let Some(branch) = git(&["symbolic-ref", "-q", "HEAD"])
        && let Some(path) = git(&["rev-parse", "--git-path", &branch])
        && let Some(watch) = Path::new(&path)
            .ancestors()
            .find(|ancestor| ancestor.exists())
    {
        println!("cargo:rerun-if-changed={}", watch.display());
    }
    let commit = git(&["rev-parse", "--short=8", "HEAD"]).unwrap_or_else(|| "—".into());
    println!("cargo:rustc-env=GAZCHESS_COMMIT={commit}");
    println!("cargo:rerun-if-env-changed=GAZCHESS_CHANNEL");
    let channel = match env::var("GAZCHESS_CHANNEL").as_deref() {
        Ok("Nightly") => "Nightly",
        _ => "Stable",
    };
    println!("cargo:rustc-env=GAZCHESS_CHANNEL={channel}");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let build = env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|epoch| time::OffsetDateTime::from_unix_timestamp(epoch.parse().ok()?).ok())
        .unwrap_or_else(time::OffsetDateTime::now_utc);
    println!("cargo:rustc-env=GAZCHESS_DATE={}", build.date());
    println!("cargo:rustc-env=GAZCHESS_YEAR={}", build.year());
}

fn light_wordmark() {
    const SOURCE: &str = "../docs/branding/logo.png";
    println!("cargo:rerun-if-changed={SOURCE}");
    let mut logo = image::open(SOURCE).expect("GazChess wordmark").into_rgba8();
    let (mut left, mut top) = logo.dimensions();
    let (mut right, mut bottom) = (0, 0);
    for (x, y, pixel) in logo.enumerate_pixels_mut() {
        if pixel[3] != 0 {
            left = left.min(x);
            top = top.min(y);
            right = right.max(x + 1);
            bottom = bottom.max(y + 1);
        }
        pixel.0[..3].fill(255);
    }
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    image::imageops::crop_imm(&logo, left, top, right - left, bottom - top)
        .to_image()
        .save(out.join("wordmark.png"))
        .expect("Write light GazChess wordmark");
}

fn main() {
    build_info();
    light_wordmark();
    #[cfg(windows)]
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rerun-if-changed=assets/gazchess.rc");
        println!("cargo:rerun-if-changed=assets/gazchess.ico");
        embed_resource::compile(
            "assets/gazchess.rc",
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_required()
        .expect("Failed to embed the GazChess icon");
    }
}
