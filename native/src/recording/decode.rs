//! Local-only decoding. Keep at most one sampled frame in memory and never
//! create screenshots, thumbnails, or a temporary copy of the input.
use image::{DynamicImage, ImageDecoder, RgbaImage, codecs::jpeg::JpegDecoder};
use std::{
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::Path,
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};

const SAMPLE_MS: u64 = 200;
type Result<T = ()> = std::result::Result<T, &'static str>;

#[derive(Default)]
pub(super) struct Progress {
    pub cancelled: AtomicBool,
    pub elapsed: AtomicU64,
    pub duration: AtomicU64,
}

impl Progress {
    fn check(&self) -> Result {
        if self.cancelled.load(Relaxed) {
            Err("cancelled")
        } else {
            Ok(())
        }
    }
}

pub(super) fn local(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        if !matches!(
            path.components().next(),
            Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        ) {
            return false;
        }
    }
    path.is_absolute() && path.file_name().is_some()
}

pub(super) fn decode(
    path: &Path,
    ffmpeg: Option<&Path>,
    progress: &Progress,
    mut accept: impl FnMut(u64, &RgbaImage) -> Result,
) -> Result {
    progress.check()?;
    if !local(path) || !path.is_file() {
        return Err("input_error");
    }
    let mut sample = |ms, frame: &RgbaImage| {
        progress.check()?;
        progress.elapsed.store(ms, Relaxed);
        accept(ms, frame)
    };
    if let Some(exe) = ffmpeg {
        return external(path, exe, progress, &mut sample);
    }
    let file = File::open(path).map_err(|_| "input_error")?;
    let length = file.metadata().map_err(|_| "input_error")?.len();
    let mut input = BufReader::new(file);
    let mut header = [0; 12];
    input.read_exact(&mut header).map_err(|_| "unsupported")?;
    if &header[..4] != b"RIFF" || &header[8..] != b"AVI " {
        return Err("unsupported");
    }
    let end = number(&header[4..]) + 8;
    // Refuse to silently truncate a multi-RIFF OpenDML recording.
    if end < 12 || end > length {
        return Err("invalid");
    }
    if length > end + 1 {
        return Err("unsupported");
    }
    let mut avi = Avi::default();
    avi.walk(&mut input, 12, end, 0, progress, &mut sample)?;
    if avi.frame == 0 {
        return Err("unsupported");
    }
    Ok(())
}

fn number(bytes: &[u8]) -> u64 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap()).into()
}

#[derive(Default)]
struct Avi {
    streams: u32,
    video: Option<u32>,
    rate: u64,
    scale: u64,
    frame: u64,
    next: u64,
}

