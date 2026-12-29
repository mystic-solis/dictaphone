//! Библиотека записей: метаданные в JSON, аудио — в WAV (16 кГц, моно).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Частота дискретизации всех хранимых записей (совпадает с tinyasr::SAMPLE_RATE).
pub const SAMPLE_RATE: u32 = 16_000;

/// Распознанное слово с таймингами (секунды от начала записи).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Word {
    pub text: String,
    pub start: f32,
    pub end: f32,
    /// Писать без пробела перед словом (иероглифы, кхмерские слоги).
    #[serde(default)]
    pub join: bool,
}

/// Один прогон транскрипции для записи.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transcript {
    /// Код языка модели: "ru" | "en" | "uk".
    pub lang: String,
    /// Unix-время создания транскрипции.
    pub created_at: i64,
    /// Готовый текст.
    pub text: String,
    pub words: Vec<Word>,
}

/// Результат ИИ-действия над записью (Markdown); хранится рядом с оригиналом.
#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct AiResult {
    /// Название действия («Структурировать», «Кратко», …).
    #[serde(default)]
    pub action: String,
    /// Промпт действия на момент генерации (чтобы можно было перегенерировать).
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub text: String,
    /// Модель, сделавшая результат (подпись).
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub created_at: i64,
}

/// Настраиваемое ИИ-действие: имя кнопки + промпт задачи.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AiAction {
    pub name: String,
    pub prompt: String,
}

/// Стандартные ИИ-действия (можно править/добавлять/удалять в настройках).
pub fn default_ai_actions() -> Vec<AiAction> {
    vec![
        AiAction {
            name: "Структурировать".into(),
            prompt: "Оформи текст как Markdown: короткий заголовок `##`, затем список дел и \
                     покупок. Каждый пункт — отдельной строкой в формате `- [ ] пункт`. \
                     Ничего не добавляй от себя."
                .into(),
        },
        AiAction {
            name: "Кратко".into(),
            prompt: "Сделай краткое содержание текста: 3–6 пунктов маркированного списка `- `, \
                     только суть, без воды."
                .into(),
        },
        AiAction {
            name: "Задачи".into(),
            prompt: "Выдели все задачи, поручения и покупки. Каждый пункт — отдельной строкой \
                     в формате `- [ ] пункт`, коротко, в повелительном наклонении. Если задач \
                     нет — напиши «Задач нет»."
                .into(),
        },
        AiAction {
            name: "Письмо".into(),
            prompt: "Оформи текст как вежливое деловое письмо: приветствие, суть, завершение. \
                     Ничего не добавляй от себя."
                .into(),
        },
    ]
}

/// Запись в библиотеке.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    /// Идентификатор = имя каталога в recordings/.
    pub id: String,
    pub title: String,
    /// Unix-время создания.
    pub created_at: i64,
    /// Длительность, с.
    pub duration: f32,
    /// "mic" или "import".
    pub source: String,
    /// Все транскрипции по порядку; активная — последняя.
    pub transcripts: Vec<Transcript>,
    /// Исходный файл (путь) для импортированных/найденных в папке записей; пусто для микрофона.
    #[serde(default)]
    pub origin: String,
    /// Результаты ИИ-действий (Markdown). Оригинал транскрипции не меняется.
    #[serde(default)]
    pub ai_results: Vec<AiResult>,
}

impl Item {
    /// Актуальная (последняя) транскрипция.
    pub fn transcript(&self) -> Option<&Transcript> {
        self.transcripts.last()
    }
}

