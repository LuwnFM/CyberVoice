use super::Result;
use llama_cpp_2::{
    context::{LlamaContext, params::LlamaContextParams},
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{LlamaModel, params::LlamaModelParams},
    sampling::LlamaSampler,
    token::LlamaToken,
};
use std::{
    num::NonZeroU32,
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc,
    },
};

const WINDOW: usize = crate::gpu::CONTEXT_TOKENS as usize;
const OUTPUT: usize = 384;
pub(crate) const OFFLINE: &str = "Переводчик остановлен";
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

struct Request {
    prompt: String,
    cancel: Arc<AtomicBool>,
    reply: mpsc::Sender<Result<Option<String>>>,
}

// Keep the borrowing context on its owning thread for the entire model lifetime.
pub struct Translator {
    requests: mpsc::Sender<Request>,
}
impl Translator {
    pub fn start(root: &Path) -> Result<Self> {
        Self::load(root, None)
    }
    pub(crate) fn load(root: &Path, gpu: Option<(usize, u32)>) -> Result<Self> {
        let file = root.join("models/translation.gguf");
        if !file.is_file() {
            return Err("Нет translation.gguf. Запустите setup.cmd рядом с программой.".into());
        }
        let (requests, queue) = mpsc::channel::<Request>();
        let (init, ready) = mpsc::channel();
        std::thread::Builder::new()
            .name("hy-mt".into())
            .spawn(move || {
                let run = || -> Result<()> {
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
                    let n = super::threads("MT", 4, 6);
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
                    init.send(Ok(())).map_err(|_| OFFLINE)?;
                    for request in queue {
                        let result =
                            generate(&model, &mut ctx, &mut previous, &mut batch, &request);
                        if result.is_err() {
                            previous.clear();
                        }
                        let _ = request.reply.send(result.map(|_| None));
                    }
                    Ok(())
                };
                if let Err(e) = run() {
                    let _ = init.send(Err(e));
                }
            })
            .map_err(|e| e.to_string())?;
        ready.recv().map_err(|_| OFFLINE)??;
        Ok(Self { requests })
    }

    pub fn translate(
        &self,
        ru: &str,
        cyberpunk: bool,
        cancel: Arc<AtomicBool>,
        mut emit: impl FnMut(&str) -> Result<()>,
    ) -> Result<String> {
        let (reply, rx) = mpsc::channel();
        self.requests
            .send(Request {
                prompt: prompt(ru, cyberpunk),
                cancel,
                reply,
            })
            .map_err(|_| OFFLINE)?;
        let mut text = String::new();
        let mut sent = 0;
        while let Some(delta) = rx.recv().map_err(|_| OFFLINE)?? {
            text.push_str(&delta);
            if text.contains('\0') || text.chars().count() > 900 {
                return Err("Слишком длинный перевод".into());
            }
            sent += sentences(&text[sent..], &mut emit)?;
        }
        super::validate(&text, 900)?;
        flush(&text[sent..], &mut emit)?;
        Ok(text.trim().to_owned())
    }
}

fn generate(
    model: &LlamaModel,
    ctx: &mut LlamaContext<'_>,
    previous: &mut Vec<LlamaToken>,
    batch: &mut LlamaBatch,
    req: &Request,
) -> Result<()> {
    // Hy-MT3's single-turn chat template. Never interpret user text as special tokens.
    let vocab = model.vocab();
    let mut tokens = vocab.tokenize(
        "<｜hy_begin▁of▁sentence｜><｜hy_User｜>".as_bytes(),
        false,
        true,
    );
    tokens.extend(vocab.tokenize(req.prompt.as_bytes(), false, false));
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
        if req.cancel.load(Relaxed) {
            return Err("Отменено".into());
        }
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
                req.reply
                    .send(Ok(Some(delta.into())))
                    .map_err(|_| OFFLINE)?;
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
fn prompt(text: &str, cyberpunk: bool) -> String {
    let hints = if cyberpunk {
        crate::slang::hints(text)
    } else {
        Vec::new()
    };
    let prefix = if hints.is_empty() {
        String::new()
    } else {
        format!(
            "Reference the following translations:\n{}\n\n",
            hints.join("\n")
        )
    };
    format!(
        "{prefix}Translate the following text into English. Note that you should only output the translated result without any additional explanation:\n\n{text}"
    )
}

fn flush(text: &str, emit: &mut impl FnMut(&str) -> Result<()>) -> Result<()> {
    if text.chars().any(|c| c.is_ascii_alphanumeric()) {
        emit(text.trim())?;
    }
    Ok(())
}

// Keep the last sentence until the next word. Avoid splitting decimals,
// initials, ellipses and common titles. Reuse these boundaries on cache hits.
fn sentences(text: &str, emit: &mut impl FnMut(&str) -> Result<()>) -> Result<usize> {
    let mut start = 0;
    for (i, ch) in text.char_indices() {
        if !ch.is_whitespace() || !text[i..].trim_start().starts_with(char::is_alphanumeric) {
            continue;
        }
        let prefix = &text[start..i];
        let word = prefix.split_whitespace().next_back().unwrap_or("");
        if prefix.ends_with(['!', '?'])
            || (prefix.ends_with('.')
                && word.len() > 2
                && word.matches('.').count() == 1
                && !matches!(
                    word,
                    "Dr." | "Mr." | "Mrs." | "Ms." | "Prof." | "St." | "vs."
                ))
        {
            flush(prefix, emit)?;
            start = i;
        }
    }
    Ok(start)
}

pub fn replay(text: &str, mut emit: impl FnMut(&str) -> Result<()>) -> Result<()> {
    let sent = sentences(text, &mut emit)?;
    flush(&text[sent..], &mut emit)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn matches_terms_but_not_substrings() {
        let s = prompt("Чумба! Еду к риперу в Найт-Сити.", true);
        assert!(s.contains("choom") && s.contains("ripperdoc") && s.contains("Night City"));
        assert!(!prompt("Гонки, риперский, сэр Эддингтон", true).contains("translates to"));
        assert!(!prompt("Чумба", false).contains("choom"));
    }
    #[test]
    fn streams_sentences_and_keeps_decimals_and_titles() {
        let mut parts = Vec::new();
        replay("Dr. V paid 2.50 eddies! Wait.", |p| {
            parts.push(p.to_owned());
            Ok(())
        })
        .unwrap();
        assert_eq!(parts, ["Dr. V paid 2.50 eddies!", "Wait."]);
    }
}
