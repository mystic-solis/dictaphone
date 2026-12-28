//! Транскрипция через tinyasr: загрузка модели en-ru-uk один раз и фоновые задачи.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{OnceLock, mpsc};
use std::time::Duration;

use tinyasr::{DEFAULT_BEAM, Transcription};

use crate::app::{Inbox, Msg};
use crate::store::{self, SAMPLE_RATE, Transcript, Word};

/// Языки модели en-ru-uk (порядок для UI).
pub const LANGS: [(&str, &str); 3] = [("ru", "RU"), ("en", "EN"), ("uk", "UK")];

/// Модель вшита в бинарник — приложение работает без внешних файлов.
const ASR_EMBEDDED: &[u8] = include_bytes!("../assets/models/en-ru-uk.tzf");
const VAD_EMBEDDED: &[u8] = include_bytes!("../assets/models/silero_vad.onnx");

static MODELS: OnceLock<Result<tinyasr::Models, String>> = OnceLock::new();

/// Каталог с моделью на диске, если он есть (переопределяет вшитую копию).
fn models_dir() -> Option<PathBuf> {
    let has = |dir: &PathBuf| {
        dir.join("en-ru-uk.tzf").is_file() && dir.join("silero_vad.onnx").is_file()
    };
    if let Ok(d) = std::env::var("DICTAPHONE_MODELS_DIR") {
        let dir = PathBuf::from(d);
        if has(&dir) {
            return Some(dir);
        }
    }
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("assets").join("models"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("assets").join("models"));
    }
    candidates.into_iter().find(has)
}

/// Загрузить модель (один раз на процесс).
pub fn models() -> Result<&'static tinyasr::Models, String> {
    MODELS
        .get_or_init(load_models)
        .as_ref()
        .map_err(|e| e.clone())
}

fn load_models() -> Result<tinyasr::Models, String> {
    let (asr_bytes, vad_bytes): (Vec<u8>, Vec<u8>) = match models_dir() {
        Some(dir) => (
            std::fs::read(dir.join("en-ru-uk.tzf"))
                .map_err(|e| format!("не удалось прочитать модель: {e}"))?,
            std::fs::read(dir.join("silero_vad.onnx"))
                .map_err(|e| format!("не удалось прочитать VAD: {e}"))?,
        ),
        None => (ASR_EMBEDDED.to_vec(), VAD_EMBEDDED.to_vec()),
    };
    let mut m = tinyasr::Models::load(tinyasr::Files {
        asr: &asr_bytes,
        vad: &vad_bytes,
    })
    .map_err(|e| format!("не удалось загрузить модель: {e}"))?;
    let threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1)
        .clamp(1, 4);
    m.set_threads(threads);
    Ok(m)
}

/// Фоновая транскрипция файла `wav` (16 кГц моно). Результат приходит в `inbox`.
pub fn spawn_job(
    id: String,
    lang: String,
    wav: PathBuf,
    cancel: std::sync::Arc<AtomicBool>,
    inbox: Inbox,
) {
    let thread_id = id.clone();
    let inbox_job = inbox.clone();
    let res = std::thread::Builder::new()
        .name("dictaphone-asr".into())
        .spawn(move || {
            let mut on_progress = |stage: &str, frac: Option<f32>| {
                inbox_job.push(Msg::Progress {
                    id: id.clone(),
                    stage: stage.to_string(),
                    frac,
                });
            };
            let out = transcribe_wav(&lang, &wav, &mut on_progress, &cancel);
            let msg = match out {
                Ok(Some(transcript)) => Msg::Transcript {
                    id: id.clone(),
                    transcript,
                },
                Ok(None) => Msg::Cancelled { id: id.clone() },
                Err(error) => Msg::Failed {
                    id: id.clone(),
                    error,
                },
            };
            inbox_job.push(msg);
        });
    if let Err(e) = res {
        inbox.push(Msg::Failed {
            id: thread_id,
            error: format!("не удалось запустить поток: {e}"),
        });
    }
}

/// Транскрибировать WAV 16 кГц моно. `Ok(None)` — отменено пользователем.
pub fn transcribe_wav(
    lang: &str,
    wav: &Path,
    on_progress: &mut dyn FnMut(&str, Option<f32>),
    cancel: &AtomicBool,
) -> Result<Option<Transcript>, String> {
    on_progress("Загрузка модели…", Some(0.0));
    let models = models()?;
    let samples = store::read_wav(wav)?;
    let total_secs = (samples.len() as f32 / SAMPLE_RATE as f32).max(0.001);
    // tinyasr 0.1.0 принимает весь файл целиком (в версии 0.1 API v9; чанковый push — в main/v10).
    let mut tr = Transcription::new(models, &samples, &[lang], DEFAULT_BEAM);
    let mut words: Vec<Word> = Vec::new();
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        match tr.next() {
            Some(piece) => {
                for w in piece {
                    words.push(Word {
                        text: w.text,
                        start: w.start,
                        end: w.end,
                        join: w.join,
                    });
                }
                let frac = (tr.position() / total_secs).clamp(0.0, 0.99);
                on_progress("Распознавание…", Some(frac));
            }
            None => break,
        }
    }
    let text = store::join_words(&words);
    Ok(Some(Transcript {
        lang: tr.lang().to_string(),
        created_at: store::now_unix(),
        text,
        words,
    }))
}


