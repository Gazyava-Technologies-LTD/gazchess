//! A profile persists a small set of normalized piece masks, never screenshots.
use super::{Arc, Calibration, Diagnostics, Draft, Game, Output, Region, board};
use gazchess_settings::Preferences;
use gazchess_vision::{Reading, Recognizer, crop, locate};
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};

pub(super) fn signature(p: &Preferences) -> String {
    format!(
        "{}|{}|{}|{}",
        p.theme, p.board.theme, p.board.pieces, p.board.piece_size
    )
}
pub(super) struct Profile {
    pub id: String,
    pub name: String,
    pub signature: String,
    pub model: Calibration,
}
#[derive(Serialize, Deserialize)]
struct File {
    name: String,
    signature: String,
    masks: Vec<u8>,
}
#[derive(Clone)]
pub(super) struct Frame {
    pub bytes: Arc<Vec<u8>>,
    pub side: usize,
}
#[derive(Clone)]
pub(super) struct Training {
    pub model: Calibration,
    pub original: [char; 64],
    pub signature: String,
    pub verified: bool,
}
impl Training {
    pub fn learn(
        frame: &Frame,
        pieces: [char; 64],
        flipped: bool,
        signature: String,
    ) -> Result<Self, String> {
        let model = Calibration::learn(&frame.bytes, frame.side, pieces, flipped)?;
        let model = Calibration::decode(&model.encode()).ok_or("vision.mismatch")?;
        let mut read = model.check(&frame.bytes, frame.side)?;
        if flipped {
            read.reverse();
        }
        if read != pieces {
            return Err("vision.mismatch".into());
        }
        Ok(Self {
            model,
            original: pieces,
            signature,
            verified: false,
        })
    }
    pub fn verify(
        &self,
        frame: &Frame,
        mut pieces: [char; 64],
        flipped: bool,
    ) -> Result<Vec<usize>, String> {
        if self.original == pieces {
            return Err("vision.control".into());
        }
        if flipped {
            pieces.reverse();
        }
        let read = self.model.check(&frame.bytes, frame.side)?;
        Ok((0..64).filter(|&i| read[i] != pieces[i]).collect())
    }
}
fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_digit())
}
pub(super) fn list(dir: &Path) -> Result<Vec<Profile>, String> {
    let mut profiles = vec![];
    if !dir.exists() {
        return Ok(profiles);
    }
    for entry in fs::read_dir(dir).map_err(|e| e.to_string())?.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json")
            || !entry.file_type().is_ok_and(|f| f.is_file())
            || !entry.metadata().is_ok_and(|m| m.len() <= 1024 * 1024)
        {
            continue;
        }
        let Some(id) = path
            .file_stem()
            .and_then(|s| s.to_str())
            .filter(|s| valid_id(s))
        else {
            continue;
        };
        if let Ok(bytes) = fs::read(path.as_path())
            && let Ok(f) = serde_json::from_slice::<File>(&bytes)
            && let Some(model) = Calibration::decode(&f.masks)
            && !f.name.is_empty()
            && f.name.chars().count() <= 40
            && !f.name.contains(char::is_control)
        {
            profiles.push(Profile {
                id: id.to_string(),
                name: f.name,
                signature: f.signature,
                model,
            });
        }
    }
    profiles.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(profiles)
}
pub(super) fn save(dir: &Path, name: String, training: Training) -> Result<Output, String> {
    if !training.verified {
        return Err("vision.control".into());
    }
    let id = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .to_string();
    let data = serde_json::to_vec(&File {
        name,
        signature: training.signature,
        masks: training.model.encode(),
    })
    .map_err(|e| e.to_string())?;
    fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let mut f = fs::File::create_new(dir.join(format!("{id}.json"))).map_err(|e| e.to_string())?;
    f.write_all(&data)
        .and_then(|_| f.sync_all())
        .map_err(|e| e.to_string())?;
    drop(f);
    Ok(Output::Profiles(list(dir)?, Some(id)))
}
pub(super) fn remove(dir: &Path, id: &str) -> Result<Output, String> {
    if !valid_id(id) {
        return Err("vision.mismatch".into());
    }
    fs::remove_file(dir.join(format!("{id}.json"))).map_err(|e| e.to_string())?;
    Ok(Output::Profiles(list(dir)?, None))
}

