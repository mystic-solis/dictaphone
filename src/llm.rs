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

static BACKEND: std::sync::OnceLock<llama_cpp_2::llama_backend::LlamaBackend> =
    std::sync::OnceLock::new();
static BACKEND_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Общий бэкенд llama.cpp (инициализируется один раз на процесс).
fn llama_backend() -> Result<&'static llama_cpp_2::llama_backend::LlamaBackend, String> {
    if let Some(b) = BACKEND.get() {
        return Ok(b);
    }
    let _g = BACKEND_LOCK.lock().map_err(|_| "блокировка llama.cpp".to_string())?;
    if let Some(b) = BACKEND.get() {
        return Ok(b);
    }
    let mut b = llama_cpp_2::llama_backend::LlamaBackend::init()
        .map_err(|e| format!("llama.cpp init: {e}"))?;
    // без потокового вывода логов llama.cpp в stderr
    b.void_logs();
    let _ = BACKEND.set(b);
    Ok(BACKEND.get().expect("backend just set"))
}

/// Локальный инференс на встроенном llama.cpp (крэйт `llama-cpp-2`): работает и на Windows,
/// и на Android — без внешних процессов и без llama-cli.
fn run_local(text: &str, sys: &str, cfg: &LlmConfig) -> Result<String, String> {
    use llama_cpp_2::context::params::LlamaContextParams;
    use llama_cpp_2::llama_batch::LlamaBatch;
    use llama_cpp_2::model::params::LlamaModelParams;
    use llama_cpp_2::model::{LlamaChatMessage, LlamaModel};
    use llama_cpp_2::sampling::LlamaSampler;
    use std::num::NonZeroU32;

    let model_path = cfg.local_model.trim();
    if model_path.is_empty() {
        return Err("не выбрана локальная модель (.gguf) в настройках".into());
    }
    if !std::path::Path::new(model_path).is_file() {
        return Err(format!("файл модели не найден: {model_path}"));
    }
    let backend = llama_backend()?;
    let model = LlamaModel::load_from_file(backend, model_path, &LlamaModelParams::default())
        .map_err(|e| format!("не удалось загрузить модель: {e}"))?;

    // chat-шаблон из GGUF-метаданных; иначе — ChatML как запасной вариант
    let prompt = match model.chat_template(None) {
        Ok(tmpl) => {
            let msgs = vec![
                LlamaChatMessage::new("system".into(), sys.into())
                    .map_err(|e| format!("шаблон: {e}"))?,
                LlamaChatMessage::new("user".into(), text.into())
                    .map_err(|e| format!("шаблон: {e}"))?,
            ];
            model
                .apply_chat_template(&tmpl, &msgs, true)
                .map_err(|e| format!("шаблон чата: {e}"))?
        }
        Err(_) => format!(
            "<|im_start|>system\n{sys}<|im_end|>\n<|im_start|>user\n{text}<|im_end|>\n<|im_start|>assistant\n"
        ),
    };

    let vocab = model.vocab();
    let mut tokens = vocab.tokenize(prompt.as_bytes(), vocab.should_add_bos(), true);
    let max_out = cfg.max_tokens.clamp(64, 4096) as usize;
    let n_ctx = 8192u32;
    let fit = (n_ctx as usize).saturating_sub(max_out + 8);
    if fit > 0 && tokens.len() > fit {
        tokens.truncate(fit);
    }
    if tokens.is_empty() {
        return Err("пустой промпт после токенизации".into());
    }
    let n_batch = tokens.len().max(512) as u32;
    let n_threads = cfg.threads.max(1) as i32;
    let mut ctx = model
        .new_context(
            backend,
            LlamaContextParams::default()
                .with_n_ctx(Some(NonZeroU32::new(n_ctx).unwrap()))
                .with_n_batch(n_batch)
                .with_n_threads(n_threads)
                .with_n_threads_batch(n_threads),
        )
        .map_err(|e| format!("контекст llama.cpp: {e}"))?;

    let mut batch = LlamaBatch::new(n_batch as usize, 1);
    let last = tokens.len() - 1;
    for (i, tok) in tokens.iter().enumerate() {
        batch
            .add(*tok, i as i32, &[0], i == last)
            .map_err(|e| format!("батч: {e}"))?;
    }
    ctx.decode(&mut batch).map_err(|e| format!("декодирование промпта: {e}"))?;

    let mut sampler = LlamaSampler::chain_simple([
        LlamaSampler::temp(0.2),
        LlamaSampler::dist(42),
    ]);
    let mut out_bytes: Vec<u8> = Vec::new();
    let mut n_past = tokens.len() as i32;
    let mut n_cur = batch.n_tokens();
    let mut n_decoded = 0usize;
    while n_decoded < max_out {
        let token = sampler.sample(&ctx, n_cur - 1);
        sampler.accept(token);
        if vocab.is_eog(token) {
            break;
        }
        out_bytes.extend_from_slice(&vocab.token_to_piece(token, false, None));
        n_decoded += 1;
        batch.clear();
        batch
            .add(token, n_past, &[0], true)
            .map_err(|e| format!("батч: {e}"))?;
        n_past += 1;
        n_cur = batch.n_tokens();
        ctx.decode(&mut batch).map_err(|e| format!("декодирование: {e}"))?;
    }
    Ok(String::from_utf8_lossy(&out_bytes).into_owned())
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
