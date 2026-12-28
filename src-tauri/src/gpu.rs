//! Optional GPU offload planning with a hard VRAM budget.
//!
//! Everything in this module is pure arithmetic over the GGUF header and
//! environment variables, so the budget logic is unit-testable without a GPU.
//! The planner never returns a plan above [`HARD_LIMIT_MIB`].
//!
//! GPU offload is experimental and disabled by default. It is only compiled in
//! with the `cuda` Cargo feature and only enabled at runtime when
//! `CYBERVOICE_GPU=auto` is set. Any failure falls back to CPU.

use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};

/// Absolute ceiling for every GPU allocation made by CyberVoice.
pub const HARD_LIMIT_MIB: u64 = 1024;
/// Working budget used by `auto` mode.
pub const PREFERRED_LIMIT_MIB: u64 = 768;
/// CUDA context, cuBLAS workspace and driver buffers that are not model weights.
pub const FIXED_OVERHEAD_MIB: u64 = 256;
/// Offloading fewer layers than this is not worth the memory.
pub const MIN_LAYERS: u32 = 4;
/// Context window used by the translator. Must match `translation::WINDOW`.
pub const CONTEXT_TOKENS: u64 = 2048;

const MIB: u64 = 1024 * 1024;

static ACTIVE: AtomicBool = AtomicBool::new(false);

/// True only when the translator actually loaded with at least one GPU layer.
pub fn active() -> bool {
    ACTIVE.load(SeqCst)
}

pub fn set_active(value: bool) {
    ACTIVE.store(value, SeqCst);
}

/// Human readable backend label for the settings window.
pub fn label() -> &'static str {
    if active() { "CPU + GPU" } else { "CPU" }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub layers: u32,
    pub estimated_mib: u64,
}

