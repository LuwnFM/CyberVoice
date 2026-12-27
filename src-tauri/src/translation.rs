use super::Result;
use serde_json::{Value, json};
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
                "3",
                "-tb",
                "3",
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
    pub fn translate(&self, ru: &str, cyberpunk: bool) -> Result<String> {
        let body = json!({"model":"hy-mt","messages":[{"role":"user","content":prompt(ru,cyberpunk)}],
            "temperature":0.0,"max_tokens":384,"stream":false});
        let data: Value = self
            .agent
            .post(format!("{}/v1/chat/completions", self.base))
            .header("Authorization", format!("Bearer {}", self.token))
            .send_json(&body)
            .and_then(|mut response| response.body_mut().read_json())
            .map_err(|e| format!("Ошибка локального перевода: {e}"))?;
        extract(&data)
    }
}
fn extract(data: &Value) -> Result<String> {
    let choice = &data["choices"][0];
    if choice["finish_reason"] != "stop" {
        return Err("Перевод неполный. Разделите реплику на части.".into());
    }
    let text = choice["message"]["content"].as_str().unwrap_or("").trim();
    super::validate(text, 900)?;
    Ok(text.to_owned())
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
    fn rejects_truncated_translation() {
        assert!(
            extract(&json!({"choices":[{"finish_reason":"length","message":{"content":"Half"}}]}))
                .is_err()
        );
    }
}
