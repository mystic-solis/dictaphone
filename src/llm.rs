//! Постобработка расшифровки маленькой локальной моделью (llama.cpp) или облачной
//! OpenAI-совместимой моделью: превращает «сырой» текст в аккуратный Markdown
//! (списки, чекбоксы, заголовки). Оригинал транскрипции не меняется.

use std::io::Write;
use std::process::{Command, Stdio};

/// Настройки ИИ-обработки.
#[derive(Clone, Debug)]
pub struct LlmConfig {
    /// "local" — llama.cpp CLI, "cloud" — OpenAI-совместимый сервер.
    pub engine: String,
    /// Путь к llama-cli(.exe).
    pub local_cli: String,
    /// Путь к GGUF-файлу модели.
    pub local_model: String,
    pub threads: u32,
    /// Базовый URL облачного API (например https://api.openai.com/v1 или http://localhost:1234/v1).
    pub cloud_endpoint: String,
    pub cloud_model: String,
    pub cloud_key: String,
    /// Автоматически обрабатывать после каждой транскрипции.
    pub auto: bool,
    /// Максимум токенов ответа.
    pub max_tokens: u32,
}

impl Default for LlmConfig {
    fn default() -> Self {
        Self {
            engine: "local".into(),
            local_cli: default_cli(),
            local_model: String::new(),
            threads: 8,
            cloud_endpoint: String::new(),
            cloud_model: String::new(),
            cloud_key: String::new(),
            auto: true,
            max_tokens: 2048,
        }
    }
}

/// Путь к llama-cli по умолчанию (winget-установка llama.cpp).
pub fn default_cli() -> String {
    let cand = r"C:\Tools\llamacpp\llama-cli.exe";
    if std::path::Path::new(cand).is_file() {
        cand.to_string()
    } else {
        "llama-cli".to_string()
    }
}

/// Базовый системный промпт: редактор заметок, ничего не выдумывает, отвечает Markdown.
pub fn system_prompt(action_prompt: &str) -> String {
    format!(
        "Ты — редактор голосовых заметок. Тебе дают сырую расшифровку речи (могут быть \
         оговорки, повторы, ошибки распознавания). Отвечай на том же языке, что и текст. \
         Не выдумывай факты, которых нет в тексте; исправляй только очевидные огрехи \
         распознавания. Верни ТОЛЬКО Markdown, без пояснений и без обрамляющих ```.\n\n\
         Задача:\n{action_prompt}"
    )
}

/// Убрать скрытые рассуждения моделей (<think>…</think>).
pub fn strip_reasoning(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    loop {
        if let Some(a) = rest.find("<think>") {
            out.push_str(&rest[..a]);
            if let Some(b) = rest[a..].find("</think>") {
                rest = &rest[a + b + "</think>".len()..];
            } else {
                rest = "";
                break;
            }
        } else {
            out.push_str(rest);
            break;
        }
    }
    let out = out.replace("</think>", "");
    out.trim().to_string()
}

/// Обработать расшифровку по промпту действия и вернуть Markdown.
pub fn process(transcript: &str, action_prompt: &str, cfg: &LlmConfig) -> Result<String, String> {
    let text = transcript.trim();
    if text.is_empty() {
        return Err("пустой текст расшифровки".into());
    }
    let sys = system_prompt(action_prompt);
    let raw = match cfg.engine.as_str() {
        "cloud" => run_cloud(text, &sys, cfg)?,
        _ => run_local(text, &sys, cfg)?,
    };
    let md = strip_reasoning(&raw);
    if md.is_empty() {
        return Err("модель вернула пустой ответ".into());
    }
    Ok(md)
}

/// Путь к llama-server рядом с llama-cli (тот же каталог сборки llama.cpp).
fn server_path(cli: &str) -> String {
    let p = std::path::Path::new(cli);
    let name = if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    };
    if p.parent().is_some_and(|d| !d.as_os_str().is_empty()) {
        p.with_file_name(name).to_string_lossy().into_owned()
    } else {
        name.to_string()
    }
}

struct KillOnDrop(std::process::Child);
impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn free_port() -> Result<u16, String> {
    let l = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| format!("порт: {e}"))?;
    Ok(l.local_addr().map_err(|e| e.to_string())?.port())
}

