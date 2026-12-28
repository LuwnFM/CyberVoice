use super::Result;
use serde_json::{Value, json};
use std::io::{BufRead, BufReader};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

fn prompt(text: &str, cyberpunk: bool) -> String {
    let mut hints = Vec::new();
    if cyberpunk {
        let words = text
            .to_lowercase()
            .split(|c: char| !c.is_alphanumeric() && c != '-')
            .filter(|s| !s.is_empty())
            .map(String::from)
            .collect::<Vec<_>>()
            .join(" ");
        let padded = format!(" {words} ");
        for line in include_str!("glossary.tsv").lines() {
            if let Some((forms, en)) = line.split_once('\t')
                && let Some(form) = forms
                    .split('|')
                    .find(|s| padded.contains(&format!(" {s} ")))
            {
                hints.push(format!("{form} translates to {en}"));
                if hints.len() == 10 {
                    break;
                }
            }
        }
    }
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

pub struct Translator {
    process: Child,
    base: String,
    token: String,
    agent: ureq::Agent,
}
impl Drop for Translator {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}
impl Translator {
    pub fn exited(&mut self) -> bool {
        !matches!(self.process.try_wait(), Ok(None))
    }

    pub fn start(root: &Path) -> Result<Self> {
        let model = root.join("models/translation.gguf");
        let binary = root.join("runtime").join(if cfg!(windows) {
            "llama-server.exe"
        } else {
            "llama-server"
        });
        if !binary.is_file() || !model.is_file() {
            return Err("Нет переводчика. Запустите setup.ps1 рядом с программой.".into());
        }
        let port = TcpListener::bind("127.0.0.1:0")
            .and_then(|s| s.local_addr())
            .map_err(|e| e.to_string())?
            .port();
        let token = uuid::Uuid::new_v4().to_string();
        let mut command = Command::new(binary);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let threads = super::threads("MT", 4, 6).to_string();
        let process = command
            .arg("-m")
            .arg(model)
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--api-key",
                &token,
                "-ngl",
                "0",
                "-c",
                "2048",
                "-np",
                "1",
                "-t",
                &threads,
                "-tb",
                &threads,
                "--no-webui",
                "--alias",
                "hy-mt",
                "--jinja",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Ошибка запуска llama-server: {e}"))?;
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .max_redirects(0)
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        let mut server = Self {
            process,
            base: format!("http://127.0.0.1:{port}"),
            token,
            agent,
        };
        let now = Instant::now();
        while now.elapsed() < Duration::from_secs(60) {
            if server
                .process
                .try_wait()
                .map_err(|e| e.to_string())?
                .is_some()
            {
                return Err(
                    "llama-server завершился. Проверьте библиотеки runtime и файл GGUF.".into(),
                );
            }
            if server
                .agent
                .get(format!("{}/health", server.base))
                .header("Authorization", format!("Bearer {}", server.token))
                .call()
                .is_ok()
            {
                return Ok(server);
            }
            sleep(Duration::from_millis(100));
        }
        Err("Истекло время запуска переводчика".into())
    }
    pub fn translate(
        &self,
        ru: &str,
        cyberpunk: bool,
        emit: impl FnMut(&str) -> Result<()>,
    ) -> Result<String> {
        let body = json!({"model":"hy-mt","messages":[{"role":"user","content":prompt(ru,cyberpunk)}],
            "temperature":0.0,"max_tokens":384,"stream":true,"cache_prompt":true});
        let mut response = self
            .agent
            .post(format!("{}/v1/chat/completions", self.base))
            .header("Authorization", format!("Bearer {}", self.token))
            .send_json(&body)
            .map_err(|e| format!("Ошибка локального перевода: {e}"))?;
        read_stream(BufReader::new(response.body_mut().as_reader()), emit)
    }
}

// llama-server emits one JSON object per SSE data line. Never flush an
// unfinished tail on EOF, cancellation, a server error or a token limit.
fn read_stream(reader: impl BufRead, mut emit: impl FnMut(&str) -> Result<()>) -> Result<String> {
    let mut text = String::new();
    let mut sent = 0;
    for line in reader.lines() {
        let line = line.map_err(|e| format!("Ошибка потока перевода: {e}"))?;
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        if data.trim() == "[DONE]" {
            break;
        }
        let event: Value = serde_json::from_str(data).map_err(|_| "Ошибка ответа переводчика")?;
        if event.get("error").is_some() {
            return Err("Ошибка локального перевода".into());
        }
        let choice = &event["choices"][0];
        if let Some(delta) = choice["delta"]["content"].as_str() {
            text.push_str(delta);
        }
        if text.contains('\0') || text.chars().count() > 900 {
            return Err("Слишком длинный перевод".into());
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            if reason != "stop" {
                break;
            }
            super::validate(&text, 900)?;
            flush(&text[sent..], &mut emit)?;
            return Ok(text.trim().to_owned());
        }
        sent += sentences(&text[sent..], &mut emit)?;
    }
    Err("Перевод неполный. Разделите реплику на части.".into())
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
        let data = concat!(
            "data: {\"choices\":[{\"delta\":{\"content\":\"Dr. V paid 2.\"}}]}\n\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\"50 eddies! Wait\"}}]}\n",
            "data: {\"choices\":[{\"delta\":{\"content\":\".\"},\"finish_reason\":\"stop\"}]}\n",
            "data: [DONE]\n"
        );
        let en = read_stream(data.as_bytes(), |part| {
            parts.push(part.to_string());
            Ok(())
        })
        .unwrap();
        assert_eq!(en, "Dr. V paid 2.50 eddies! Wait.");
        assert_eq!(parts, ["Dr. V paid 2.50 eddies!", "Wait."]);
    }

    #[test]
    fn rejects_truncated_translation() {
        for stop in ["length", "content_filter"] {
            let item = json!({"delta":{"content":"Half"},"finish_reason":stop});
            let data = format!("data: {{\"choices\":[{item}]}}\n");
            assert!(read_stream(data.as_bytes(), |_| panic!()).is_err());
        }
        assert!(read_stream(&b"data: [DONE]\n"[..], |_| panic!()).is_err());
    }
}
