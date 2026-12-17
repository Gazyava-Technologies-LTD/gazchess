//! Short, original single-channel sounds. Synthesise only on explicit opt-in.
//! No audio device is opened until the first event. A busy backend may drop
//! events rather than allowing a queue of sounds to build up.
use crate::{Game, preferences};
use gpui::{App, Global};
use std::sync::mpsc::{SyncSender, sync_channel};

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
struct Output(SyncSender<(Cue, u8, bool)>);
impl Global for Output {}
pub(crate) fn install(cx: &mut App) {
    let (tx, rx) = sync_channel(2);
    let _ = std::thread::Builder::new()
        .name("gazchess-audio".into())
        .spawn(move || {
            while let Ok((cue, gain, minimal)) = rx.recv() {
                let samples = pcm(cue, gain, minimal);
                play(&samples);
            }
        });
    cx.set_global(Output(tx));
}
pub(crate) fn emit(cue: Cue, cx: &App) {
    if !cx.has_global::<Output>() {
        return;
    }
    let p = &preferences::current(cx).experience;
    if p.sound
        && p.volume.0 > 0
        && !(cue == Cue::Notice && p.do_not_disturb)
        && !crate::alerts::presenting(cx)
    {
        let _ = cx
            .global::<Output>()
            .0
            .try_send((cue, p.volume.0, p.sound_pack == "minimal"));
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
