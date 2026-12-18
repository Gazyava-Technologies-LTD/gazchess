use crate::{Frame, Placement, Rgb};
use ort::{environment::Environment, session::Session, value::Tensor};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    fs,
    io::Read,
    path::{Path, PathBuf},
    sync::Mutex,
};

pub const VISION_MODEL: &[u8] = include_bytes!("../assets/chess-tiles-v2.onnx");
const LABELS: &[u8; 13] = b".KQRBNPkqrbnp";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Runtime {
    #[default]
    Bundled,
    Profile(PathBuf),
    Disabled,
}

struct RuntimeState<E> {
    selected: Runtime,
    pinned: Option<PathBuf>,
    environment: Option<E>,
}

impl<E> RuntimeState<E> {
    const fn new() -> Self {
        Self {
            selected: Runtime::Bundled,
            pinned: None,
            environment: None,
        }
    }

    fn select(&mut self, runtime: Runtime) -> bool {
        let usable = self
            .pinned
            .as_ref()
            .is_none_or(|path| runtime_path(&runtime).as_ref() == Ok(path));
        self.selected = runtime;
        usable
    }

    fn environment<B: FnOnce() -> Result<E, String>>(
        &mut self,
        path: &Path,
        init: impl FnOnce(&Path) -> Result<B, String>,
    ) -> Result<&E, String> {
        if self.pinned.as_deref().is_some_and(|pinned| pinned != path) {
            return Err("ONNX Runtime · restart".into());
        }
        if self.environment.is_none() {
            let build = init(path)?;
            // ORT pins the dylib when init_from succeeds, before build can fail.
            self.pinned = Some(path.to_owned());
            self.environment = Some(build()?);
        }
        Ok(self.environment.as_ref().unwrap())
    }
}

static RUNTIME: Mutex<RuntimeState<Environment>> = Mutex::new(RuntimeState::new());

fn runtime_path(runtime: &Runtime) -> Result<PathBuf, String> {
    match runtime {
        Runtime::Bundled => bundled_runtime(),
        Runtime::Profile(path) => Ok(path.clone()),
        Runtime::Disabled => Err("Vision".into()),
    }
}

/// Returns false when ORT has already mapped a different version. The
/// application must restart before using a new library in that case.
pub fn select_runtime(runtime: Runtime) -> bool {
    RUNTIME
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .select(runtime)
}

pub fn bundled_runtime() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let name =
        std::env::consts::DLL_PREFIX.to_owned() + "onnxruntime" + std::env::consts::DLL_SUFFIX;
    let dll = exe.with_file_name(&name);
    #[cfg(any(debug_assertions, test))]
    let dll = if dll.is_file() {
        dll
    } else {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("runtime")
            .join(&name)
    };
    Ok(dll)
}

fn valid(bytes: &[u8], sha: &str) -> bool {
    Sha256::digest(bytes)
        .iter()
        .enumerate()
        .all(|(i, b)| u8::from_str_radix(&sha[i * 2..i * 2 + 2], 16) == Ok(*b))
}

fn checked(path: &Path, len: u64, hash: &str) -> Result<(fs::File, Vec<u8>), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || meta.len() != len {
        return Err("Vision · SHA-256".into());
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
        if meta.file_attributes() & 0x400 != 0 {
            return Err("Vision · SHA-256".into());
        }
        options.share_mode(1); // FILE_SHARE_READ, deny replacement until mapped
    }
    let file = options.open(path).map_err(|e| e.to_string())?;
    let mut bytes = Vec::with_capacity(len as usize);
    (&file)
        .take(len + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if !valid(&bytes, hash) {
        return Err("Vision · SHA-256".into());
    }
    Ok((file, bytes))
}

struct Verified {
    path: PathBuf,
    _library: fs::File,
    model: Cow<'static, [u8]>,
}

