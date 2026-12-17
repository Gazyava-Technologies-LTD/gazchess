use crate::{Frame, Placement, Rgb};
use ort::{environment::Environment, session::Session, value::Tensor};
use std::sync::OnceLock;

const MODEL: &[u8] = include_bytes!("../assets/chess-tiles-v2.onnx");
const LABELS: &[u8; 13] = b".KQRBNPkqrbnp";

fn environment() -> Result<Environment, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let name =
        std::env::consts::DLL_PREFIX.to_owned() + "onnxruntime" + std::env::consts::DLL_SUFFIX;
    let dll = exe.with_file_name(&name);
    #[cfg(target_os = "macos")]
    let dll = match exe.parent().and_then(|dir| dir.parent()) {
        Some(contents) if contents.ends_with("Contents") => contents.join("Frameworks").join(&name),
        _ => dll,
    };
    #[cfg(any(debug_assertions, test))]
    let dll = if dll.is_file() {
        dll
    } else {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("runtime")
            .join(&name)
    };
    if !dll.is_file() {
        return Err(format!("Не найден {name}. Проверь комплект GazChess."));
    }
    ort::init_from(dll)
        .map_err(|e| format!("ONNX Runtime: {e}"))?
        .with_telemetry(false)
        .build()
        .map_err(|e| format!("ONNX Runtime: {e}"))
}

pub fn session() -> Result<Session, String> {
    // ORT permits only one environment per process, including after a restart
    // of the capture worker. Keep the much larger session local to the worker.
    static ENV: OnceLock<Result<Environment, String>> = OnceLock::new();
    let env = ENV
        .get_or_init(environment)
        .as_ref()
        .map_err(Clone::clone)?;
    Session::builder(env)
        .map_err(|e| e.to_string())?
        .with_intra_threads(1)
        .map_err(|e| e.to_string())?
        .commit_from_memory(MODEL)
        .map_err(|e| format!("Fenshot: {e}"))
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
        min = min.min(row[best]);
        total += row[best];
    }
    Ok(Prediction {
        pieces,
        min,
        mean: total / 64.0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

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