// ---------------------------------------------------------------------------
// Живая транскрипция во время записи (tinyasr::Session: push/finish)
// ---------------------------------------------------------------------------

/// Поток живой транскрипции: принимает сырые сэмплы микрофона, приводит их к 16 кГц
/// и кормит `tinyasr::Session`, отправляя в UI частичный и финальный текст.
pub struct Live {
    tx: mpsc::Sender<Vec<f32>>,
    rate: u32,
    /// Хвост сырых сэмплов прошлого куска — окно sinc на границе кусков.
    overlap: Vec<f32>,
}

impl Live {
    /// Запустить живую транскрипцию. `rate` — частота сырых сэмплов из `push_raw`.
    pub fn start(lang: String, rate: u32, rec_id: String, inbox: Inbox) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel::<Vec<f32>>();
        std::thread::Builder::new()
            .name("dictaphone-live".into())
            .spawn(move || live_thread(lang, rec_id, rx, inbox))
            .map_err(|e| format!("не удалось запустить живое распознавание: {e}"))?;
        Ok(Self {
            tx,
            rate,
            overlap: Vec::new(),
        })
    }

    /// Сырые сэмплы с микрофона (частотой `rate`).
    pub fn push_raw(&mut self, raw: &[f32]) {
        if raw.is_empty() {
            return;
        }
        if self.rate == SAMPLE_RATE {
            let _ = self.tx.send(raw.to_vec());
            return;
        }
        const OV: usize = 32;
        let mut buf = Vec::with_capacity(self.overlap.len() + raw.len());
        buf.extend_from_slice(&self.overlap);
        let skip_out = if self.overlap.is_empty() {
            0
        } else {
            ((self.overlap.len() as f64) * SAMPLE_RATE as f64 / self.rate as f64).floor() as usize
        };
        buf.extend_from_slice(raw);
        let mut out = crate::audio::resample(&buf, self.rate, SAMPLE_RATE);
        if skip_out > 0 {
            if out.len() > skip_out {
                out.drain(..skip_out);
            } else {
                out.clear();
            }
        }
        let keep = OV.min(raw.len());
        self.overlap.clear();
        self.overlap.extend_from_slice(&raw[raw.len() - keep..]);
        if !out.is_empty() {
            let _ = self.tx.send(out);
        }
    }
}

fn live_thread(lang: String, rec_id: String, rx: mpsc::Receiver<Vec<f32>>, inbox: Inbox) {
    let models = match models() {
        Ok(m) => m,
        Err(e) => {
            inbox.push(Msg::LiveFailed(e));
            return;
        }
    };
    let mut session = tinyasr::Session::new(models, &[lang.as_str()], tinyasr::Options::default());
    let mut committed: Vec<Word> = Vec::new();
    let mut open: Vec<Word> = Vec::new();
    let mut tail: Vec<Word> = Vec::new();
    let mut last_key = String::new();

    let emit = |events: Vec<tinyasr::Event>,
                    committed: &mut Vec<Word>,
                    open: &mut Vec<Word>,
                    tail: &mut Vec<Word>,
                    last_key: &mut String| {
        use tinyasr::Event;
        let conv = |w: tinyasr::Word| Word {
            text: w.text,
            start: w.start,
            end: w.end,
            join: w.join,
        };
        for ev in events {
            match ev {
                Event::Commit(words) => committed.extend(words.into_iter().map(conv)),
                Event::Replace(words) => *committed = words.into_iter().map(conv).collect(),
                Event::Partial { open: o, tail: t } => {
                    *open = o.into_iter().map(conv).collect();
                    *tail = t.into_iter().map(conv).collect();
                }
                Event::Language(_) | Event::Eou { .. } => {}
            }
        }
        let mut all: Vec<Word> = committed.clone();
        all.extend(open.iter().cloned());
        all.extend(tail.iter().cloned());
        let text = store::join_words(&all);
        if text != *last_key {
            *last_key = text.clone();
            inbox.push(Msg::Live {
                rec_id: rec_id.clone(),
                text,
                final_part: tail.len() + open.len(),
            });
        }
    };

    loop {
        match rx.recv_timeout(Duration::from_millis(300)) {
            Ok(chunk) => {
                let evs = session.push(&chunk);
                emit(evs, &mut committed, &mut open, &mut tail, &mut last_key);
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    let evs = session.finish();
    emit(evs, &mut committed, &mut open, &mut tail, &mut last_key);
    let transcript = if committed.is_empty() {
        None
    } else {
        Some(Transcript {
            lang: session.lang().to_string(),
            created_at: store::now_unix(),
            text: store::join_words(&committed),
            words: committed,
        })
    };
    inbox.push(Msg::LiveFinal {
        id: rec_id,
        transcript,
    });
}