fn verify(runtime: &Runtime) -> Result<Verified, String> {
    const MODEL_HASH: &str = "883f6a8e639e6d6b6399b3fda0508ad772e3c6f9cefa2e678a13f27b9fa6248d";
    let path = runtime_path(runtime)?;
    let model = match runtime {
        Runtime::Disabled => return Err("Vision".into()),
        Runtime::Bundled => {
            if !valid(VISION_MODEL, MODEL_HASH) {
                return Err("Fenshot · SHA-256".into());
            }
            Cow::Borrowed(VISION_MODEL)
        }
        Runtime::Profile(path) => {
            let file = path.with_file_name("chess-tiles-v2.onnx");
            let (_, bytes) = checked(&file, VISION_MODEL.len() as u64, MODEL_HASH)?;
            Cow::Owned(bytes)
        }
    };
    #[cfg(windows)]
    let library = checked(
        &path,
        20_602_168,
        "348c3d29d6995eee37e3451825eaddb7ea7400be3afda6ca2286b12bc775f042",
    )?
    .0;
    #[cfg(target_os = "linux")]
    let library = {
        checked(
            &path.with_file_name("libonnxruntime_providers_shared.so"),
            14_632,
            "8ef51f6bf2c621fc129f625b22241fa6f9a5870bc08eaf2fdd279169ec40d09a",
        )?;
        checked(
            &path,
            34_824_680,
            "4213d6d8c42ac4754865849cb139d31fc39127db6a326babf90bbc81a6eb52fc",
        )?
        .0
    };
    Ok(Verified {
        path,
        _library: library,
        model,
    })
}

/// Check the model, runtime and platform provider without loading native code.
pub fn verify_runtime(runtime: &Runtime) -> bool {
    verify(runtime).is_ok()
}

pub fn session() -> Result<Session, String> {
    let mut runtime = RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    let verified = verify(&runtime.selected)?;
    let env = runtime.environment(&verified.path, |path| {
        let builder = ort::init_from(path).map_err(|e| format!("ONNX Runtime: {e}"))?;
        Ok(move || {
            builder
                .with_telemetry(false)
                .build()
                .map_err(|e| format!("ONNX Runtime: {e}"))
        })
    })?;
    Session::builder(env)
        .map_err(|e| e.to_string())?
        .with_intra_threads(1)
        .map_err(|e| e.to_string())?
        .commit_from_memory(&verified.model)
        .map_err(|e| format!("Fenshot: {e}"))
}

/// Exercise the actual model, not the trainer's template fallback.
pub fn self_test() -> Result<(), String> {
    let pixels = vec![128; 256 * 256 * 4];
    let frame = Frame::new(&pixels, 256, 256).unwrap();
    let prediction = classify(&mut session()?, &frame, 0.0)?;
    if prediction.pieces != ['.'; 64] || prediction.mean <= 0.9 {
        return Err("Fenshot · inference".into());
    }
    Ok(())
}

fn luma([r, g, b]: Rgb) -> f32 {
    0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32
}

// Bilinear resize directly into the model's 64 x 32 x 32 buffer. Fenshot
// counts tiles from the bottom left, pixels within each tile from the top left.
fn tiles(frame: &Frame<'_>, inset: f32) -> Vec<f32> {
    let scale = (frame.width as f32 - 2.0 * inset) / 256.0;
    let axis: [_; 256] = std::array::from_fn(|i| {
        let pos = (inset + (i as f32 + 0.5) * scale - 0.5).clamp(0.0, (frame.width - 1) as f32);
        let lo = pos as usize;
        (lo, (lo + 1).min(frame.width - 1), pos - lo as f32)
    });
    let mut buffer = vec![0.0; 64 * 1024];
    for (y, &(y0, y1, wy)) in axis.iter().enumerate() {
        for (x, &(x0, x1, wx)) in axis.iter().enumerate() {
            let row = |j| luma(frame.at(x0, j)) * (1.0 - wx) + luma(frame.at(x1, j)) * wx;
            let tile = (7 - y / 32) * 8 + x / 32;
            let index = tile * 1024 + (y % 32) * 32 + x % 32;
            buffer[index] = (row(y0) * (1.0 - wy) + row(y1) * wy) / 255.0;
        }
    }
    buffer
}