/// Локальный запуск: поднять временный llama-server с моделью и сходить в /v1/chat/completions.
/// Так промпт передаётся по HTTP в UTF-8 (аргументы командной строки на Windows ломают кириллицу)
/// и модель применяет свой chat-шаблон.
fn run_local(text: &str, sys: &str, cfg: &LlmConfig) -> Result<String, String> {
    if cfg.local_model.trim().is_empty() {
        return Err("не выбрана локальная модель (.gguf) в настройках".into());
    }
    if !std::path::Path::new(&cfg.local_model).is_file() {
        return Err(format!("файл модели не найден: {}", cfg.local_model));
    }
    let cli = if cfg.local_cli.trim().is_empty() {
        default_cli()
    } else {
        cfg.local_cli.trim().to_string()
    };
    let server = server_path(&cli);
    if !std::path::Path::new(&server).is_file() && server != "llama-server" && server != "llama-server.exe" {
        return Err(format!(
            "рядом с llama-cli не найден llama-server: {}",
            server
        ));
    }
    let port = free_port()?;
    let mut cmd = Command::new(&server);
    cmd.arg("-m")
        .arg(cfg.local_model.trim())
        .arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg(port.to_string())
        .arg("-c")
        .arg("8192")
        .arg("-t")
        .arg(cfg.threads.max(1).to_string())
        .arg("-np")
        .arg("1")
        .arg("--reasoning")
        .arg("off")
        .arg("--reasoning-budget")
        .arg("0")
        .arg("--no-warmup")
        .arg("--no-ui")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let child = cmd
        .spawn()
        .map_err(|e| format!("не удалось запустить llama-server ({server}): {e}"))?;
    let _guard = KillOnDrop(child);

    // ждём готовности сервера
    let probe = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(3))
        .build();
    let base = format!("http://127.0.0.1:{port}");
    let t0 = std::time::Instant::now();
    loop {
        if t0.elapsed() > std::time::Duration::from_secs(90) {
            return Err("llama-server не запустился за 90 секунд".into());
        }
        if let Ok(r) = probe.get(&format!("{base}/health")).call()
            && r.status() == 200
        {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }

    let body = serde_json::json!({
        "model": "local",
        "temperature": 0.2,
        "max_tokens": cfg.max_tokens.max(256),
        "chat_template_kwargs": { "enable_thinking": false },
        "messages": [
            {"role": "system", "content": sys},
            {"role": "user", "content": text},
        ],
    });
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(300))
        .build();
    let resp = match agent
        .post(&format!("{base}/v1/chat/completions"))
        .set("Content-Type", "application/json")
        .send_string(&body.to_string())
    {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let msg = r.into_string().unwrap_or_default();
            return Err(format!(
                "llama-server ответил {code}: {}",
                msg.chars().take(300).collect::<String>()
            ));
        }
        Err(e) => return Err(format!("запрос к llama-server: {e}")),
    };
    let raw = resp.into_string().map_err(|e| e.to_string())?;
    let v: serde_json::Value =
        serde_json::from_str(&raw).map_err(|e| format!("JSON llama-server: {e}"))?;
    let content = v["choices"][0]["message"]["content"].as_str().ok_or_else(|| {
        format!(
            "нет choices[0].message.content: {}",
            raw.chars().take(300).collect::<String>()
        )
    })?;
    Ok(content.to_string())
}

fn clean_cli_output(raw: &str) -> String {
    let mut s = raw.to_string();
    // отрезать технические строки llama-cli (load time, print_info)
    let mut lines: Vec<&str> = Vec::new();
    for line in s.lines() {
        let l = line.trim_end();
        if l.starts_with("llama_") || l.starts_with("load_") || l.starts_with("print_info:") {
            continue;
        }
        lines.push(l);
    }
    s = lines.join("\n");
    s.trim().to_string()
}

fn run_cloud(text: &str, sys: &str, cfg: &LlmConfig) -> Result<String, String> {
    let ep = cfg.cloud_endpoint.trim().trim_end_matches('/');
    if ep.is_empty() {
        return Err("не указан адрес облачного API в настройках".into());
    }
    if cfg.cloud_model.trim().is_empty() {
        return Err("не указана облачная модель в настройках".into());
    }
    let url = if ep.ends_with("/chat/completions") {
        ep.to_string()
    } else {
        format!("{ep}/chat/completions")
    };
    let body = serde_json::json!({
        "model": cfg.cloud_model.trim(),
        "temperature": 0.2,
        "max_tokens": cfg.max_tokens.max(256),
        "messages": [
            {"role": "system", "content": sys},
            {"role": "user", "content": text},
        ],
    });
    let agent = ureq::AgentBuilder::new()
        .timeout(std::time::Duration::from_secs(180))
        .build();
    let mut req = agent.post(&url).set("Content-Type", "application/json");
    if !cfg.cloud_key.trim().is_empty() {
        req = req.set("Authorization", &format!("Bearer {}", cfg.cloud_key.trim()));
    }
    let resp = match req.send_string(&body.to_string()) {
        Ok(r) => r,
        Err(ureq::Error::Status(code, r)) => {
            let msg = r.into_string().unwrap_or_default();
            return Err(format!("облачный API ответил {code}: {}", msg.chars().take(300).collect::<String>()));
        }
        Err(e) => return Err(format!("облачный API недоступен: {e}")),
    };
    let text = resp
        .into_string()
        .map_err(|e| format!("ответ облачного API: {e}"))?;
    let v: serde_json::Value = serde_json::from_str(&text)
        .map_err(|e| format!("некорректный JSON от API: {e}"))?;
    let content = v["choices"][0]["message"]["content"]
        .as_str()
        .ok_or_else(|| format!("в ответе нет choices[0].message.content: {}", text.chars().take(300).collect::<String>()))?;
    Ok(content.to_string())
}

