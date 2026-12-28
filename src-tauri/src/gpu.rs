//! Estimates for Hy-MT3. The cap applies to plans, not to driver allocations.
use std::io::Read;
use std::path::Path;
pub const HARD_LIMIT_MIB: u64 = 1024;
pub const PREFERRED_LIMIT_MIB: u64 = 768;
pub const FIXED_OVERHEAD_MIB: u64 = 384;
pub const MIN_LAYERS: u32 = 2;
pub const CONTEXT_TOKENS: u64 = 2048;
pub(crate) const MIB: u64 = 1024 * 1024;
mod client;
pub use client::{Mode, Settings, Status, available, label, status};
pub(crate) use client::{Worker, fallback};
#[cfg(all(windows, feature = "cuda"))]
mod worker;
#[cfg(all(windows, feature = "cuda"))]
pub use worker::run;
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
        tokens
            .saturating_mul(4)
            .saturating_mul(heads)
            .saturating_mul(dim)
    }
}

/// Conservative offload plan. `budget_mib` is clamped to [`HARD_LIMIT_MIB`].
pub fn plan(model_bytes: u64, shape: ModelShape, budget_mib: u64) -> Plan {
    let budget = budget_mib.min(HARD_LIMIT_MIB);
    if model_bytes == 0
        || !(1..=512).contains(&shape.layers)
        || shape.heads == 0
        || shape.kv_heads == 0
        || shape.kv_heads > shape.heads
        || shape.embedding == 0
        || !shape.embedding.is_multiple_of(shape.heads)
        || budget <= FIXED_OVERHEAD_MIB
    {
        return Plan::CPU;
    }
    let weights = model_bytes.div_ceil(shape.layers as u64);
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
        (std::io::copy(&mut self.reader.by_ref().take(len), &mut std::io::sink()).ok()? == len)
            .then_some(())
    }
}

fn skip_value<R: Read>(c: &mut Cursor<R>, ty: u32) -> Option<()> {
    match ty {
        0 | 1 | 7 => c.skip(1),
        2..=3 => c.skip(2),
        4..=6 => c.skip(4),
        8 => {
            let len = c.u64()?;
            c.skip(len)
        }
        9 => {
            let element = c.u32()?;
            let count = c.u64()?;
            if element == 9 || count > 2_000_000 {
                return None;
            }
            for _ in 0..count {
                skip_value(c, element)?;
            }
            Some(())
        }
        10..=12 => c.skip(8),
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
        10 => c.u64()?.try_into().ok(),
        9 => {
            let element = c.u32()?;
            let count = c.u64()?;
            if element == 9 || count > 4096 {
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
        reader: std::io::BufReader::new(file.take(32 * MIB)),
    };
    let mut magic = [0u8; 4];
    c.reader.read_exact(&mut magic).ok()?;
    if &magic != b"GGUF" {
        return None;
    }
    let version = c.u32()?;
    if !(2..=3).contains(&version) {
        return None;
    }
    let _tensors = c.u64()?;
    let count = c.u64()?;
    if count > 1_000_000 {
        return None;
    }
    let mut llama = ModelShape::default();
    let mut hy = ModelShape::default();
    let mut arch = None;
    for _ in 0..count {
        let key = c.string()?;
        let ty = c.u32()?;
        if key == "general.architecture" && ty == 8 {
            arch = Some(c.string()?);
            continue;
        }
        let (shape, suffix) = if let Some(k) = key.strip_prefix("hunyuan-dense.") {
            (&mut hy, k)
        } else if let Some(k) = key.strip_prefix("llama.") {
            (&mut llama, k)
        } else {
            skip_value(&mut c, ty)?;
            continue;
        };
        match suffix {
            "block_count" => shape.layers = read_u32_value(&mut c, ty)?,
            "embedding_length" => shape.embedding = read_u32_value(&mut c, ty)?,
            "attention.head_count" => shape.heads = read_u32_value(&mut c, ty)?,
            "attention.head_count_kv" => shape.kv_heads = read_u32_value(&mut c, ty)?,
            _ => skip_value(&mut c, ty)?,
        }
        if shape.layers > 0
            && shape.embedding > 0
            && shape.heads > 0
            && shape.kv_heads > 0
            && let Some(name) = arch.as_deref()
        {
            return match name {
                "hunyuan-dense" if hy.kv_heads > 0 => Some(hy),
                "llama" if llama.kv_heads > 0 => Some(llama),
                _ => None,
            };
        }
    }
    (arch.is_none()
        && llama.layers > 0
        && llama.embedding > 0
        && llama.heads > 0
        && llama.kv_heads > 0)
        .then_some(llama)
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
        // 2 (K,V) * 2048 tokens * 8 kv heads * 128 dim * 2 bytes = 8 MiB
        assert_eq!(shape().kv_bytes_per_layer(2048), 8_388_608);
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
    fn pinned_hy_mt3_uses_hunyuan_dense_keys() {
        let bytes = gguf(&[
            ("general.architecture", 8, string_value("hunyuan-dense")),
            ("hunyuan-dense.block_count", 4, u32_value(32)),
            ("hunyuan-dense.embedding_length", 4, u32_value(2048)),
            ("hunyuan-dense.attention.head_count", 4, u32_value(16)),
            ("hunyuan-dense.attention.head_count_kv", 4, u32_value(4)),
        ]);
        let path = std::env::temp_dir().join(format!("cv-hy-{}.gguf", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let shape = read_shape(&path).unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!(shape.kv_bytes_per_layer(2048), 4 * MIB);
        assert!(plan(1_950_000_000, shape, 768).layers >= 2);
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

#[cfg(test)]
mod limits {
    use super::*;
    #[test]
    fn invalid_geometry_and_overflow_do_not_select_gpu() {
        let mut shape = ModelShape {
            layers: 32,
            embedding: 2048,
            heads: 16,
            kv_heads: 4,
        };
        assert_eq!(plan(u64::MAX, shape, 1024), Plan::CPU);
        assert_eq!(plan(0, shape, 1024), Plan::CPU);
        assert_eq!(shape.kv_bytes_per_layer(u64::MAX), u64::MAX);
        shape.kv_heads = 0;
        assert_eq!(plan(1, shape, 1024), Plan::CPU);
    }
}