pub struct Prediction {
    pub pieces: Placement,
    pub confidence: [f32; 64],
    pub min: f32,
    pub mean: f32,
}

pub fn classify(
    session: &mut Session,
    frame: &Frame<'_>,
    inset: f32,
) -> Result<Prediction, String> {
    let input = Tensor::from_array(([64, 1024], tiles(frame, inset))).map_err(|e| e.to_string())?;
    let output = session
        .run(ort::inputs!["tiles" => input])
        .map_err(|e| e.to_string())?;
    let (shape, probs) = output["probs"]
        .try_extract_tensor::<f32>()
        .map_err(|e| e.to_string())?;
    if **shape != [64, 13] || !probs.iter().all(|n| n.is_finite()) {
        return Err("Некорректный ответ Fenshot.".into());
    }
    let mut pieces = ['.'; 64];
    let mut confidence = [0.; 64];
    let mut min = 1.0_f32;
    let mut total = 0.0;
    for (i, row) in probs.as_chunks::<13>().0.iter().enumerate() {
        let mut best = 0;
        for j in 1..13 {
            if row[j] > row[best] {
                best = j;
            }
        }
        pieces[i ^ 56] = LABELS[best] as char;
        confidence[i ^ 56] = row[best];
        min = min.min(row[best]);
        total += row[best];
    }
    Ok(Prediction {
        confidence,
        pieces,
        min,
        mean: total / 64.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_pins_the_library_even_if_environment_creation_fails() {
        let a = Path::new("runtime-a");
        let b = Path::new("runtime-b");
        let mut state = RuntimeState::new();
        assert_eq!(
            state.environment(a, |_| Ok(|| Err("build".into()))),
            Err("build".into())
        );
        assert!(!state.select(Runtime::Profile(b.into())));
        assert!(
            state
                .environment(b, |_| Ok(|| Ok(2)))
                .unwrap_err()
                .contains("restart")
        );
        assert!(state.select(Runtime::Profile(a.into())));
        assert_eq!(state.environment(a, |_| Ok(|| Ok(1))), Ok(&1));

        let mut state = RuntimeState::new();
        assert_eq!(
            state.environment::<fn() -> Result<i32, String>>(a, |_| Err("init".into())),
            Err("init".into())
        );
        assert!(state.select(Runtime::Profile(b.into())));
        assert_eq!(state.environment(b, |_| Ok(|| Ok(2))), Ok(&2));
    }

    #[test]
    #[ignore = "requires the platform ONNX Runtime installed by the provisioning script"]
    fn onnx_runtime_loads_embedded_model() {
        let pixels = vec![128; 256 * 256 * 4];
        let frame = Frame::new(&pixels, 256, 256).unwrap();
        for _ in 0..2 {
            let prediction = classify(&mut session().unwrap(), &frame, 0.0).unwrap();
            assert_eq!(prediction.pieces, ['.'; 64]);
            assert!(prediction.mean > 0.9);
        }
    }

    #[test]
    fn tile_order_luma_and_clamped_edges() {
        let mut bytes = vec![0; 128 * 128 * 4];
        bytes[..4].copy_from_slice(&[255, 0, 0, 0]);
        bytes[127 * 128 * 4..][..4].copy_from_slice(&[0, 0, 255, 255]);
        let data = tiles(&Frame::new(&bytes, 128, 128).unwrap(), 0.0);
        assert!((data[56 * 1024] - 0.299).abs() < 1e-6);
        assert!((data[31 * 32] - 0.114).abs() < 1e-6);
        assert_eq!(data[0], 0.0);
    }
}