impl Plan {
    pub const CPU: Plan = Plan {
        layers: 0,
        estimated_mib: 0,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ModelShape {
    pub layers: u32,
    pub embedding: u32,
    pub heads: u32,
    pub kv_heads: u32,
}

impl ModelShape {
    /// KV cache bytes for one layer at `tokens` context, f16 K and V.
    pub fn kv_bytes_per_layer(&self, tokens: u64) -> u64 {
        let heads = self.kv_heads.max(1) as u64;
        let dim = (self.embedding / self.heads.max(1)) as u64;
        2 * tokens * heads * dim * 2
    }
}

/// Conservative offload plan. `budget_mib` is clamped to [`HARD_LIMIT_MIB`].
pub fn plan(model_bytes: u64, shape: ModelShape, budget_mib: u64) -> Plan {
    let budget = budget_mib.min(HARD_LIMIT_MIB);
    if shape.layers == 0 || budget <= FIXED_OVERHEAD_MIB {
        return Plan::CPU;
    }
    let weights = model_bytes / shape.layers as u64;
    let per_layer = weights.saturating_add(shape.kv_bytes_per_layer(CONTEXT_TOKENS));
    if per_layer == 0 {
        return Plan::CPU;
    }
    let available = (budget - FIXED_OVERHEAD_MIB) * MIB;
    let layers = (available / per_layer).min(shape.layers as u64) as u32;
    if layers < MIN_LAYERS {
        return Plan::CPU;
    }
    let bytes = FIXED_OVERHEAD_MIB * MIB + per_layer * layers as u64;
    Plan {
        layers,
        estimated_mib: bytes.div_ceil(MIB),
    }
}

/// Plan for the translator model. Returns [`Plan::CPU`] unless the `cuda`
/// feature is compiled in and `CYBERVOICE_GPU=auto` is set.
pub fn translation_plan(model: &Path) -> Plan {
    if !cfg!(feature = "cuda") {
        return Plan::CPU;
    }
    let auto = std::env::var("CYBERVOICE_GPU")
        .map(|v| v.eq_ignore_ascii_case("auto"))
        .unwrap_or(false);
    if !auto {
        return Plan::CPU;
    }
    let Some(shape) = read_shape(model) else {
        return Plan::CPU;
    };
    let Ok(bytes) = std::fs::metadata(model).map(|m| m.len()) else {
        return Plan::CPU;
    };
    plan(bytes, shape, PREFERRED_LIMIT_MIB)
}

struct Cursor<R: Read> {
    reader: R,
}

impl<R: Read> Cursor<R> {
    fn u32(&mut self) -> Option<u32> {
        let mut b = [0u8; 4];
        self.reader.read_exact(&mut b).ok()?;
        Some(u32::from_le_bytes(b))
    }

    fn u64(&mut self) -> Option<u64> {
        let mut b = [0u8; 8];
        self.reader.read_exact(&mut b).ok()?;
        Some(u64::from_le_bytes(b))
    }

    fn string(&mut self) -> Option<String> {
        let len = self.u64()?;
        if len > 1 << 20 {
            return None;
        }
        let mut b = vec![0u8; len as usize];
        self.reader.read_exact(&mut b).ok()?;
        String::from_utf8(b).ok()
    }

    fn skip(&mut self, len: u64) -> Option<()> {
        std::io::copy(&mut self.reader.by_ref().take(len), &mut std::io::sink()).ok()?;
        Some(())
    }
}

fn skip_value<R: Read>(c: &mut Cursor<R>, ty: u32) -> Option<()> {
    match ty {
        0 | 1 | 7 => c.skip(1),
        2 | 3 => c.skip(2),
        4 | 5 | 6 => c.skip(4),
        8 => {
            let len = c.u64()?;
            c.skip(len)
        }
        9 => {
            let element = c.u32()?;
            let count = c.u64()?;
            for _ in 0..count {
                skip_value(c, element)?;
            }
            Some(())
        }
        10 | 11 | 12 => c.skip(8),
        _ => None,
    }
}

fn read_u32_value<R: Read>(c: &mut Cursor<R>, ty: u32) -> Option<u32> {
    match ty {
        0 => {
            let mut b = [0u8; 1];
            c.reader.read_exact(&mut b).ok()?;
            Some(b[0] as u32)
        }
        2 => {
            let mut b = [0u8; 2];
            c.reader.read_exact(&mut b).ok()?;
            Some(u16::from_le_bytes(b) as u32)
        }
        4 => c.u32(),
        10 => c.u64().map(|v| v as u32),
        9 => {
            let element = c.u32()?;
            let count = c.u64()?;
            if count > 4096 {
                return None;
            }
            let mut max = 0u32;
            for _ in 0..count {
                max = max.max(read_u32_value(c, element)?);
            }
            Some(max)
        }
        _ => None,
    }
}

/// Read the layer geometry from a GGUF header. Returns `None` for anything
/// unexpected so the caller stays on CPU.
pub fn read_shape(path: &Path) -> Option<ModelShape> {
    let file = std::fs::File::open(path).ok()?;
    let mut c = Cursor {
        reader: std::io::BufReader::new(file),
    };
    let mut magic = [0u8; 4];
    c.reader.read_exact(&mut magic).ok()?;
    if &magic != b"GGUF" {
        return None;
    }
    let version = c.u32()?;
    if !(1..=3).contains(&version) {
        return None;
    }
    let _tensors = c.u64()?;
    let count = c.u64()?;
    if count > 1_000_000 {
        return None;
    }
    let mut shape = ModelShape::default();
    for _ in 0..count {
        let key = c.string()?;
        let ty = c.u32()?;
        match key.as_str() {
            "llama.block_count" => shape.layers = read_u32_value(&mut c, ty)?,
            "llama.embedding_length" => shape.embedding = read_u32_value(&mut c, ty)?,
            "llama.attention.head_count" => shape.heads = read_u32_value(&mut c, ty)?,
            "llama.attention.head_count_kv" => shape.kv_heads = read_u32_value(&mut c, ty)?,
            _ => skip_value(&mut c, ty)?,
        }
    }
    (shape.layers > 0 && shape.embedding > 0 && shape.heads > 0).then_some(shape)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn shape() -> ModelShape {
        ModelShape {
            layers: 28,
            embedding: 2048,
            heads: 16,
            kv_heads: 8,
        }
    }

    #[test]
    fn kv_cache_matches_f16_k_and_v() {
        // 2 (K,V) * 2048 tokens * 8 kv heads * 128 dim * 2 bytes
        assert_eq!(shape().kv_bytes_per_layer(2048), 16_777_216);
    }

    #[test]
    fn budget_is_never_exceeded() {
        let model = 1_900_000_000u64;
        for budget in [0, 128, 256, 512, 768, 1024, 4096, u64::MAX] {
            let p = plan(model, shape(), budget);
            assert!(
                p.estimated_mib <= HARD_LIMIT_MIB,
                "budget {budget} produced {} MiB",
                p.estimated_mib
            );
            assert!(p.layers <= shape().layers);
        }
    }

    #[test]
    fn tiny_budgets_stay_on_cpu() {
        assert_eq!(plan(1_900_000_000, shape(), 0), Plan::CPU);
        assert_eq!(plan(1_900_000_000, shape(), FIXED_OVERHEAD_MIB), Plan::CPU);
        assert_eq!(plan(1_900_000_000, shape(), 300), Plan::CPU);
    }

    #[test]
    fn partial_offload_fits_the_preferred_budget() {
        let p = plan(1_900_000_000, shape(), PREFERRED_LIMIT_MIB);
        assert!(p.layers >= MIN_LAYERS, "expected a usable plan, got {p:?}");
        assert!(p.layers < shape().layers, "must stay a partial offload");
        assert!(p.estimated_mib <= PREFERRED_LIMIT_MIB);
    }

    #[test]
    fn unknown_shape_stays_on_cpu() {
        assert_eq!(plan(1_900_000_000, ModelShape::default(), 1024), Plan::CPU);
    }

    fn gguf(entries: &[(&str, u32, Vec<u8>)]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"GGUF");
        out.extend_from_slice(&3u32.to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        out.extend_from_slice(&(entries.len() as u64).to_le_bytes());
        for (key, ty, value) in entries {
            out.extend_from_slice(&(key.len() as u64).to_le_bytes());
            out.extend_from_slice(key.as_bytes());
            out.extend_from_slice(&ty.to_le_bytes());
            out.extend_from_slice(value);
        }
        out
    }

    fn u32_value(v: u32) -> Vec<u8> {
        v.to_le_bytes().to_vec()
    }

    fn string_value(s: &str) -> Vec<u8> {
        let mut out = (s.len() as u64).to_le_bytes().to_vec();
        out.extend_from_slice(s.as_bytes());
        out
    }

    fn array_u32(values: &[u32]) -> Vec<u8> {
        let mut out = 4u32.to_le_bytes().to_vec();
        out.extend_from_slice(&(values.len() as u64).to_le_bytes());
        for v in values {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out
    }

    #[test]
    fn reads_gguf_metadata_and_skips_unknown_values() {
        let bytes = gguf(&[
            ("general.name", 8, string_value("hy-mt3")),
            ("llama.block_count", 4, u32_value(28)),
            ("llama.embedding_length", 4, u32_value(2048)),
            ("llama.attention.head_count", 4, u32_value(16)),
            ("llama.attention.head_count_kv", 9, array_u32(&[8, 8])),
            ("tokenizer.ggml.tokens", 9, array_u32(&[1, 2, 3])),
        ]);
        let path = std::env::temp_dir().join("cybervoice-gpu-shape.gguf");
        std::fs::File::create(&path)
            .and_then(|mut f| f.write_all(&bytes))
            .unwrap();
        let parsed = read_shape(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(parsed, shape());
    }

    #[test]
    fn rejects_foreign_files() {
        let path = std::env::temp_dir().join("cybervoice-gpu-bad.gguf");
        std::fs::File::create(&path)
            .and_then(|mut f| f.write_all(b"not a gguf file"))
            .unwrap();
        assert!(read_shape(&path).is_none());
        let _ = std::fs::remove_file(&path);
        assert!(read_shape(Path::new("definitely-missing.gguf")).is_none());
    }
}
