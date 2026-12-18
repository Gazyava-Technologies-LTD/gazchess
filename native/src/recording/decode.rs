//! Local-only decoding. Keep at most one sampled frame in memory and never
//! create screenshots, thumbnails, or a temporary copy of the input.
use image::{DynamicImage, ImageDecoder, RgbaImage, codecs::jpeg::JpegDecoder};
use std::{
    fs::File,
    io::{self, BufReader, Read, Seek, SeekFrom},
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
        mpsc,
    },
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
    let process = DecoderProcess::spawn(&mut command).map_err(|_| "decoder_error")?;
    read_process(process, progress, Duration::from_secs(60), accept)
}

fn read_process(
    mut process: DecoderProcess,
    progress: &Progress,
    idle_timeout: Duration,
    accept: &mut impl FnMut(u64, &RgbaImage) -> Result,
) -> Result {
    let mut pipe = BufReader::new(process.child.stdout.take().unwrap());
    thread::scope(|scope| {
        let (reader_done, watch_reader) = mpsc::channel::<bool>();
        // A sleeping or wedged decoder cannot prevent cancellation while the
        // reader is blocked waiting for the next byte on stdout.
        let watch = scope.spawn(move || {
            let poll = Duration::from_millis(25);
            let mut last = progress.elapsed.load(Relaxed);
            let mut updated = Instant::now();
            let mut reader_pending = true;
            let exited = loop {
                match process.exited() {
                    Ok(true) => break true,
                    Err(_) => break false,
                    Ok(false) => {}
                }
                let elapsed = progress.elapsed.load(Relaxed);
                if elapsed != last {
                    last = elapsed;
                    updated = Instant::now();
                }
                if progress.cancelled.load(Relaxed) || updated.elapsed() >= idle_timeout {
                    break false;
                }
                if reader_pending {
                    match watch_reader.recv_timeout(poll) {
                        Ok(eof) => {
                            reader_pending = false;
                            if !eof {
                                break false;
                            }
                        }
                        Err(mpsc::RecvTimeoutError::Disconnected) => return false,
                        Err(mpsc::RecvTimeoutError::Timeout) => {}
                    }
                } else {
                    thread::sleep(poll);
                }
            };
            let success = process.terminate().is_ok_and(|status| status.success()) && exited;
            if reader_pending {
                // A descendant can keep stdout open after the decoder exits.
                let _ = watch_reader.recv();
            }
            success
        });
        let result = ppm(&mut pipe, accept);
        let _ = reader_done.send(result.is_ok());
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

struct DecoderProcess {
    child: Child,
    #[cfg(windows)]
    job: Option<std::os::windows::io::OwnedHandle>,
    #[cfg(target_os = "linux")]
    group: Option<i32>,
}

impl DecoderProcess {
    #[cfg(windows)]
    fn spawn(command: &mut Command) -> io::Result<Self> {
        windows_job::spawn(command)
    }

    #[cfg(target_os = "linux")]
    fn spawn(command: &mut Command) -> io::Result<Self> {
        use std::os::unix::process::CommandExt;
        let child = command.process_group(0).spawn()?;
        let group = Some(child.id() as i32);
        Ok(Self { child, group })
    }

    #[cfg(windows)]
    fn exited(&mut self) -> io::Result<bool> {
        self.child.try_wait().map(|status| status.is_some())
    }

    #[cfg(target_os = "linux")]
    fn exited(&mut self) -> io::Result<bool> {
        linux_group::exited(self.child.id())
    }

    fn terminate(&mut self) -> io::Result<ExitStatus> {
        #[cfg(windows)]
        drop(self.job.take());
        #[cfg(target_os = "linux")]
        if let Some(group) = self.group.take() {
            linux_group::kill(group);
        }
        self.child.wait()
    }
}

impl Drop for DecoderProcess {
    fn drop(&mut self) {
        let _ = self.terminate();
    }
}

#[cfg(target_os = "linux")]
mod linux_group {
    use std::io;

    const P_PID: i32 = 1;
    const WNOHANG: i32 = 1;
    const WEXITED: i32 = 4;
    const WNOWAIT: i32 = 0x0100_0000;
    const SIGKILL: i32 = 9;

    #[repr(C, align(8))]
    struct SigInfo {
        signal: i32,
        rest: [i32; 31],
    }

    unsafe extern "C" {
        fn waitid(kind: i32, id: u32, info: *mut SigInfo, options: i32) -> i32;
        fn killpg(group: i32, signal: i32) -> i32;
    }

    pub(super) fn exited(pid: u32) -> io::Result<bool> {
        // Keep the leader's PID reserved until after signaling its process group.
        let mut info = SigInfo {
            signal: 0,
            rest: [0; 31],
        };
        if unsafe { waitid(P_PID, pid, &mut info, WEXITED | WNOHANG | WNOWAIT) } == 0 {
            return Ok(info.signal != 0);
        }
        let error = io::Error::last_os_error();
        if error.kind() == io::ErrorKind::Interrupted {
            Ok(false)
        } else {
            Err(error)
        }
    }

    pub(super) fn kill(group: i32) {
        unsafe { killpg(group, SIGKILL) };
    }
}

#[cfg(windows)]
mod windows_job {
    use super::{Command, DecoderProcess, io};
    use std::{
        ffi::c_void,
        os::windows::{
            io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
            process::CommandExt,
        },
        ptr::null,
    };

    const CREATE_SUSPENDED: u32 = 0x0000_0004;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
    const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
    const THREAD_SUSPEND_RESUME: u32 = 0x0002;
    const THREAD_QUERY_LIMITED_INFORMATION: u32 = 0x0800;

    #[repr(C)]
    #[derive(Default)]
    struct BasicLimits {
        process_time: i64,
        job_time: i64,
        flags: u32,
        min_working_set: usize,
        max_working_set: usize,
        active_processes: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimits {
        basic: BasicLimits,
        io_counters: [u64; 6],
        process_memory: usize,
        job_memory: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ThreadEntry {
        size: u32,
        usage: u32,
        thread_id: u32,
        process_id: u32,
        base_priority: i32,
        delta_priority: i32,
        flags: u32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> RawHandle;
        fn SetInformationJobObject(
            job: RawHandle,
            class: i32,
            info: *const ExtendedLimits,
            size: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
        fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> RawHandle;
        fn Thread32First(snapshot: RawHandle, entry: *mut ThreadEntry) -> i32;
        fn Thread32Next(snapshot: RawHandle, entry: *mut ThreadEntry) -> i32;
        fn OpenThread(access: u32, inherit: i32, thread: u32) -> RawHandle;
        fn GetProcessIdOfThread(thread: RawHandle) -> u32;
        fn ResumeThread(thread: RawHandle) -> u32;
    }

    pub(super) fn spawn(command: &mut Command) -> io::Result<DecoderProcess> {
        let job = owned(unsafe { CreateJobObjectW(null(), null()) })?;
        let limits = ExtendedLimits {
            basic: BasicLimits {
                flags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                ..Default::default()
            },
            ..Default::default()
        };
        if unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                &limits,
                size_of::<ExtendedLimits>() as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        // Assign before the decoder can start a descendant that inherits stdout.
        let mut child = command
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .spawn()?;
        if unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0 {
            let error = io::Error::last_os_error();
            if child.kill().is_ok() {
                let _ = child.wait();
            }
            return Err(error);
        }
        let process = DecoderProcess {
            child,
            job: Some(job),
        };
        resume(process.child.id())?;
        Ok(process)
    }

    fn owned(handle: RawHandle) -> io::Result<OwnedHandle> {
        if handle.is_null() || handle == std::ptr::without_provenance_mut(usize::MAX) {
            return Err(io::Error::last_os_error());
        }
        Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
    }

    fn resume(pid: u32) -> io::Result<()> {
        // std::process retains the process handle and closes the initial thread handle.
        let snapshot = owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) })?;
        let size = size_of::<ThreadEntry>() as u32;
        let mut entry = ThreadEntry {
            size,
            ..Default::default()
        };
        let mut found = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) };
        while found != 0 {
            if entry.size >= 16 && entry.process_id == pid {
                let thread = owned(unsafe {
                    OpenThread(
                        THREAD_QUERY_LIMITED_INFORMATION | THREAD_SUSPEND_RESUME,
                        0,
                        entry.thread_id,
                    )
                })?;
                let thread = thread.as_raw_handle();
                if unsafe { GetProcessIdOfThread(thread) } != pid {
                    return Err(io::Error::other("decoder thread is unavailable"));
                }
                if unsafe { ResumeThread(thread) } == u32::MAX {
                    return Err(io::Error::last_os_error());
                }
                return Ok(());
            }
            entry.size = size;
            found = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) };
        }
        Err(io::Error::last_os_error())
    }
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
            let mut cmd = Command::new("powershell.exe");
            cmd.args([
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
        let process = DecoderProcess::spawn(command.stdout(Stdio::piped())).unwrap();
        let start = Instant::now();
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(80));
                p.cancelled.store(true, Relaxed);
            });
            assert_eq!(
                read_process(process, &p, Duration::from_secs(60), &mut |_, _| panic!()),
                Err("cancelled")
            );
        });
        assert!(start.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn cancellation_ends_the_decoder_tree() {
        check_decoder_tree(false, true, Duration::from_secs(30), Err("cancelled"));
    }

    #[test]
    fn timeout_ends_the_decoder_tree() {
        check_decoder_tree(false, false, Duration::from_secs(3), Err("decoder_error"));
    }

    #[test]
    fn parent_exit_ends_the_decoder_tree_and_preserves_output() {
        check_decoder_tree(true, false, Duration::from_secs(30), Ok(()));
    }

    #[test]
    fn dropping_the_decoder_ends_its_tree() {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let mut process = spawn_decoder_tree(&pid_file, false);
        let mut pipe = process.child.stdout.take().unwrap();
        let frame = b"P6\n1 1\n255\nabc";
        let mut output = [0; 14];
        pipe.read_exact(&mut output).unwrap();
        assert_eq!(&output, frame);
        drop(process);
        assert_descendant_terminated(&pid_file);
        assert_eq!(pipe.read(&mut output).unwrap(), 0);
    }

    fn check_decoder_tree(exit: bool, cancel: bool, timeout: Duration, expected: Result) {
        let dir = tempfile::tempdir().unwrap();
        let pid_file = dir.path().join("pid");
        let progress = Progress::default();
        let process = spawn_decoder_tree(&pid_file, exit);
        let startup = Instant::now();
        while !pid_file.exists() {
            assert!(
                startup.elapsed() < Duration::from_secs(15),
                "decoder fixture did not create its PID file within 15 seconds"
            );
            thread::sleep(Duration::from_millis(10));
        }
        let start = Instant::now();
        let mut frames = 0;
        let result = read_process(process, &progress, timeout, &mut |ms, image| {
            assert_eq!(ms, 0);
            assert_eq!(image.get_pixel(0, 0).0, [b'a', b'b', b'c', 255]);
            frames += 1;
            if cancel {
                progress.cancelled.store(true, Relaxed);
            }
            Ok(())
        });
        assert_eq!(frames, 1);
        assert_eq!(result, expected);
        assert!(
            start.elapsed() < Duration::from_secs(7),
            "stdout stayed open"
        );
        assert_descendant_terminated(&pid_file);
    }

    fn spawn_decoder_tree(pid_file: &Path, exit: bool) -> DecoderProcess {
        #[cfg(windows)]
        let mut command = {
            let mut command = Command::new("powershell.exe");
            command.args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                r#"
                $ErrorActionPreference = 'Stop'
                $info = New-Object System.Diagnostics.ProcessStartInfo
                $info.FileName = "$PSHOME\powershell.exe"
                $info.Arguments = '-NoProfile -NonInteractive -Command "Start-Sleep -Seconds 10"'
                $info.UseShellExecute = $false
                $child = [System.Diagnostics.Process]::Start($info)
                [IO.File]::WriteAllText($env:GAZCHESS_TEST_PID, $child.Id.ToString())
                $out = [Console]::OpenStandardOutput()
                $bytes = [Text.Encoding]::ASCII.GetBytes("P6`n1 1`n255`nabc")
                $out.Write($bytes, 0, $bytes.Length)
                $out.Flush()
                if ($env:GAZCHESS_TEST_EXIT -eq 'no') { $child.WaitForExit() }
                "#,
            ]);
            command
        };
        #[cfg(target_os = "linux")]
        let mut command = {
            let mut command = Command::new("/bin/sh");
            command.args([
                "-c",
                r#"
                sleep 10 &
                child=$!
                printf '%s' "$child" > "$GAZCHESS_TEST_PID"
                printf 'P6\n1 1\n255\nabc'
                if [ "$GAZCHESS_TEST_EXIT" = no ]; then wait "$child"; fi
                "#,
            ]);
            command
        };
        command
            .env("GAZCHESS_TEST_PID", pid_file)
            .env("GAZCHESS_TEST_EXIT", if exit { "yes" } else { "no" })
            .stdin(Stdio::null())
            .stdout(Stdio::piped());
        DecoderProcess::spawn(&mut command).unwrap()
    }

    fn assert_descendant_terminated(pid_file: &Path) {
        let pid = std::fs::read_to_string(pid_file).unwrap().parse().unwrap();
        let grace = Instant::now();
        while descendant_is_alive(pid) {
            assert!(
                grace.elapsed() < Duration::from_secs(2),
                "descendant survived"
            );
            thread::sleep(Duration::from_millis(25));
        }
    }

    #[cfg(target_os = "linux")]
    fn descendant_is_alive(pid: u32) -> bool {
        use std::{fs, io::ErrorKind};
        match fs::read_to_string(format!("/proc/{pid}/stat")) {
            Ok(stat) => !matches!(stat.rsplit_once(") ").unwrap().1.as_bytes()[0], b'Z' | b'X'),
            Err(error) if error.kind() == ErrorKind::NotFound => false,
            Err(error) => panic!("cannot inspect descendant {pid}: {error}"),
        }
    }

    #[cfg(windows)]
    fn descendant_is_alive(pid: u32) -> bool {
        use std::os::windows::io::{FromRawHandle, OwnedHandle, RawHandle};
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> RawHandle;
            fn WaitForSingleObject(handle: RawHandle, millis: u32) -> u32;
        }
        // SYNCHRONIZE lets the test check exit without asking for process control.
        let handle = unsafe { OpenProcess(0x0010_0000, 0, pid) };
        if handle.is_null() {
            assert_eq!(std::io::Error::last_os_error().raw_os_error(), Some(87));
            return false;
        }
        let _owned = unsafe { OwnedHandle::from_raw_handle(handle) };
        match unsafe { WaitForSingleObject(handle, 0) } {
            0 => false,
            258 => true,
            value => panic!("cannot inspect descendant {pid}: {value}"),
        }
    }
}