/// Собрать текст из слов с учётом флага `join` (без пробела перед словом).
pub fn join_words(words: &[Word]) -> String {
    let mut out = String::new();
    for (i, w) in words.iter().enumerate() {
        if i > 0 && !w.join && !out.ends_with(' ') && !out.ends_with('\n') {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out
}

/// Корневой каталог данных приложения.
pub fn data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("DICTAPHONE_DATA_DIR")
        && !d.trim().is_empty()
    {
        return PathBuf::from(d);
    }
    #[cfg(target_os = "android")]
    {
        if let Some(d) = rune::android::files_dir() {
            return d.join("dictaphone");
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(d) = std::env::var("APPDATA") {
            return PathBuf::from(d).join("dictaphone");
        }
    }
    #[cfg(all(unix, not(target_os = "android"), not(target_os = "macos")))]
    {
        if let Ok(d) = std::env::var("XDG_DATA_HOME") {
            return PathBuf::from(d).join("dictaphone");
        }
    }
    std::env::current_dir()
        .unwrap_or_else(|_| PathBuf::from("."))
        .join("dictaphone-data")
}

/// Папка записей проекта по умолчанию.
pub fn recordings_dir() -> PathBuf {
    data_dir().join("recordings")
}

/// Проект по умолчанию — `%APPDATA%\\dictaphone\\recordings`.
pub fn default_project() -> PathBuf {
    recordings_dir()
}

/// Каталог одной записи внутри папки проекта.
pub fn item_dir_in(root: &Path, id: &str) -> PathBuf {
    root.join(id)
}

pub fn item_dir(id: &str) -> PathBuf {
    item_dir_in(&default_project(), id)
}

/// Путь к аудио записи внутри папки проекта.
pub fn audio_path_in(root: &Path, id: &str) -> PathBuf {
    item_dir_in(root, id).join("audio.wav")
}

pub fn audio_path(id: &str) -> PathBuf {
    audio_path_in(&default_project(), id)
}

fn meta_path_in(root: &Path, id: &str) -> PathBuf {
    item_dir_in(root, id).join("meta.json")
}

/// Имя проекта — имя папки.
pub fn project_name(root: &Path) -> String {
    if root == default_project() {
        return "Мои записи".to_string();
    }
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| root.display().to_string())
}

/// Файл со списком открытых проектов.
fn projects_file() -> PathBuf {
    data_dir().join("projects.json")
}

#[derive(Default, Serialize, Deserialize)]
struct ProjectsFile {
    #[serde(default)]
    projects: Vec<String>,
    #[serde(default)]
    last: Option<String>,
}

/// Открытые проекты (папки) и последний выбранный; по умолчанию — папка записей.
pub fn load_projects() -> (Vec<PathBuf>, Option<PathBuf>) {
    let default = default_project();
    let Ok(bytes) = fs::read(projects_file()) else {
        return (vec![default], None);
    };
    let Ok(cfg) = serde_json::from_slice::<ProjectsFile>(&bytes) else {
        return (vec![default], None);
    };
    let mut projects: Vec<PathBuf> = cfg
        .projects
        .into_iter()
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    if projects.is_empty() {
        projects.push(default);
    }
    let last = cfg.last.map(PathBuf::from).filter(|p| projects.contains(p));
    (projects, last)
}

/// Запомнить список проектов и выбранный.
pub fn save_projects(projects: &[PathBuf], last: Option<&Path>) -> Result<(), String> {
    let cfg = ProjectsFile {
        projects: projects
            .iter()
            .map(|p| p.display().to_string())
            .collect(),
        last: last.map(|p| p.display().to_string()),
    };
    let dir = data_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("не удалось создать каталог: {e}"))?;
    let json = serde_json::to_vec_pretty(&cfg).map_err(|e| e.to_string())?;
    fs::write(projects_file(), json).map_err(|e| format!("не удалось сохранить projects.json: {e}"))
}

/// Пользовательские настройки (тема, визуализация, язык, эндпоинт).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SettingsFile {
    #[serde(default = "default_vis")]
    pub vis: String,
    #[serde(default = "default_theme")]
    pub theme: String,
    #[serde(default = "default_lang")]
    pub lang: String,
    #[serde(default = "default_mode")]
    pub endpoint_mode: String,
    #[serde(default)]
    pub endpoint: String,
    /// Настройки сферы визуализации.
    #[serde(default)]
    pub sphere: crate::vis::SphereParams,
    /// «Сфера динамическая» (порт dotsphere) — параметры из params.json пользователя.
    #[serde(default)]
    pub dots: crate::vis::DotSphereParams,
    /// Сила размытия «стекла» всплывающих окон (0 — выключено).
    #[serde(default = "default_blur")]
    pub blur: f32,
    /// Отдельная сила размытия для карточки записи (расширенный просмотр).
    #[serde(default = "default_blur")]
    pub blur_detail: f32,
    /// «Длинный режим»: Общее слева, Записи и Настройки — справа (широкое окно).
    #[serde(default)]
    pub wide: bool,
    /// Своя тема: цвет фона и акцента (0xRRGGBB), тема `custom`.
    #[serde(default = "default_custom_bg")]
    pub custom_bg: u32,
    #[serde(default = "default_custom_accent")]
    pub custom_accent: u32,
    /// ИИ-обработка расшифровок: движок local | cloud.
    #[serde(default = "default_llm_engine")]
    pub llm_engine: String,
    #[serde(default = "default_llm_cli")]
    pub llm_cli: String,
    #[serde(default)]
    pub llm_model: String,
    #[serde(default = "default_llm_threads")]
    pub llm_threads: u32,
    #[serde(default)]
    pub llm_endpoint: String,
    #[serde(default)]
    pub llm_cloud_model: String,
    #[serde(default)]
    pub llm_key: String,
    #[serde(default = "default_true")]
    pub llm_auto: bool,
    #[serde(default = "default_llm_max")]
    pub llm_max_tokens: u32,
    /// ИИ-действия (кнопки в карточке записи).
    #[serde(default = "default_ai_actions")]
    pub ai_actions: Vec<AiAction>,
    /// Последняя ссылка/репозиторий для скачивания модели.
    #[serde(default)]
    pub llm_url: String,
}

