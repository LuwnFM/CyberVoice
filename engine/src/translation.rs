use super::Result;
use crate::send;
use cv_mt::Message;
use llama_cpp_2::{
    context::{LlamaContext, params::LlamaContextParams},
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{LlamaModel, params::LlamaModelParams},
    sampling::LlamaSampler,
    token::LlamaToken,
};
use std::num::NonZeroU32;
use std::{
    io::{self, BufRead},
    path::Path,
};
const WINDOW: usize = cv_mt::CONTEXT_TOKENS as usize;
const OUTPUT: usize = 384;
use std::sync::OnceLock;
static BACKEND: OnceLock<Result<LlamaBackend>> = OnceLock::new();

pub(crate) fn backend() -> Result<&'static LlamaBackend> {
    BACKEND
        .get_or_init(|| {
            let mut b = LlamaBackend::init().map_err(|e| e.to_string())?;
            b.void_logs();
            Ok(b)
        })
        .as_ref()
        .map_err(Clone::clone)
}

// The child owns one model, context and batch. Only CPU may stream partial
// answers. CUDA must finish successfully before a fallback can be ruled out.
pub fn serve(
    root: &Path,
    gpu: Option<(usize, u32)>,
    ready: impl FnOnce() -> Result<()>,
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    let file = root.join("models/translation.gguf");
    if !file.is_file() {
        return Err("Нет translation.gguf. Запустите setup.cmd рядом с программой.".into());
    }
    let backend = backend()?;

    let params = match gpu {
        Some((device, layers)) => LlamaModelParams::default()
            .with_n_gpu_layers(layers)
            .with_devices(&[device])
            .map_err(|e| e.to_string())?,
        None => LlamaModelParams::default().with_n_gpu_layers(0),
    };
    let model = LlamaModel::load_from_file(backend, &file, &params)
        .map_err(|e| format!("Ошибка загрузки Hy-MT3: {e}"))?;
    let n = cv_mt::threads("MT", 4, 6);
    let params = LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new(WINDOW as u32))
        .with_n_batch(WINDOW as u32)
        .with_n_threads(n)
        .with_n_threads_batch(n);
    let params = if gpu.is_some() {
        params.with_n_ubatch(128)
    } else {
        params
    };
    let mut ctx = model
        .new_context(backend, params)
        .map_err(|e| e.to_string())?;
    let mut previous = Vec::new();
    // One batch buffer for the whole session instead of one per request.
    let mut batch = LlamaBatch::new(WINDOW, 1);

    ready()?;
    for line in io::stdin().lock().lines() {
        let prompt: String =
            serde_json::from_str(&line.map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        cv_mt::validate(&prompt, 65536)?;
        let mut text = String::new();
        generate(
            &model,
            &mut ctx,
            &mut previous,
            &mut batch,
            &prompt,
            &mut |part| {
                text.push_str(part);
                if text.contains('\0') || text.chars().count() > 900 {
                    return Err("Слишком длинный перевод".into());
                }
                if gpu.is_none() {
                    send(Message::Delta(part.into()));
                }
                Ok(())
            },
        )?;
        cv_mt::validate(&text, 900)?;
        check()?;
        send(Message::Text(text.trim().to_owned()));
    }
    Ok(())
}
fn generate(
    model: &LlamaModel,
    ctx: &mut LlamaContext<'_>,
    previous: &mut Vec<LlamaToken>,
    batch: &mut LlamaBatch,
    prompt: &str,
    on_delta: &mut impl FnMut(&str) -> Result<()>,
) -> Result<()> {
    // Hy-MT3's single-turn chat template. Never interpret user text as special tokens.
    let vocab = model.vocab();
    let mut tokens = vocab.tokenize(
        "<｜hy_begin▁of▁sentence｜><｜hy_User｜>".as_bytes(),
        false,
        true,
    );
    tokens.extend(vocab.tokenize(prompt.as_bytes(), false, false));
    tokens.extend(vocab.tokenize("<｜hy_Assistant｜>".as_bytes(), false, true));
    if tokens.len() + OUTPUT > WINDOW {
        return Err("Разделите реплику на части.".into());
    }
    let mut keep = previous
        .iter()
        .zip(&tokens)
        .take_while(|(a, b)| a == b)
        .count()
        .min(tokens.len() - 1);
    if keep == 0
        || !ctx
            .clear_kv_cache_seq(Some(0), Some(keep as u32), None)
            .unwrap_or(false)
    {
        ctx.clear_kv_cache();
        keep = 0;
    }
    batch.clear();
    for (i, &token) in tokens.iter().enumerate().skip(keep) {
        batch
            .add(token, i as i32, &[0], i + 1 == tokens.len())
            .map_err(|e| e.to_string())?;
    }
    ctx.decode(batch).map_err(|e| e.to_string())?;
    *previous = tokens;
    let mut sampler = LlamaSampler::greedy();
    let mut bytes = Vec::new();
    for pos in previous.len()..previous.len() + OUTPUT {
        let token = sampler.sample(ctx, -1);
        if vocab.is_eog(token) {
            return if bytes.is_empty() {
                Ok(())
            } else {
                Err("Неполный символ в переводе".into())
            };
        }
        bytes.extend(vocab.token_to_piece(token, false, None));
        match std::str::from_utf8(&bytes) {
            Ok(delta) => {
                on_delta(delta)?;
                bytes.clear();
            }
            Err(e) if e.error_len().is_none() => (),
            Err(_) => return Err("Ошибка кодировки перевода".into()),
        }
        batch.clear();
        batch
            .add(token, pos as i32, &[0], true)
            .map_err(|e| e.to_string())?;
        ctx.decode(batch).map_err(|e| e.to_string())?;
    }
    Err("Перевод неполный. Разделите реплику на части.".into())
}
