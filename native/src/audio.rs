//! Short, original single-channel sounds. Synthesise only on explicit opt-in.
//! No audio device is opened until the first event. A busy backend may drop
//! events rather than allowing a queue of sounds to build up.
use crate::{Game, preferences};
use gpui::{App, Global};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
    mpsc::{Receiver, SyncSender, sync_channel},
};

const RATE: u32 = 22050;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cue {
    Start,
    Move,
    Capture,
    Castle,
    Check,
    Mate,
    End,
    Notice,
}

fn moved(g: &Game) -> Cue {
    if g.is_checkmate() {
        Cue::Mate
    } else if g.outcome().is_some() {
        Cue::End
    } else if g.is_check() {
        Cue::Check
    } else if g.last_was_castle() {
        Cue::Castle
    } else if g.last_was_capture() {
        Cue::Capture
    } else {
        Cue::Move
    }
}
struct Event {
    cue: Cue,
    gain: u8,
    minimal: bool,
    epoch: u64,
}

struct Output {
    sender: SyncSender<Event>,
    gate: Arc<Mute>,
}
impl Global for Output {}

#[derive(Default)]
struct Mute {
    general: AtomicU64,
    notice: AtomicU64,
}

impl Mute {
    fn epoch(&self, cue: Cue) -> &AtomicU64 {
        if cue == Cue::Notice {
            &self.notice
        } else {
            &self.general
        }
    }

    fn set(&self, all: bool, notices: bool) {
        update_mute(&self.general, all);
        update_mute(&self.notice, all || notices);
    }
}

pub(crate) fn install(cx: &mut App) {
    let (tx, rx) = sync_channel(2);
    let gate = Arc::new(Mute::default());
    let worker_gate = Arc::clone(&gate);
    let _ = std::thread::Builder::new()
        .name("gazchess-audio".into())
        .spawn(move || run(rx, &worker_gate, play));
    cx.set_global(Output { sender: tx, gate });
    sync_mute(cx);
    cx.observe_global::<preferences::Active>(|cx| sync_mute(cx))
        .detach();
}

pub(crate) fn sync_mute(cx: &App) {
    let Some(output) = cx.try_global::<Output>() else {
        return;
    };
    let p = &preferences::current(cx).experience;
    output.gate.set(
        !p.sound || p.volume.0 == 0 || crate::alerts::presenting(cx),
        p.do_not_disturb,
    );
}

fn update_mute(epoch: &AtomicU64, mute: bool) {
    let old = epoch.load(Ordering::Relaxed);
    if old & 1 != u64::from(mute) {
        epoch.store(old.wrapping_add(1), Ordering::Release);
    }
}

fn run(rx: Receiver<Event>, mute: &Mute, mut play: impl FnMut(&[i16])) {
    while let Ok(event) = rx.recv() {
        let epoch = mute.epoch(event.cue);
        if event.epoch & 1 != 0 || epoch.load(Ordering::Acquire) != event.epoch {
            continue;
        }
        let samples = pcm(event.cue, event.gain, event.minimal);
        if epoch.load(Ordering::Acquire) == event.epoch {
            play(&samples);
        }
    }
}

pub(crate) fn emit(cue: Cue, cx: &App) {
    let Some(output) = cx.try_global::<Output>() else {
        return;
    };
    let p = &preferences::current(cx).experience;
    let epoch = output.gate.epoch(cue).load(Ordering::Acquire);
    if epoch & 1 == 0
        && p.sound
        && p.volume.0 > 0
        && !(cue == Cue::Notice && p.do_not_disturb)
        && !crate::alerts::presenting(cx)
    {
        let _ = output.sender.try_send(Event {
            cue,
            gain: p.volume.0,
            minimal: p.sound_pack == "minimal",
            epoch,
        });
    }
}
pub(crate) fn movement(g: &Game, cx: &App) {
    if cx.has_global::<Output>() && preferences::current(cx).experience.sound {
        emit(moved(g), cx);
    }
}

fn pcm(cue: Cue, gain: u8, minimal: bool) -> Vec<i16> {
    let notes: &[f32] = match cue {
        Cue::Move => &[392.],
        Cue::Capture => &[220., 156.],
        Cue::Castle => &[294., 392.],
        Cue::Check => &[740.],
        Cue::Mate => &[784., 587., 392.],
        Cue::Start => &[523., 784.],
        Cue::End => &[523., 330.],
        Cue::Notice => &[880., 1047.],
    };
    let length = if minimal { 840 } else { 1480 };
    let mut buffer = Vec::with_capacity(notes.len() * length);
    for freq in notes {
        let pitch = freq * std::f32::consts::TAU / RATE as f32;
        for i in 0..length {
            let time = i as f32 / length as f32;
            let phase = pitch * i as f32;
            let envelope = (time * 24.).min(1.) * (1. - time).powi(3);
            let tone = if minimal {
                phase.sin()
            } else {
                phase.sin() + 0.38 * (phase * 2.83).sin() + 0.13 * (phase * 4.25).sin()
            };
            buffer.push((tone * envelope * gain.min(100) as f32 * 143.) as i16);
        }
    }
    buffer
}