fn default_custom_bg() -> u32 {
    0x0708_0B
}
fn default_custom_accent() -> u32 {
    0x4F8E_F7
}

fn default_llm_engine() -> String {
    "local".into()
}
fn default_llm_cli() -> String {
    crate::llm::default_cli()
}
fn default_llm_threads() -> u32 {
    8
}
fn default_true() -> bool {
    true
}
fn default_llm_max() -> u32 {
    2048
}

fn default_blur() -> f32 {
    40.0
}

fn default_vis() -> String {
    "dots".into()
}
fn default_theme() -> String {
    "neon".into()
}
fn default_lang() -> String {
    "ru".into()
}
fn default_mode() -> String {
    "local".into()
}

impl Default for SettingsFile {
    fn default() -> Self {
        Self {
            vis: default_vis(),
            theme: default_theme(),
            lang: default_lang(),
            endpoint_mode: default_mode(),
            endpoint: String::new(),
            sphere: crate::vis::SphereParams::default(),
            dots: crate::vis::DotSphereParams::default(),
            blur: default_blur(),
            blur_detail: default_blur(),
            wide: true,
            custom_bg: default_custom_bg(),
            custom_accent: default_custom_accent(),
            llm_engine: default_llm_engine(),
            llm_cli: default_llm_cli(),
            llm_model: String::new(),
            llm_threads: default_llm_threads(),
            llm_endpoint: String::new(),
            llm_cloud_model: String::new(),
            llm_key: String::new(),
            llm_auto: default_true(),
            llm_max_tokens: default_llm_max(),
            ai_actions: default_ai_actions(),
            llm_url: String::new(),
        }
    }
}

fn settings_file() -> PathBuf {
    data_dir().join("settings.json")
}

/// Прочитать настройки (при отсутствии/ошибке — значения по умолчанию).
pub fn load_settings() -> SettingsFile {
    fs::read(settings_file())
        .ok()
        .and_then(|b| serde_json::from_slice::<SettingsFile>(&b).ok())
        .unwrap_or_default()
}

/// Сохранить настройки.
pub fn save_settings(cfg: &SettingsFile) -> Result<(), String> {
    let dir = data_dir();
    fs::create_dir_all(&dir).map_err(|e| format!("не удалось создать каталог: {e}"))?;
    let json = serde_json::to_vec_pretty(cfg).map_err(|e| e.to_string())?;
    fs::write(settings_file(), json).map_err(|e| format!("не удалось сохранить settings.json: {e}"))
}

/// Записать моно-дорожку как 16-битный PCM WAV (16 кГц).
pub fn write_wav(path: &Path, samples: &[f32]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("не удалось создать каталог: {e}"))?;
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).map_err(|e| format!("WAV: {e}"))?;
    for &s in samples {
        let v = (s.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        writer.write_sample(v).map_err(|e| format!("WAV: {e}"))?;
    }
    writer.finalize().map_err(|e| format!("WAV: {e}"))
}