impl Avi {
    // RIFF chunk lengths exclude their header and the optional padding byte.
    fn walk(
        &mut self,
        input: &mut (impl Read + Seek),
        mut pos: u64,
        end: u64,
        depth: u8,
        progress: &Progress,
        accept: &mut impl FnMut(u64, &RgbaImage) -> Result,
    ) -> Result {
        if depth > 8 {
            return Err("invalid");
        }
        while pos < end {
            progress.check()?;
            if end - pos < 8 {
                return Err("invalid");
            }
            input.seek(SeekFrom::Start(pos)).map_err(|_| "invalid")?;
            let mut chunk = [0; 8];
            input.read_exact(&mut chunk).map_err(|_| "invalid")?;
            let size = number(&chunk[4..]);
            let start = pos + 8;
            pos = start + size + (size & 1);
            if pos > end {
                return Err("invalid");
            }
            match &chunk[..4] {
                b"LIST" if size >= 4 => {
                    let mut tag = [0; 4];
                    input.read_exact(&mut tag).map_err(|_| "invalid")?;
                    if matches!(&tag, b"hdrl" | b"strl" | b"movi" | b"rec ") {
                        self.walk(input, start + 4, start + size, depth + 1, progress, accept)?;
                    }
                }
                b"strh" if size >= 36 => {
                    let mut stream = [0u8; 36];
                    input.read_exact(&mut stream).map_err(|_| "invalid")?;
                    let index = self.streams;
                    self.streams += 1;
                    if self.video.is_some() || &stream[..4] != b"vids" {
                        continue;
                    }
                    if !stream[4..8].eq_ignore_ascii_case(b"MJPG")
                        && !stream[4..8].eq_ignore_ascii_case(b"JPEG")
                    {
                        return Err("unsupported");
                    }
                    self.video = Some(index);
                    self.scale = number(&stream[20..]);
                    self.rate = number(&stream[24..]);
                    if self.rate == 0 || self.scale == 0 {
                        return Err("invalid");
                    }
                    progress
                        .duration
                        .store(self.time(number(&stream[32..])), Relaxed);
                }
                [a @ b'0'..=b'9', b @ b'0'..=b'9', b'd', b'c' | b'b']
                    if self.video == Some(u32::from((a - b'0') * 10 + (b - b'0'))) =>
                {
                    let ms = self.time(self.frame);
                    self.frame += 1;
                    if size == 0 || ms < self.next {
                        continue;
                    }
                    self.next = ms.saturating_add(SAMPLE_MS);
                    if size > 32 * 1024 * 1024 {
                        return Err("invalid");
                    }
                    let decoder = JpegDecoder::new(BufReader::new(input.take(size)))
                        .map_err(|_| "invalid")?;
                    let (w, h) = decoder.dimensions();
                    if u64::from(w) * u64::from(h) > 16_777_216 {
                        return Err("invalid");
                    }
                    let pixels = DynamicImage::from_decoder(decoder)
                        .map_err(|_| "invalid")?
                        .into_rgba8();
                    accept(ms, &pixels)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn time(&self, n: u64) -> u64 {
        n.saturating_mul(1000).saturating_mul(self.scale) / self.rate
    }
}

fn format(path: &Path) -> Option<&'static str> {
    Some(
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "mov" | "mp4" | "m4v" => "mov",
            "webm" | "mkv" => "matroska",
            "avi" => "avi",
            "wmv" | "asf" => "asf",
            "ts" | "mts" | "m2ts" => "mpegts",
            "mpg" | "mpeg" => "mpeg",
            "flv" => "flv",
            "ogv" => "ogg",
            "mjpeg" | "mjpg" => "mjpeg",
            _ => return None,
        },
    )
}

fn external(
    file: &Path,
    exe: &Path,
    progress: &Progress,
    accept: &mut impl FnMut(u64, &RgbaImage) -> Result,
) -> Result {
    if !local(exe) || !exe.is_file() || exe == file {
        return Err("decoder_error");
    }
    #[cfg(windows)]
    if !exe
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
    {
        return Err("decoder_error");
    }
    // Select a concrete video demuxer. Playlists, network protocols,
    // auto-discovered streams and shell expansion are never enabled.
    let mut command = Command::new(exe);
    command
        .args([
            "-nostdin",
            "-hide_banner",
            "-loglevel",
            "error",
            "-max_alloc",
            "268435456",
            "-protocol_whitelist",
            "file",
            "-f",
            format(file).ok_or("format_error")?,
            "-threads",
            "2",
            "-i",
        ])
        .arg(file)
        .args([
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-vf",
            r"fps=5,scale=w=min(1280\,iw):h=min(1280\,ih):force_original_aspect_ratio=decrease",
            "-f",
            "image2pipe",
            "-c:v",
            "ppm",
            "pipe:1",
        ])
        .env_remove("FFREPORT")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let child = command.spawn().map_err(|_| "decoder_error")?;
    read_process(child, progress, accept)
}

fn read_process(
    mut child: std::process::Child,
    progress: &Progress,
    accept: &mut impl FnMut(u64, &RgbaImage) -> Result,
) -> Result {
    let mut pipe = BufReader::new(child.stdout.take().unwrap());
    let done = AtomicBool::new(false);
    thread::scope(|scope| {
        // A sleeping or wedged decoder cannot prevent cancellation while the
        // reader is blocked waiting for the next byte on stdout.
        let watch = scope.spawn(|| {
            let mut last = progress.elapsed.load(Relaxed);
            let mut updated = Instant::now();
            loop {
                if let Ok(Some(status)) = child.try_wait() {
                    return status.success();
                }
                let elapsed = progress.elapsed.load(Relaxed);
                if elapsed != last {
                    last = elapsed;
                    updated = Instant::now();
                }
                if progress.cancelled.load(Relaxed)
                    || done.load(Relaxed)
                    || updated.elapsed() > Duration::from_secs(60)
                {
                    let _ = child.kill();
                    return child.wait().is_ok_and(|s| s.success());
                }
                thread::sleep(Duration::from_millis(25));
            }
        });
        let result = ppm(&mut pipe, accept);
        if result.is_err() {
            done.store(true, Relaxed);
        }
        let success = watch.join().unwrap_or(false);
        progress.check()?;
        result?;
        if success {
            Ok(())
        } else {
            Err("decoder_error")
        }
    })
}

fn ppm(reader: &mut impl Read, accept: &mut impl FnMut(u64, &RgbaImage) -> Result) -> Result {
    let mut frames = 0u64;
    loop {
        let mut magic = [0; 1];
        if reader.read(&mut magic).map_err(|_| "decoder_error")? == 0 {
            return if frames > 0 {
                Ok(())
            } else {
                Err("decoder_error")
            };
        }
        let mut header = Vec::new();
        let mut lines = 0;
        while lines < 3 {
            let mut ch = [0; 1];
            reader.read_exact(&mut ch).map_err(|_| "decoder_error")?;
            if header.len() >= 48 {
                return Err("decoder_error");
            }
            lines += usize::from(ch[0] == b'\n');
            header.push(ch[0]);
        }
        let mut parts = std::str::from_utf8(&header)
            .map_err(|_| "decoder_error")?
            .split_ascii_whitespace();
        if magic[0] != b'P' || parts.next() != Some("6") {
            return Err("decoder_error");
        }
        let dimension = |s: Option<&str>| {
            s.and_then(|v| v.parse::<u32>().ok())
                .filter(|n| (1..=1280).contains(n))
                .ok_or("decoder_error")
        };
        let w = dimension(parts.next())?;
        let h = dimension(parts.next())?;
        if parts.next() != Some("255") || parts.next().is_some() {
            return Err("decoder_error");
        }
        let mut input = image::RgbImage::new(w, h);
        reader.read_exact(&mut input).map_err(|_| "decoder_error")?;
        accept(
            frames * SAMPLE_MS,
            &DynamicImage::ImageRgb8(input).into_rgba8(),
        )?;
        frames += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoder_output_is_bounded_and_timed_without_intermediate_files() {
        let mut data =
            &b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06P6\n2 1\n255\n\x07\x08\x09\x0a\x0b\x0c"[..];
        let mut frames = vec![];
        ppm(&mut data, &mut |time, image| {
            frames.push((time, image.get_pixel(0, 0).0));
            Ok(())
        })
        .unwrap();
        assert_eq!(frames, [(0, [1, 2, 3, 255]), (200, [7, 8, 9, 255])]);
        for mut bad in [
            &b"P6\n10000 1\n255\n"[..],
            &b"P6\n2 1\n255\n\x01"[..],
            &b"P6\n1 1\n0\n"[..],
        ] {
            assert!(ppm(&mut bad, &mut |_, _| panic!()).is_err());
        }
        assert_eq!(format(Path::new("x.Mp4")), Some("mov"));
        assert_eq!(format(Path::new("playlist.m3u8")), None);
    }

    #[test]
    fn cancellation_interrupts_a_silent_process_and_reaps_it() {
        #[cfg(windows)]
        let mut command = {
            use std::os::windows::process::CommandExt;
            let mut cmd = Command::new("powershell.exe");
            cmd.creation_flags(0x08000000).args([
                "-NonInteractive",
                "-NoProfile",
                "-Command",
                "Start-Sleep -Seconds 30",
            ]);
            cmd
        };
        #[cfg(not(windows))]
        let mut command = {
            let mut cmd = Command::new("sleep");
            cmd.arg("30");
            cmd
        };
        let p = Progress::default();
        let child = command.stdout(Stdio::piped()).spawn().unwrap();
        let start = Instant::now();
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(80));
                p.cancelled.store(true, Relaxed);
            });
            assert_eq!(
                read_process(child, &p, &mut |_, _| panic!()),
                Err("cancelled")
            );
        });
        assert!(start.elapsed() < Duration::from_secs(5));
    }
}