#[cfg(windows)]
fn play(samples: &[i16]) {
    #[link(name = "winmm")]
    unsafe extern "system" {
        fn PlaySoundW(data: *const u8, module: *mut std::ffi::c_void, flags: u32) -> i32;
    }
    let bytes = (samples.len() * 2) as u32;
    let mut wav = Vec::with_capacity(bytes as usize + 44);
    wav.extend(b"RIFF");
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(RATE.to_le_bytes());
    wav.extend((RATE * 2).to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(bytes.to_le_bytes());
    wav.extend(samples.iter().flat_map(|x| x.to_le_bytes()));
    // SND_MEMORY | SND_NODEFAULT. Synchronous on this worker, so the buffer
    // remains live until WinMM returns. No system mixer state is changed.
    unsafe {
        PlaySoundW(wav.as_ptr(), std::ptr::null_mut(), 0x0006);
    }
}

#[cfg(target_os = "linux")]
fn play(samples: &[i16]) {
    use std::{
        ffi::{c_char, c_void},
        ptr::{null, null_mut},
    };
    #[repr(C)]
    struct Format {
        format: i32,
        rate: u32,
        channels: u8,
    }
    type New = unsafe extern "C" fn(
        *const c_char,
        *const c_char,
        i32,
        *const c_char,
        *const c_char,
        *const Format,
        *const c_void,
        *const c_void,
        *mut i32,
    ) -> *mut c_void;
    type Write = unsafe extern "C" fn(*mut c_void, *const c_void, usize, *mut i32) -> i32;
    type Drain = unsafe extern "C" fn(*mut c_void, *mut i32) -> i32;
    type Free = unsafe extern "C" fn(*mut c_void);
    // Dynamically load PulseAudio's simple interface so a silent X11 guest
    // still runs the entire application without an audio server or libpulse.
    unsafe {
        let Ok(lib) = libloading::Library::new("libpulse-simple.so.0") else {
            return;
        };
        let (Ok(new), Ok(write), Ok(drain), Ok(free)) = (
            lib.get::<New>(b"pa_simple_new\0"),
            lib.get::<Write>(b"pa_simple_write\0"),
            lib.get::<Drain>(b"pa_simple_drain\0"),
            lib.get::<Free>(b"pa_simple_free\0"),
        ) else {
            return;
        };
        let spec = Format {
            format: 3,
            rate: RATE,
            channels: 1,
        }; // PA_SAMPLE_S16LE
        let stream = new(
            null(),
            c"GazChess".as_ptr(),
            1,
            null(),
            c"Board".as_ptr(),
            &spec,
            null(),
            null(),
            null_mut(),
        );
        if !stream.is_null() {
            if write(
                stream,
                samples.as_ptr().cast(),
                std::mem::size_of_val(samples),
                null_mut(),
            ) == 0
            {
                drain(stream, null_mut());
            }
            free(stream);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn queued_sound_is_discarded_after_dnd_or_presentation() {
        let timeout = Duration::from_secs(2);
        for cue in [Cue::Notice, Cue::Move] {
            let mute = Mute::default();
            let (tx, rx) = sync_channel(2);
            let (started, playing) = sync_channel(1);
            let (resume, paused) = std::sync::mpsc::channel();
            std::thread::scope(|scope| {
                let mute = &mute;
                let worker = scope.spawn(move || {
                    let mut played = 0;
                    run(rx, mute, |_| {
                        played += 1;
                        if played == 1 {
                            started.send(()).unwrap();
                            paused.recv_timeout(timeout).unwrap();
                        }
                    });
                    played
                });
                let send = || {
                    tx.send(Event {
                        cue,
                        gain: 100,
                        minimal: false,
                        epoch: mute.epoch(cue).load(Ordering::Acquire),
                    })
                    .unwrap();
                };
                send();
                playing.recv_timeout(timeout).unwrap();
                send();
                mute.set(cue == Cue::Move, cue == Cue::Notice);
                send();
                mute.set(false, false);
                resume.send(()).unwrap();
                send();
                drop(tx);
                assert_eq!(worker.join().unwrap(), 2);
            });
        }
    }

    #[test]
    fn sound_packs_are_bounded_and_zero_gain_is_silent() {
        for cue in [
            Cue::Move,
            Cue::Capture,
            Cue::Castle,
            Cue::Check,
            Cue::Mate,
            Cue::Start,
            Cue::End,
            Cue::Notice,
        ] {
            let classic = pcm(cue, 100, false);
            assert!(classic.len() < RATE as usize / 4);
            assert!(classic.iter().any(|&v| v > 100));
            assert!(classic.iter().all(|v| v.unsigned_abs() < 24000));
            assert!(pcm(cue, 60, true).len() < classic.len());
            assert!(pcm(cue, 0, false).iter().all(|&v| v == 0));
        }
    }
    #[test]
    fn distinguishes_special_moves_and_finishes() {
        for (line, want) in [
            ("e4", Cue::Move),
            ("e4 d5 exd5", Cue::Capture),
            ("e4 e5 Nf3 Nc6 Bc4 Bc5 O-O", Cue::Castle),
            ("e4 d5 Bb5+", Cue::Check),
            ("f3 e5 g4 Qh4#", Cue::Mate),
        ] {
            let mut game = Game::default();
            for san in line.split_whitespace() {
                game.record_notation(san).unwrap();
            }
            assert_eq!(moved(&game), want);
        }
    }
}