/// Прочитать наш WAV (16 кГц, моно) в f32.
pub fn read_wav(path: &Path) -> Result<Vec<f32>, String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| format!("WAV: {e}"))?;
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let raw: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| format!("WAV: {e}"))?
        }
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| format!("WAV: {e}"))?,
    };
    let mono: Vec<f32> = if channels == 1 {
        raw
    } else {
        raw.chunks(channels)
            .map(|f| f.iter().sum::<f32>() / channels as f32)
            .collect()
    };
    // На всякий случай: файл должен быть 16 кГц, но если нет — пересэмплируем.
    if spec.sample_rate == SAMPLE_RATE {
        Ok(mono)
    } else {
        Ok(crate::audio::resample(&mono, spec.sample_rate, SAMPLE_RATE))
    }
}

/// Сохранить метаданные записи в папку проекта.
pub fn save_item_in(root: &Path, item: &Item) -> Result<(), String> {
    let dir = item_dir_in(root, &item.id);
    fs::create_dir_all(&dir).map_err(|e| format!("не удалось создать каталог: {e}"))?;
    let json = serde_json::to_vec_pretty(item).map_err(|e| e.to_string())?;
    let tmp = dir.join("meta.json.tmp");
    fs::write(&tmp, &json).map_err(|e| format!("не удалось записать meta.json: {e}"))?;
    fs::rename(&tmp, meta_path_in(root, &item.id))
        .map_err(|e| format!("не удалось сохранить meta.json: {e}"))
}

/// Сохранить метаданные записи в проект по умолчанию.
pub fn save_item(item: &Item) -> Result<(), String> {
    save_item_in(&default_project(), item)
}

/// Удалить запись с диска (в папке проекта).
pub fn delete_item_in(root: &Path, id: &str) -> Result<(), String> {
    let dir = item_dir_in(root, id);
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("не удалось удалить запись: {e}"))?;
    }
    Ok(())
}

pub fn delete_item(id: &str) -> Result<(), String> {
    delete_item_in(&default_project(), id)
}

/// Загрузить библиотеку проекта (новые записи первыми).
pub fn load_library_in(root: &Path) -> Vec<Item> {
    let mut items = Vec::new();
    let Ok(rd) = fs::read_dir(root) else {
        return items;
    };
    for entry in rd.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let meta = entry.path().join("meta.json");
        if let Ok(bytes) = fs::read(&meta)
            && let Ok(item) = serde_json::from_slice::<Item>(&bytes)
            && entry.path().join("audio.wav").is_file()
        {
            items.push(item);
        }
    }
    items.sort_by(|a, b| b.created_at.cmp(&a.created_at));
    items
}

/// Загрузить библиотеку проекта по умолчанию.
pub fn load_library() -> Vec<Item> {
    load_library_in(&default_project())
}

/// Уникальный id для новой записи (время в мс + счётчик внутри процесса).
pub fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static SEQ: AtomicU32 = AtomicU32::new(0);
    let ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("{ms}-{}", SEQ.fetch_add(1, Ordering::Relaxed))
}

/// Текущее unix-время, с.
pub fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Заголовок по умолчанию для записи с микрофона.
pub fn default_title(unix: i64) -> String {
    use chrono::TimeZone;
    chrono::Local
        .timestamp_opt(unix, 0)
        .single()
        .map(|d| format!("Запись {}", d.format("%d.%m.%Y %H:%M")))
        .unwrap_or_else(|| "Запись".to_string())
}

/// Все аудиофайлы в папке проекта (рекурсивно), кроме каталогов записей диктофона.
pub fn find_audio_files(root: &Path) -> Vec<PathBuf> {
    // Если сама папка — это каталог записи (meta.json + audio.wav), ничего не сканируем.
    if root.join("meta.json").is_file() && root.join("audio.wav").is_file() {
        return Vec::new();
    }
    let mut out = Vec::new();
    walk_audio(root, &mut out, 0);
    out.sort();
    out
}

fn walk_audio(dir: &Path, out: &mut Vec<PathBuf>, depth: usize) {
    if depth > 12 {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let name = p
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if p.is_dir() {
            // Каталог нашей записи (meta.json + audio.wav) и скрытые папки пропускаем.
            if p.join("meta.json").is_file() && p.join("audio.wav").is_file() {
                continue;
            }
            if name.starts_with('.') {
                continue;
            }
            walk_audio(&p, out, depth + 1);
        } else if let Some(ext) = p.extension().and_then(|e| e.to_str())
            && crate::audio::is_audio_ext(ext)
        {
            out.push(p);
        }
    }
}