// ---------------------------------------------------------------------------
// Скачивание GGUF-моделей (Hugging Face или прямой URL)
// ---------------------------------------------------------------------------

/// Разобрать ссылку/референс в (URL, имя файла):
/// `https://…/file.gguf`, `owner/repo:file.gguf`, `owner/repo/file.gguf`.
pub fn resolve_model_ref(input: &str) -> Option<(String, String)> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }
    if s.starts_with("http://") || s.starts_with("https://") {
        let fname = s
            .split('?')
            .next()?
            .rsplit('/')
            .next()?
            .to_string();
        if fname.is_empty() {
            return None;
        }
        return Some((s.to_string(), fname));
    }
    // owner/repo:file.gguf
    if let Some((repo, file)) = s.split_once(':') {
        let file = file.trim().trim_start_matches('/').to_string();
        if repo.matches('/').count() == 1 && !file.is_empty() {
            let url = format!("https://huggingface.co/{}/resolve/main/{}", repo.trim(), file);
            let fname = file.rsplit('/').next().unwrap_or(&file).to_string();
            return Some((url, fname));
        }
    }
    // owner/repo/file.gguf
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() == 3 && !parts[0].is_empty() && !parts[1].is_empty() && parts[2].ends_with(".gguf")
    {
        let url = format!(
            "https://huggingface.co/{}/{}/resolve/main/{}",
            parts[0], parts[1], parts[2]
        );
        return Some((url, parts[2].to_string()));
    }
    None
}

/// Скачать модель в `models_dir`; `progress(скачано_байт, всего_байт)`.
pub fn download_model(
    input: &str,
    models_dir: &std::path::Path,
    mut progress: impl FnMut(u64, Option<u64>),
) -> Result<std::path::PathBuf, String> {
    use std::io::Read;
    let (url, name) = resolve_model_ref(input).ok_or_else(|| {
        "укажите ссылку на .gguf или owner/repo:file.gguf".to_string()
    })?;
    std::fs::create_dir_all(models_dir).map_err(|e| format!("папка моделей: {e}"))?;
    let dest = models_dir.join(&name);
    let tmp = models_dir.join(format!("{name}.part"));
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(std::time::Duration::from_secs(20))
        .timeout_read(std::time::Duration::from_secs(120))
        .build();
    let resp = agent
        .get(&url)
        .call()
        .map_err(|e| match e {
            ureq::Error::Status(code, _) => format!("сервер ответил {code}"),
            other => format!("не удалось скачать: {other}"),
        })?;
    let total = resp
        .header("Content-Length")
        .and_then(|v| v.parse::<u64>().ok());
    let mut reader = resp.into_reader();
    let mut file = std::fs::File::create(&tmp).map_err(|e| format!("файл: {e}"))?;
    let mut buf = [0u8; 64 * 1024];
    let mut done: u64 = 0;
    let mut last = std::time::Instant::now();
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("загрузка: {e}"))?;
        if n == 0 {
            break;
        }
        std::io::Write::write_all(&mut file, &buf[..n]).map_err(|e| format!("запись: {e}"))?;
        done += n as u64;
        if last.elapsed() >= std::time::Duration::from_millis(300) {
            last = std::time::Instant::now();
            progress(done, total);
        }
    }
    std::io::Write::flush(&mut file).ok();
    drop(file);
    std::fs::rename(&tmp, &dest).map_err(|e| format!("переименование: {e}"))?;
    progress(done, total);
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_refs() {
        let (u, f) = resolve_model_ref("unsloth/Qwen3-0.6B-GGUF:Qwen3-0.6B-Q4_K_M.gguf").unwrap();
        assert_eq!(f, "Qwen3-0.6B-Q4_K_M.gguf");
        assert!(u.contains("/unsloth/Qwen3-0.6B-GGUF/resolve/main/"));
        let (u, f) = resolve_model_ref("https://example.com/models/tiny.gguf?x=1").unwrap();
        assert_eq!(u, "https://example.com/models/tiny.gguf?x=1");
        assert_eq!(f, "tiny.gguf");
        let (_, f) = resolve_model_ref("a/b/c.gguf").unwrap();
        assert_eq!(f, "c.gguf");
        assert!(resolve_model_ref("просто текст").is_none());
    }

    #[test]
    fn strips_think() {
        let s = "<think>рассуждения</think>\n## Итог\n- [ ] пункт";
        assert_eq!(strip_reasoning(s), "## Итог\n- [ ] пункт");
        assert_eq!(strip_reasoning("<think></think>готово"), "готово");
    }
}