pub(super) enum Input {
    Path(PathBuf),
    Bytes(Vec<u8>),
    Screen(crate::Monitor),
}
impl Input {
    fn read(self) -> Result<RgbaImage, String> {
        match self {
            Self::Path(path) => crate::art::read_image(&path, 8192),
            Self::Screen(m) => {
                m.validate()?;
                let (m, pixels) = crate::frames::preview(m)?;
                RgbaImage::from_raw(m.width() as u32, m.height() as u32, pixels)
                    .ok_or("vision.image_error".into())
            }
            Self::Bytes(b) => {
                if b.len() > 32 * 1024 * 1024 {
                    return Err("vision.image_error".into());
                }
                let mut reader = image::ImageReader::new(std::io::Cursor::new(b))
                    .with_guessed_format()
                    .map_err(|e| e.to_string())?;
                let mut limits = image::Limits::default();
                limits.max_image_width = Some(8192);
                limits.max_image_height = Some(8192);
                limits.max_alloc = Some(192 * 1024 * 1024);
                reader.limits(limits);
                reader
                    .decode()
                    .map(|im| im.into_rgba8())
                    .map_err(|e| e.to_string())
            }
        }
    }
    pub fn preview(self) -> Result<Output, String> {
        let image = self.read()?;
        let thumb = image::imageops::thumbnail(
            &image,
            440,
            ((440u64 * image.height() as u64) / (image.width().max(1) as u64)).clamp(1, 600) as u32,
        );
        let (w, h) = thumb.dimensions();
        Ok(Output::Preview(board::to_image(thumb.into_raw(), w, h)))
    }
    pub fn analyze(
        self,
        known: Game,
        threshold: u8,
        calibration: Option<Calibration>,
    ) -> Result<Output, String> {
        let source = match &self {
            Self::Screen(m) => m.source_id(),
            _ => "PNG / JPEG".to_string(),
        };
        let image = self.read()?;
        let (w, h) = (image.width() as usize, image.height() as usize);
        let (x, y, side) = locate(&image, w, h)?;
        let bytes = Arc::new(crop(&image, w, h, (x, y, side)).ok_or("vision.image_error")?);
        let mut reader = Recognizer::new()?;
        reader.set_reference(known.pieces());
        reader.configure(threshold, calibration);
        let started = Instant::now();
        // Keep a known, editable reference for difficult piece sets.
        let reading = reader.read(&bytes, side).unwrap_or_else(|_| Reading {
            pieces: known.pieces(),
            flipped: false,
            uncertain: true,
            marked: vec![],
            confidence: None,
            backend: "FEN",
        });
        let elapsed = started.elapsed();
        let mut guess = known;
        let mut pieces = reading.pieces;
        if reading.flipped {
            pieces.reverse();
        }
        let marked: Vec<_> = reading
            .marked
            .iter()
            .map(|&i| board::index(i, reading.flipped))
            .collect();
        guess.observe(pieces, &marked, true);
        let flipped = reading.flipped;
        let info = Diagnostics {
            source,
            region: Region { x, y, side },
            elapsed,
            reading: reading.clone(),
        };
        let draft = Draft::new(
            reading,
            flipped,
            guess.white_turn(),
            Some(Frame { bytes, side }),
            threshold,
        );
        Ok(Output::Image(Box::new(draft), Box::new(info)))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::{board::Board, theme::Theme};
    use image::{ImageEncoder, codecs::png::PngEncoder};
    fn sample(game: &Game, flipped: bool) -> Frame {
        let mut board = Board::new(game, None, "", Theme::new(false), flipped, 544);
        board.theme.light = 0xe6dcb1;
        board.theme.dark = 0x9a6f53;
        board.set = crate::pieces::Set::builtin("pixel").unwrap();
        let data = board.render();
        let mut bytes = data.as_bytes(0).unwrap().to_vec();
        for p in bytes.as_chunks_mut::<4>().0 {
            p.swap(0, 2);
        }
        Frame {
            bytes: Arc::new(bytes),
            side: 544,
        }
    }
    #[test]
    fn named_profiles_need_a_second_position_and_roundtrip_without_pixels() {
        let dir = tempfile::tempdir().unwrap();
        let mut game = Game::default();
        let first = sample(&game, false);
        let mut t = Training::learn(&first, game.pieces(), false, "pixel".into()).unwrap();
        assert!(t.verify(&first, game.pieces(), false).is_err());
        assert!(save(dir.path(), "Тест".into(), t.clone()).is_err());
        game.record_notation("e4").unwrap();
        let next = sample(&game, true);
        let wrong = t.verify(&next, game.pieces(), false).unwrap();
        assert!(!wrong.is_empty());
        assert!(t.verify(&next, game.pieces(), true).unwrap().is_empty());
        t.verified = true;
        save(dir.path(), "Тест".into(), t).unwrap();
        let loaded = list(dir.path()).unwrap();
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].name, "Тест");
        assert!(loaded[0].model.encode().len() < first.bytes.len() / 16);
        let mut read = loaded[0].model.check(&next.bytes, 544).unwrap();
        read.reverse();
        assert_eq!(read, game.pieces());
        assert!(remove(dir.path(), "../x").is_err());
        remove(dir.path(), &loaded[0].id).unwrap();
        assert!(list(dir.path()).unwrap().is_empty());
    }
    #[test]
    fn single_image_from_file_or_memory_and_multiple_boards() {
        let g = Game::default();
        let frame = sample(&g, false);
        let mut b = vec![];
        PngEncoder::new(&mut b)
            .write_image(&frame.bytes, 544, 544, image::ExtendedColorType::Rgba8)
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Доска.png");
        fs::write(&path, &b).unwrap();
        for input in [Input::Bytes(b), Input::Path(path)] {
            let image = input.read().unwrap();
            assert_eq!(locate(&image, 544, 544).unwrap(), (0, 0, 544));
        }
        let mut two = Vec::new();
        for row in frame.bytes.as_chunks::<{ 544 * 4 }>().0 {
            two.extend(row);
            two.extend([0u8; 64 * 4]);
            two.extend(row);
        }
        assert_eq!(locate(&two, 1152, 544), Err("vision.multiple".into()));
        assert!(Input::Bytes(vec![1, 2, 3]).read().is_err());
    }
}
