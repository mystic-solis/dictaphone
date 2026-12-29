//! Состояние приложения, фоновые задачи и обработчики событий.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rune::{AppSpec, Pixels, TextEdit, Tx, Waker};

use crate::asr;
use crate::llm;
use crate::audio::{self, Player, Recorder};
use crate::store::{self, Item, SAMPLE_RATE, Transcript};
use crate::view;
use crate::vis::{self, VisMode};

/// Файл экспорта/импорта настроек визуализации («Сфера» + «Динамическая сфера» + размытие).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
struct VisPreset {
    #[serde(default)]
    vis: String,
    #[serde(default)]
    sphere: vis::SphereParams,
    #[serde(default)]
    dots: vis::DotSphereParams,
    #[serde(default)]
    blur: Option<f32>,
}

/// Сообщения из фоновых потоков в UI.
#[derive(Clone, Debug)]
pub enum Msg {
    /// Новая запись в библиотеке (микрофон, импорт или сканирование папки).
    Added {
        item: Item,
        from: AddedFrom,
        root: PathBuf,
    },
    /// Прогресс сканирования папки проекта.
    ScanProgress {
        root: PathBuf,
        done: usize,
        total: usize,
        name: String,
    },
    /// Сканирование папки проекта завершено.
    ScanDone {
        root: PathBuf,
        added: usize,
        total: usize,
    },
    /// Прогресс транскрипции.
    Progress {
        id: String,
        stage: String,
        frac: Option<f32>,
    },
    /// Транскрипция готова.
    Transcript { id: String, transcript: Transcript },
    /// Задача отменена пользователем.
    Cancelled { id: String },
    /// Ошибка транскрипции.
    Failed { id: String, error: String },
    /// Ошибка импорта файла.
    ImportFailed(String),
    /// Частичный текст живой транскрипции идущей записи.
    Live {
        rec_id: String,
        text: String,
        final_part: usize,
    },
    /// Живая транскрипция завершена (запись остановлена).
    LiveFinal {
        id: String,
        transcript: Option<Transcript>,
    },
    /// Живое распознавание не запустилось.
    LiveFailed(String),
    /// ИИ-действие над записью готово (Markdown).
    AiDone {
        id: String,
        action: String,
        prompt: String,
        md: String,
        model: String,
    },
    /// Ошибка ИИ-обработки.
    AiFailed {
        id: String,
        error: String,
    },
    /// Прогресс скачивания модели.
    ModelProgress {
        name: String,
        frac: Option<f32>,
        mb: f32,
    },
    /// Модель скачана.
    ModelDone {
        path: String,
    },
    /// Не удалось скачать модель.
    ModelFailed(String),
    /// Файл модели скопирован в хранилище приложения (Android SAF).
    ModelCopied(Result<String, String>),
    /// Разовое уведомление (тост).
    Notice(String),
}

/// Откуда пришла новая запись.
#[derive(Clone, Copy, Debug)]
pub enum AddedFrom {
    Mic,
    Import,
    Scan,
}

/// Статус сканирования папки проекта (для UI).
pub struct ScanUi {
    pub done: usize,
    pub total: usize,
    pub name: String,
}

/// Очередь сообщений + waker, которым фоновые потоки будят окно.
#[derive(Clone, Default)]
pub struct Inbox {
    queue: Arc<Mutex<Vec<Msg>>>,
    waker: Arc<Mutex<Option<Waker>>>,
}

impl Inbox {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_waker(&self, waker: Waker) {
        if let Ok(mut slot) = self.waker.lock() {
            *slot = Some(waker);
        }
    }

    pub fn push(&self, msg: Msg) {
        if let Ok(mut q) = self.queue.lock() {
            q.push(msg);
        }
        let waker = self.waker.lock().ok().and_then(|g| g.clone());
        if let Some(w) = waker {
            w();
        }
    }

    /// Забрать накопленные сообщения (используется UI и CLI-проверками).
    pub fn take(&self) -> Vec<Msg> {
        self.queue
            .lock()
            .map(|mut q| std::mem::take(&mut *q))
            .unwrap_or_default()
    }
}

/// Активная задача транскрипции для записи.
pub struct Job {
    pub stage: String,
    pub frac: Option<f32>,
    pub cancel: Arc<AtomicBool>,
}

/// Состояние идущей записи.
pub struct RecordUi {
    /// id будущей записи (создаётся в начале записи, чтобы привязать живую транскрипцию).
    pub id: String,
    pub recorder: Recorder,
    pub elapsed: f32,
    pub level: f32,
    last_elapsed: f32,
    last_level: f32,
}

/// Всплывающее уведомление; `open_id` — запись, которую откроет нажатие на тост.
pub struct Toast {
    pub text: String,
    pub at: Instant,
    pub open_id: Option<String>,
}

/// Текст живой транскрипции идущей записи.
pub struct LiveText {
    pub text: String,
    pub final_part: usize,
}

pub struct State {
    /// Открытые проекты — папки со своими записями.
    pub projects: Vec<PathBuf>,
    /// Индекс текущего проекта в `projects`.
    pub project: usize,
    /// Библиотека записей текущего проекта (новые первыми).
    pub items: Vec<Item>,
    /// Выбранная запись.
    pub selected: Option<String>,
    /// Язык распознавания.
    pub lang: String,
    /// Ширина окна в pt (ставится через on_layout_tx для адаптива).
    pub width: f32,
    /// Высота окна в pt (ставится через on_layout_tx).
    pub height: f32,
    /// Идёт запись с микрофона.
    pub recording: Option<RecordUi>,
    /// Сохраняется только что остановленная запись.
    pub saving: bool,
    /// Плеер.
    pub player: Option<Player>,
    pub play_progress: f32,
    /// Задачи транскрипции по id записи.
    pub jobs: HashMap<String, Job>,
    /// Последняя ошибка по id записи.
    pub errors: HashMap<String, String>,
    pub inbox: Inbox,
    /// Тост (текст, момент появления, опционально запись для открытия по нажатию).
    pub toast: Option<Toast>,
    /// Идёт перетаскивание файла над окном.
    pub drop_hover: bool,
    /// Сколько импортов в работе.
    pub busy_imports: usize,
    /// Идёт сканирование папки текущего проекта.
    pub scan: Option<ScanUi>,
    /// Текст живой транскрипции идущей записи.
    pub live: Option<LiveText>,
    /// Поток живой транскрипции идущей записи.
    live_rec: Option<asr::Live>,
    /// Поле названия выбранной записи (переименование).
    pub title_edit: TextEdit,
    /// Транскрипт, пришедший раньше, чем запись появилась в библиотеке.
    pending_transcript: Option<(String, Transcript)>,
    /// Ввод имени нового проекта (Android: папку выбираем по имени внутри хранилища приложения).
    pub new_project: Option<TextEdit>,
    /// Индекс проекта в режиме редактирования (карандаш).
    pub editing_project: Option<usize>,
    /// Поле нового имени проекта.
    pub project_name_edit: TextEdit,

    // ---- новый UI (по макету «Диктофон v6») ----
    /// Нижняя вкладка: 0 — «Общее», 1 — «Записи».
    pub tab: usize,
    /// Поиск по записям (название и текст).
    pub search: TextEdit,
    pub query: String,
    /// Визуализация записи.
    pub vis_mode: VisMode,
    /// Тема оформления: neon | light | graphite | mint.
    pub theme: String,
    /// Своя тема: фон и акцент (0xRRGGBB).
    pub custom_bg: u32,
    pub custom_accent: u32,
    /// Распознавание: local | remote (свой сервер).
    pub endpoint_mode: String,
    pub endpoint: String,
    /// Поле ввода адреса эндпоинта в настройках.
    pub endpoint_edit: TextEdit,
    /// Настройки ИИ-обработки расшифровок.
    pub llm: llm::LlmConfig,
    pub llm_ep_edit: TextEdit,
    pub llm_model_edit: TextEdit,
    pub llm_key_edit: TextEdit,
    /// Вкладка карточки записи: 0 — оригинал, 1.. — результаты ИИ-действий.
    pub detail_tab: usize,
    /// Редактирование результата ИИ-действия.
    pub ai_editing: bool,
    pub ai_edit: TextEdit,
    /// Редактирование оригинальной расшифровки вручную.
    pub tr_editing: bool,
    pub tr_edit: TextEdit,
    /// Подвкладка настроек: 0 — общие, 1 — ИИ (ASR, LLM, действия).
    pub settings_tab: u8,
    /// ИИ-действия (копия из settings.json) и поля их редактирования.
    pub ai_actions: Vec<store::AiAction>,
    pub act_edits: Vec<(TextEdit, TextEdit)>,
    /// Ссылка на модель для скачивания и текущая загрузка (имя, доля).
    pub llm_url_edit: TextEdit,
    pub llm_dl: Option<(String, f32)>,
    /// Движок визуализации и его текстура-пиксели.
    pub vis: vis::Vis,
    pub pixels: Pixels,
    vis_buf: Vec<u8>,
    /// Мини-превью визуализации в настройках (живое, тот же рендер).
    pub preview: Pixels,
    preview_buf: Vec<u8>,
    vis_prev: vis::Vis,
    vis_size: (u32, u32),
    vis_t0: Instant,
    /// Момент последнего кадра визуализации (ограничение ~30 fps).
    last_frame: Instant,
    vis_last: Instant,
    /// Сглаженные полосы bass/mid/high для визуализации.
    pub bands: [f32; 3],
    /// Настройки визуализаций (сохраняются в settings.json).
    pub sphere: vis::SphereParams,
    pub dot_sphere: vis::DotSphereParams,
    /// Размытие «стекла» всплывающих окон, 0 — без размытия.
    pub blur: f32,
    /// Размытие стекла карточки записи (отдельная настройка).
    pub blur_detail: f32,
    /// «Длинный режим»: Общее слева, Записи и Настройки справа (широкое окно).
    pub wide: bool,
}

impl Default for State {
    fn default() -> Self {
        let (projects, last) = store::load_projects();
        let project = last
            .and_then(|p| projects.iter().position(|x| *x == p))
            .unwrap_or(0);
        let items = store::load_library_in(&projects[project]);
        let cfg = store::load_settings();
        Self {
            projects,
            project,
            items,
            selected: None,
            width: 440.0,
            height: 820.0,
            recording: None,
            saving: false,
            player: None,
            play_progress: 0.0,
            jobs: HashMap::new(),
            errors: HashMap::new(),
            inbox: Inbox::new(),
            toast: None,
            drop_hover: false,
            busy_imports: 0,
            scan: None,
            live: None,
            live_rec: None,
            title_edit: TextEdit::new(""),
            pending_transcript: None,
            new_project: None,
            editing_project: None,
            project_name_edit: TextEdit::new(""),
            tab: 0,
            search: TextEdit::new(""),
            query: String::new(),
            vis_mode: VisMode::from_str(&cfg.vis),
            theme: cfg.theme.clone(),
            custom_bg: cfg.custom_bg,
            custom_accent: cfg.custom_accent,
            endpoint_mode: cfg.endpoint_mode.clone(),
            endpoint: cfg.endpoint.clone(),
            endpoint_edit: TextEdit::new(cfg.endpoint.clone()),
            llm: llm::LlmConfig {
                engine: cfg.llm_engine.clone(),
                local_cli: cfg.llm_cli.clone(),
                local_model: cfg.llm_model.clone(),
                threads: cfg.llm_threads,
                cloud_endpoint: cfg.llm_endpoint.clone(),
                cloud_model: cfg.llm_cloud_model.clone(),
                cloud_key: cfg.llm_key.clone(),
                auto: cfg.llm_auto,
                max_tokens: cfg.llm_max_tokens,
            },
            llm_ep_edit: TextEdit::new(cfg.llm_endpoint.clone()),
            llm_model_edit: TextEdit::new(cfg.llm_cloud_model.clone()),
            llm_key_edit: TextEdit::new(cfg.llm_key.clone()),
            detail_tab: 0,
            ai_editing: false,
            ai_edit: TextEdit::new(""),
            tr_editing: false,
            tr_edit: TextEdit::new(""),
            settings_tab: 0,
            ai_actions: cfg.ai_actions.clone(),
            act_edits: cfg
                .ai_actions
                .iter()
                .map(|a| (TextEdit::new(a.name.clone()), TextEdit::new(a.prompt.clone())))
                .collect(),
            llm_url_edit: TextEdit::new(cfg.llm_url.clone()),
            llm_dl: None,
            lang: cfg.lang.clone(),
            vis: vis::Vis::new(),
            pixels: Pixels::new(),
            vis_buf: Vec::new(),
            preview: Pixels::new(),
            preview_buf: Vec::new(),
            vis_prev: vis::Vis::new(),
            vis_size: (0, 0),
            vis_t0: Instant::now(),
            last_frame: Instant::now(),
            vis_last: Instant::now(),
            bands: [0.0; 3],
            sphere: cfg.sphere,
            dot_sphere: cfg.dots,
            blur: env_f32("DICTAPHONE_BLUR").unwrap_or(cfg.blur).max(0.0),
            blur_detail: env_f32("DICTAPHONE_BLUR_DETAIL")
                .unwrap_or(cfg.blur_detail)
                .max(0.0),
            wide: cfg.wide,
        }
    }
}



impl State {
    /// Папка текущего проекта.
    pub fn project_root(&self) -> PathBuf {
        self.projects
            .get(self.project)
            .cloned()
            .unwrap_or_else(store::default_project)
    }

    /// Переключиться на проект `idx`.
    pub fn switch_project(&mut self, idx: usize) {
        if idx >= self.projects.len() || idx == self.project {
            return;
        }
        self.flush_title();
        if let Some(player) = self.player.take() {
            let _ = player;
        }
        self.play_progress = 0.0;
        for (_, job) in self.jobs.drain() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.errors.clear();
        self.selected = None;
        self.project = idx;
        self.items = store::load_library_in(&self.project_root());
        self.sync_title_edit();
        let _ = store::save_projects(&self.projects, Some(&self.project_root()));
    }

    /// Открыть папку как проект (или переключиться, если уже открыта).
    pub fn add_project(&mut self, path: PathBuf) {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        // Папка отдельной записи диктофона (meta.json + audio.wav) — не проект.
        if path.join("meta.json").is_file() && path.join("audio.wav").is_file() {
            self.notify("Это папка отдельной записи, выберите родительскую папку");
            return;
        }
        if let Some(idx) = self.projects.iter().position(|p| *p == path) {
            self.switch_project(idx);
            return;
        }
        if let Err(e) = std::fs::create_dir_all(&path) {
            self.notify(format!("Папка проекта: {e}"));
            return;
        }
        self.flush_title();
        if let Some(player) = self.player.take() {
            let _ = player;
        }
        self.play_progress = 0.0;
        for (_, job) in self.jobs.drain() {
            job.cancel.store(true, Ordering::Relaxed);
        }
        self.errors.clear();
        self.selected = None;
        self.projects.push(path);
        self.project = self.projects.len() - 1;
        self.items = store::load_library_in(&self.project_root());
        self.sync_title_edit();
        let _ = store::save_projects(&self.projects, Some(&self.project_root()));
        self.notify("Проект открыт");
        // Просканировать папку: все аудиофайлы внутри → записи проекта.
        self.scan_project();
    }

    /// Выбрать папку проекта: на десктопе — системный диалог, на Android — ввод имени
    /// папки внутри хранилища приложения (`projects/<имя>`).
    pub fn pick_project(&mut self, tx: &mut Tx) {
        #[cfg(target_os = "android")]
        {
            let _ = tx;
            self.new_project = Some(TextEdit::new(""));
            return;
        }
        #[cfg(not(target_os = "android"))]
        {
            let options = rune::FileDialogOptions {
                title: "Папка проекта".into(),
                ..Default::default()
            };
            tx.open_folder(options, |s: &mut State, result, tx| match result {
                Ok(Some(path)) => {
                    s.add_project(path);
                    tx.instant();
                }
                Ok(None) => {}
                Err(e) => s.notify(format!("Диалог недоступен: {e}")),
            });
        }
    }

    /// Создать проект по имени (Android): папка в `data_dir()/projects/<имя>`.
    pub fn create_project_from_input(&mut self) {
        let Some(edit) = self.new_project.take() else {
            return;
        };
        let raw = edit.text.trim().to_string();
        if raw.is_empty() {
            self.notify("Введите имя проекта");
            return;
        }
        let safe: String = raw
            .chars()
            .map(|c| match c {
                '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
                c if c.is_whitespace() => '_',
                c => c,
            })
            .collect();
        let path = store::data_dir().join("projects").join(safe);
        self.add_project(path);
    }

    /// Отмена ввода имени проекта.
    pub fn cancel_new_project(&mut self) {
        self.new_project = None;
    }

    /// Войти в режим редактирования проекта (карандаш).
    pub fn begin_edit_project(&mut self, idx: usize) {
        let Some(path) = self.projects.get(idx) else {
            return;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.project_name_edit = TextEdit::new(name);
        self.editing_project = Some(idx);
    }

    /// Выйти из режима редактирования без изменений.
    pub fn cancel_edit_project(&mut self) {
        self.editing_project = None;
    }

    /// Переименовать папку проекта.
    pub fn commit_edit_project(&mut self) {
        let Some(idx) = self.editing_project.take() else {
            return;
        };
        let name = self.project_name_edit.text.trim().to_string();
        let Some(old) = self.projects.get(idx).cloned() else {
            return;
        };
        let cur = old
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name == cur {
            return;
        }
        if name.is_empty() {
            self.notify("Имя проекта не может быть пустым");
            return;
        }
        if name.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|']) {
            self.notify("Имя содержит недопустимые символы");
            return;
        }
        let Some(parent) = old.parent() else {
            self.notify("Не удалось переименовать папку");
            return;
        };
        let new_path = parent.join(&name);
        if new_path.exists() {
            self.notify("Папка с таким именем уже существует");
            return;
        }
        match std::fs::rename(&old, &new_path) {
            Ok(()) => {
                let path = std::fs::canonicalize(&new_path).unwrap_or(new_path);
                self.projects[idx] = path;
                let _ = store::save_projects(&self.projects, Some(&self.project_root()));
                self.notify("Проект переименован");
            }
            Err(e) => self.notify(format!("Не удалось переименовать папку: {e}")),
        }
    }

    /// Убрать проект из списка (файлы на диске не трогаем).
    pub fn delete_project(&mut self, idx: usize) {
        if idx >= self.projects.len() {
            return;
        }
        self.editing_project = None;
        let was_current = idx == self.project;
        self.projects.remove(idx);
        if self.projects.is_empty() {
            self.projects.push(store::default_project());
            self.project = 0;
        } else if was_current {
            self.project = idx.min(self.projects.len() - 1);
        } else if idx < self.project {
            self.project -= 1;
        }
        if was_current || self.selected_item().is_none() {
            self.project = self.project.min(self.projects.len() - 1);
            if let Some(player) = self.player.take() {
                let _ = player;
            }
            self.play_progress = 0.0;
            for (_, job) in self.jobs.drain() {
                job.cancel.store(true, Ordering::Relaxed);
            }
            self.errors.clear();
            self.selected = None;
            self.items = store::load_library_in(&self.project_root());
            self.sync_title_edit();
        }
        let _ = store::save_projects(&self.projects, Some(&self.project_root()));
        self.notify("Проект убран из списка (файлы не удалены)");
    }

    /// Сохранить название выбранной записи, если оно изменено в поле.
    fn flush_title(&mut self) {
        let Some(id) = self.selected.clone() else {
            return;
        };
        let title = self.title_edit.text.trim().to_string();
        if title.is_empty() {
            return;
        }
        let root = self.project_root();
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id)
            && item.title != title
        {
            item.title = title;
            if let Err(e) = store::save_item_in(&root, item) {
                self.notify(e);
            }
        }
    }

    // -- новый UI (макет v6) ------------------------------------------------

    /// Сохранить настройки на диск.
    pub fn persist_settings(&mut self) {
        let cfg = store::SettingsFile {
            vis: self.vis_mode.as_str().to_string(),
            theme: self.theme.clone(),
            custom_bg: self.custom_bg,
            custom_accent: self.custom_accent,
            lang: self.lang.clone(),
            endpoint_mode: self.endpoint_mode.clone(),
            endpoint: self.endpoint.clone(),
            sphere: self.sphere,
            dots: self.dot_sphere,
            blur: self.blur,
            blur_detail: self.blur_detail,
            wide: self.wide,
            llm_engine: self.llm.engine.clone(),
            llm_cli: self.llm.local_cli.clone(),
            llm_model: self.llm.local_model.clone(),
            llm_threads: self.llm.threads,
            llm_endpoint: self.llm.cloud_endpoint.clone(),
            llm_cloud_model: self.llm.cloud_model.clone(),
            llm_key: self.llm.cloud_key.clone(),
            llm_auto: self.llm.auto,
            llm_max_tokens: self.llm.max_tokens,
            ai_actions: self.ai_actions.clone(),
            llm_url: self.llm_url_edit.text.trim().to_string(),
        };
        if let Err(e) = store::save_settings(&cfg) {
            self.notify(e);
        }
    }

    /// Переключить нижнюю вкладку (0 — Общее, 1 — Записи).
    pub fn set_tab(&mut self, tab: usize) {
        if self.tab != tab {
            self.flush_title();
            if self.tab == 2 {
                // уходим с вкладки настроек — применяем введённые поля
                let ep = self.endpoint_edit.text.clone();
                self.set_endpoint(&ep);
                self.commit_llm_edits();
                self.commit_act_edits();
            }
            self.tab = tab;
            if tab == 2 {
                self.endpoint_edit = TextEdit::new(self.endpoint.clone());
                self.llm_ep_edit = TextEdit::new(self.llm.cloud_endpoint.clone());
                self.llm_model_edit = TextEdit::new(self.llm.cloud_model.clone());
                self.llm_key_edit = TextEdit::new(self.llm.cloud_key.clone());
            }
        }
    }

    /// Выбрать визуализацию записи.
    pub fn set_vis(&mut self, mode: VisMode) {
        self.vis_mode = mode;
        self.persist_settings();
    }

    /// Вкл/выкл «длинный режим» (двухпанельная раскладка на широком окне).
    pub fn set_wide(&mut self, on: bool) {
        self.wide = on;
        self.persist_settings();
    }

    /// Сменить тему оформления.
    pub fn set_theme(&mut self, id: &str) {
        self.theme = id.to_string();
        self.persist_settings();
    }

    /// Сменить язык распознавания.
    pub fn set_lang(&mut self, lang: &str) {
        if self.lang != lang {
            self.lang = lang.to_string();
            self.persist_settings();
        }
    }

    /// Режим распознавания: local | remote.
    pub fn set_endpoint_mode(&mut self, mode: &str) {
        self.endpoint_mode = mode.to_string();
        self.persist_settings();
    }

    /// Установить адрес эндпоинта (допускаются http:// и https://; без схемы — http://).
    pub fn set_endpoint(&mut self, raw: &str) {
        let v = normalize_endpoint(raw);
        match v {
            Some(url) => {
                self.endpoint = url;
                self.persist_settings();
            }
            None => self.notify("Адрес должен начинаться с http:// или https://"),
        }
    }

    /// Открыть детальную карточку записи (со шторкой плеера).
    pub fn open_detail(&mut self, id: &str) {
        self.flush_title();
        if self.selected.as_deref() != Some(id) {
            if let Some(p) = self.player.take() {
                drop(p);
            }
            self.play_progress = 0.0;
            self.selected = Some(id.to_string());
            self.sync_title_edit();
        }
        self.detail_tab = 0;
        self.ai_editing = false;
        self.tr_editing = false;
        self.ensure_player(id);
    }

    /// Закрыть детальную карточку (и остановить плеер).
    pub fn close_detail(&mut self) {
        self.flush_title();
        self.player = None;
        self.play_progress = 0.0;
        self.selected = None;
        self.ai_editing = false;
        self.tr_editing = false;
        self.sync_title_edit();
    }

    /// Создать плеер для записи, если его ещё нет (на паузе).
    pub fn ensure_player(&mut self, id: &str) {
        if self.player.as_ref().is_some_and(|p| p.item_id == id) {
            return;
        }
        self.player = None;
        self.play_progress = 0.0;
        match store::read_wav(&store::audio_path_in(&self.project_root(), id)) {
            Ok(samples) => match Player::play(samples, id.to_string()) {
                Ok(player) => self.player = Some(player),
                Err(e) => self.notify(format!("Плеер: {e}")),
            },
            Err(e) => self.notify(format!("Аудиофайл: {e}")),
        }
    }

    /// Плеер текущей открытой записи (если есть).
    pub fn cur_player(&self) -> Option<&Player> {
        self.player.as_ref()
    }

    /// Кнопка записи: старт → пауза → продолжить.
    pub fn toggle_record(&mut self) {
        match &self.recording {
            None => self.start_recording(),
            Some(rec) => {
                let next = !rec.recorder.is_paused();
                rec.recorder.set_paused(next);
            }
        }
    }

    /// Идёт ли запись (с микрофона).
    pub fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    /// Запись на паузе.
    pub fn is_rec_paused(&self) -> bool {
        self.recording.as_ref().is_some_and(|r| r.recorder.is_paused())
    }

    /// Отфильтрованные записи для вкладки «Записи» (по названию и тексту).
    pub fn filtered(&self) -> Vec<&Item> {
        let q = self.query.trim().to_lowercase();
        self.items
            .iter()
            .filter(|it| {
                if q.is_empty() {
                    return true;
                }
                it.title.to_lowercase().contains(&q)
                    || it
                        .transcript()
                        .is_some_and(|tr| tr.text.to_lowercase().contains(&q))
            })
            .collect()
    }

    /// Обновить визуализацию (вызывается из poll каждый кадр).
    fn render_vis(&mut self, now: f64) {
        let t = self.vis_t0.elapsed().as_secs_f32();
        let dt = (self.vis_last.elapsed().as_secs_f32()).clamp(0.001, 0.1);
        self.vis_last = Instant::now();
        let _ = now;
        // целевые полосы: с микрофона или спокойное «дыхание» в тишине
        let target = if let Some(rec) = &self.recording {
            if rec.recorder.is_paused() {
                [0.0; 3]
            } else {
                rec.recorder.bands()
            }
        } else if self.player.as_ref().is_some_and(|p| p.is_playing()) {
            // при прослушивании в тишине — лёгкое движение
            [
                0.06 + 0.03 * (t * 1.3).sin(),
                0.05 + 0.03 * (t * 1.7 + 1.0).sin(),
                0.04,
            ]
        } else {
            [
                0.06 + 0.03 * (t * 1.3).sin(),
                0.05 + 0.03 * (t * 1.7 + 1.0).sin(),
                0.04,
            ]
        };
        let k = [
            1.0 - (-dt * 6.0).exp(),
            1.0 - (-dt * 7.5).exp(),
            1.0 - (-dt * 10.0).exp(),
        ];
        for i in 0..3 {
            self.bands[i] += (target[i].clamp(0.0, 1.0) - self.bands[i]) * k[i];
        }
        // буфер на весь экран, но не больше 400 px по длинной стороне (апскейл мягкий;
        // иначе на широком окне кадр считается слишком долго)
        let w = self.width.max(120.0);
        let h = self.height.max(200.0);
        let scale = 0.85f32.min(620.0 / w.max(h)).max(0.15);
        let vw = (w * scale).round().max(48.0) as u32;
        let vh = (h * scale).round().max(48.0) as u32;
        let pal = view::palette_for(&self.theme, self.custom_bg, self.custom_accent);
        let accent = [
            (pal.accent.r * 255.0).round() as u8,
            (pal.accent.g * 255.0).round() as u8,
            (pal.accent.b * 255.0).round() as u8,
        ];
        let accent2 = [
            (pal.accent2.r * 255.0).round() as u8,
            (pal.accent2.g * 255.0).round() as u8,
            (pal.accent2.b * 255.0).round() as u8,
        ];
        let bg = [
            (pal.bg.r * 255.0).round() as u8,
            (pal.bg.g * 255.0).round() as u8,
            (pal.bg.b * 255.0).round() as u8,
        ];
        let mut buf = std::mem::take(&mut self.vis_buf);
        self.vis.render(vw, vh, self.vis_mode, t, self.bands, &self.sphere, &self.dot_sphere, accent, accent2, bg, &mut buf);
        self.pixels.set(vw, vh, buf);
        self.vis_size = (vw, vh);
    }

    /// Мини-превью в настройках: тот же рендер визуализации, отдельный буфер 200×200.
    fn render_preview(&mut self) {
        let t = self.vis_t0.elapsed().as_secs_f32();
        let pal = view::palette_for(&self.theme, self.custom_bg, self.custom_accent);
        let accent = [
            (pal.accent.r * 255.0).round() as u8,
            (pal.accent.g * 255.0).round() as u8,
            (pal.accent.b * 255.0).round() as u8,
        ];
        let accent2 = [
            (pal.accent2.r * 255.0).round() as u8,
            (pal.accent2.g * 255.0).round() as u8,
            (pal.accent2.b * 255.0).round() as u8,
        ];
        let bg = [
            (pal.bg.r * 255.0).round() as u8,
            (pal.bg.g * 255.0).round() as u8,
            (pal.bg.b * 255.0).round() as u8,
        ];
        let (vw, vh) = (200u32, 200u32);
        let mut buf = std::mem::take(&mut self.preview_buf);
        self.vis_prev.render(
            vw, vh, self.vis_mode, t, self.bands, &self.sphere,
            &self.dot_sphere, accent, accent2, bg, &mut buf,
        );
        self.preview.set(vw, vh, buf);
    }

    pub fn select(&mut self, id: &str) {
        if self.selected.as_deref() != Some(id) {
            self.flush_title();
            if let Some(player) = self.player.take() {
                let _ = player;
            }
            self.play_progress = 0.0;
            self.selected = Some(id.to_string());
            self.sync_title_edit();
        }
    }

    /// Подставить в поле названия название выбранной записи.
    pub fn sync_title_edit(&mut self) {
        let title = self
            .selected_item()
            .map(|i| i.title.clone())
            .unwrap_or_default();
        self.title_edit = TextEdit::new(title);
    }

    /// Привязать транскрипт к записи (или отложить, если записи ещё нет).
    fn attach_transcript(&mut self, id: &str, transcript: Transcript) {
        let root = self.project_root();
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
            item.transcripts.push(transcript);
            if let Err(e) = store::save_item_in(&root, item) {
                self.notify(e);
            }
            self.notify("Транскрипция готова");
        } else {
            self.pending_transcript = Some((id.to_string(), transcript));
        }
    }

    pub fn selected_item(&self) -> Option<&Item> {
        let id = self.selected.as_deref()?;
        self.items.iter().find(|i| i.id == id)
    }

    pub fn notify(&mut self, text: impl Into<String>) {
        self.toast = Some(Toast {
            text: text.into(),
            at: Instant::now(),
            open_id: None,
        });
    }

    /// Уведомление, нажатие на которое открывает карточку записи.
    pub fn notify_open(&mut self, text: impl Into<String>, id: &str) {
        self.toast = Some(Toast {
            text: text.into(),
            at: Instant::now(),
            open_id: Some(id.to_string()),
        });
    }

    // -- запись ------------------------------------------------------------

    pub fn start_recording(&mut self) {
        if self.recording.is_some() {
            return;
        }
        self.player = None;
        self.play_progress = 0.0;
        #[cfg(target_os = "android")]
        if !crate::android_perm::ensure_record_permission() {
            self.notify("Нужно разрешить доступ к микрофону — подтвердите запрос и нажмите запись ещё раз");
            return;
        }
        match Recorder::start() {
            Ok(recorder) => {
                let id = store::new_id();
                let rate = recorder.rate();
                match asr::Live::start(self.lang.clone(), rate, id.clone(), self.inbox.clone()) {
                    Ok(live) => {
                        self.live_rec = Some(live);
                        self.live = Some(LiveText {
                            text: String::new(),
                            final_part: 0,
                        });
                    }
                    Err(e) => self.notify(e),
                }
                self.selected = None;
                self.toast = None;
                self.notify("Запись запущена");
                self.recording = Some(RecordUi {
                    id,
                    recorder,
                    elapsed: 0.0,
                    level: 0.0,
                    last_elapsed: 0.0,
                    last_level: 0.0,
                });
            }
            Err(e) => self.notify(format!("Микрофон: {e}")),
        }
    }

    pub fn stop_recording(&mut self) {
        let Some(ui) = self.recording.take() else {
            return;
        };
        self.saving = true;
        self.notify("Сохранение записи…");
        // Закрываем поток живой транскрипции: он доработает остаток и пришлёт LiveFinal.
        self.live_rec = None;
        self.live = None;
        let inbox = self.inbox.clone();
        let rec_id = ui.id.clone();
        let root = self.project_root();
        let res = std::thread::Builder::new()
            .name("dictaphone-save".into())
            .spawn(move || match ui.recorder.stop() {
                Ok(samples) => {
                    let id = rec_id;
                    let now = store::now_unix();
                    let item = Item {
                        id: id.clone(),
                        title: store::default_title(now),
                        created_at: now,
                        duration: samples.len() as f32 / SAMPLE_RATE as f32,
                        source: "mic".to_string(),
                        transcripts: Vec::new(),
                        origin: String::new(),
                        ai_results: Vec::new(),
                    };
                    let saved = store::write_wav(&store::audio_path_in(&root, &id), &samples)
                        .and_then(|_| store::save_item_in(&root, &item));
                    match saved {
                        Ok(()) => inbox.push(Msg::Added {
                            item,
                            from: AddedFrom::Mic,
                            root,
                        }),
                        Err(e) => inbox.push(Msg::ImportFailed(format!(
                            "Не удалось сохранить запись: {e}"
                        ))),
                    }
                }
                Err(e) => inbox.push(Msg::ImportFailed(format!("Запись не сохранена: {e}"))),
            });
        if res.is_err() {
            self.saving = false;
            self.notify("Не удалось запустить сохранение записи");
        }
    }

    /// Просканировать папку текущего проекта: все аудиофайлы внутри становятся записями.
    pub fn scan_project(&mut self) {
        let root = self.project_root();
        if !root.is_dir() {
            return;
        }
        self.scan = Some(ScanUi {
            done: 0,
            total: 0,
            name: "поиск аудио…".into(),
        });
        let inbox = self.inbox.clone();
        let res = std::thread::Builder::new()
            .name("dictaphone-scan".into())
            .spawn(move || {
                let files = store::find_audio_files(&root);
                let total = files.len();
                let mut known: std::collections::HashSet<String> = store::load_library_in(&root)
                    .into_iter()
                    .map(|i| i.origin)
                    .filter(|s| !s.is_empty())
                    .collect();
                let mut added = 0usize;
                for (n, path) in files.iter().enumerate() {
                    let name = path
                        .file_name()
                        .map(|s| s.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    inbox.push(Msg::ScanProgress {
                        root: root.clone(),
                        done: n,
                        total,
                        name: name.clone(),
                    });
                    let origin = std::fs::canonicalize(path)
                        .unwrap_or_else(|_| path.clone())
                        .display()
                        .to_string();
                    if known.contains(&origin) {
                        continue;
                    }
                    if let Ok(item) = import_one(path, &root, origin.clone()) {
                        known.insert(origin);
                        added += 1;
                        inbox.push(Msg::Added {
                            item,
                            from: AddedFrom::Scan,
                            root: root.clone(),
                        });
                    }
                }
                inbox.push(Msg::ScanDone { root, added, total });
            });
        if res.is_err() {
            self.scan = None;
            self.notify("Не удалось запустить сканирование папки");
        }
    }

    // -- импорт файлов -----------------------------------------------------

    pub fn import_paths(&mut self, paths: &[PathBuf], tx: &mut Tx) {
        let files: Vec<PathBuf> = paths
            .iter()
            .filter(|p| audio::is_audio_path(p))
            .cloned()
            .collect();
        if files.is_empty() {
            self.notify("Поддерживаются wav, mp3, flac, ogg, opus, m4a, aac");
            return;
        }
        let n = files.len();
        let root = self.project_root();
        for path in files {
            self.busy_imports += 1;
            let inbox = self.inbox.clone();
            let root = root.clone();
            let res = std::thread::Builder::new()
                .name("dictaphone-import".into())
                .spawn(move || {
                    let origin = std::fs::canonicalize(&path)
                        .unwrap_or_else(|_| path.clone())
                        .display()
                        .to_string();
                    let result = import_one(&path, &root, origin);
                    match result {
                        Ok(item) => inbox.push(Msg::Added {
                            item,
                            from: AddedFrom::Import,
                            root,
                        }),
                        Err(e) => inbox.push(Msg::ImportFailed(e)),
                    }
                });
            if res.is_err() {
                self.busy_imports = self.busy_imports.saturating_sub(1);
                self.notify("Не удалось запустить поток импорта");
            }
        }
        tx.instant();
        self.notify(format!("Импорт: {} файл(ов)…", n));
    }

    /// Экспорт настроек сферы в JSON-файл (выбор места через системный диалог).
    pub fn export_vis(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: "Экспорт настроек сферы".into(),
            file_name: Some("sphere-settings.json".into()),
            ..Default::default()
        }
        .filter("JSON", &["json"]);
        tx.pick_save_file(options, |s: &mut State, result, tx| match result {
            Ok(Some(handle)) => {
                let preset = VisPreset {
                    vis: s.vis_mode.as_str().into(),
                    sphere: s.sphere,
                    dots: s.dot_sphere,
                    blur: Some(s.blur),
                };
                let saved = serde_json::to_string_pretty(&preset)
                    .map_err(|e| e.to_string())
                    .and_then(|txt| match handle.path() {
                        Some(path) => std::fs::write(path, txt).map_err(|e| e.to_string()),
                        None => handle.write_bytes(txt.as_bytes()).map_err(|e| e.to_string()),
                    });
                match saved {
                    Ok(()) => s.notify("Настройки сферы экспортированы"),
                    Err(e) => s.notify(format!("Экспорт: {e}")),
                }
                tx.instant();
            }
            Ok(None) => {}
            Err(e) => s.notify(format!("Диалог недоступен: {e}")),
        });
    }

    /// Импорт настроек сферы из JSON-файла.
    pub fn import_vis(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: "Импорт настроек сферы".into(),
            ..Default::default()
        }
        .filter("JSON", &["json"]);
        tx.pick_file(options, |s: &mut State, result, tx| match result {
            Ok(Some(handle)) => {
                let text = match handle.path() {
                    Some(path) => std::fs::read_to_string(path).map_err(|e| e.to_string()),
                    None => handle
                        .read_bytes()
                        .map_err(|e| e.to_string())
                        .and_then(|b| String::from_utf8(b).map_err(|e| e.to_string())),
                };
                match text.and_then(|txt| serde_json::from_str::<VisPreset>(&txt).map_err(|e| e.to_string()))
                {
                    Ok(p) => {
                        s.sphere = p.sphere;
                        s.dot_sphere = p.dots;
                        if let Some(b) = p.blur {
                            s.blur = b.max(0.0);
                        }
                        s.vis_mode = VisMode::from_str(&p.vis);
                        s.persist_settings();
                        s.notify("Настройки сферы импортированы");
                    }
                    Err(e) => s.notify(format!("Импорт: {e}")),
                }
                tx.instant();
            }
            Ok(None) => {}
            Err(e) => s.notify(format!("Диалог недоступен: {e}")),
        });
    }

    // -- ИИ-обработка ---------------------------------------------------------

    /// Применить введённые в настройках поля облачного API и ссылку на модель.
    pub fn commit_llm_edits(&mut self) {
        let mut changed = false;
        let ep = self.llm_ep_edit.text.trim().to_string();
        if ep != self.llm.cloud_endpoint {
            self.llm.cloud_endpoint = ep;
            changed = true;
        }
        let m = self.llm_model_edit.text.trim().to_string();
        if m != self.llm.cloud_model {
            self.llm.cloud_model = m;
            changed = true;
        }
        let k = self.llm_key_edit.text.trim().to_string();
        if k != self.llm.cloud_key {
            self.llm.cloud_key = k;
            changed = true;
        }
        if changed {
            self.persist_settings();
        }
    }

    pub fn set_llm_engine(&mut self, engine: &str) {
        self.llm.engine = engine.to_string();
        self.persist_settings();
    }

    pub fn set_llm_auto(&mut self, on: bool) {
        self.llm.auto = on;
        self.persist_settings();
    }

    pub fn set_llm_threads(&mut self, n: u32) {
        self.llm.threads = n.max(1);
        self.persist_settings();
    }

    /// Переключить подвкладку настроек (0 — общие, 1 — ИИ).
    pub fn set_settings_tab(&mut self, tab: u8) {
        if self.settings_tab == tab {
            return;
        }
        if self.settings_tab == 1 {
            self.commit_llm_edits();
            self.commit_act_edits();
        }
        self.settings_tab = tab;
        if tab == 1 {
            self.sync_act_edits();
        }
    }

    /// Синхронизировать поля редактирования ИИ-действий из `ai_actions`.
    pub fn sync_act_edits(&mut self) {
        self.act_edits = self
            .ai_actions
            .iter()
            .map(|a| (TextEdit::new(a.name.clone()), TextEdit::new(a.prompt.clone())))
            .collect();
    }

    /// Применить отредактированные названия/промпты действий.
    pub fn commit_act_edits(&mut self) {
        let mut changed = false;
        for (i, (ne, pe)) in self.act_edits.iter().enumerate() {
            if let Some(a) = self.ai_actions.get_mut(i) {
                let n = ne.text.trim().to_string();
                let p = pe.text.trim().to_string();
                if !n.is_empty() && a.name != n {
                    a.name = n;
                    changed = true;
                }
                if !p.is_empty() && a.prompt != p {
                    a.prompt = p;
                    changed = true;
                }
            }
        }
        if changed {
            self.persist_settings();
        }
    }

    pub fn add_action(&mut self) {
        self.commit_act_edits();
        self.ai_actions.push(store::AiAction {
            name: format!("Действие {}", self.ai_actions.len() + 1),
            prompt: "Опиши, что должна сделать модель с текстом записи.".into(),
        });
        self.sync_act_edits();
        self.persist_settings();
    }

    pub fn delete_action(&mut self, idx: usize) {
        self.commit_act_edits();
        if idx < self.ai_actions.len() {
            self.ai_actions.remove(idx);
            self.sync_act_edits();
            self.persist_settings();
        }
    }

    pub fn reset_actions(&mut self) {
        self.ai_actions = store::default_ai_actions();
        self.sync_act_edits();
        self.persist_settings();
    }

    /// Выбрать файл локальной модели (.gguf). На Android SAF-файл копируется в хранилище
    /// приложения (llama.cpp умеет открывать только обычный путь на диске).
    pub fn pick_llm_model(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: "Модель GGUF".into(),
            ..Default::default()
        }
        .filter("GGUF", &["gguf"]);
        tx.pick_file(options, |s: &mut State, result, tx| match result {
            Ok(Some(handle)) => {
                if let Some(path) = handle.path() {
                    s.llm.local_model = path.display().to_string();
                    s.persist_settings();
                    s.notify("Модель выбрана");
                } else {
                    let name: String = handle
                        .name()
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' })
                        .collect();
                    let name = if name.is_empty() { "model.gguf".to_string() } else { name };
                    let dir = store::data_dir().join("models");
                    let inbox = s.inbox.clone();
                    s.notify("Копирование модели в хранилище приложения…");
                    let res = std::thread::Builder::new()
                        .name("dictaphone-model-copy".into())
                        .spawn(move || {
                            let r = (|| -> Result<String, String> {
                                std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
                                let dst = dir.join(&name);
                                let tmp = dir.join(format!("{name}.part"));
                                let mut rdr = handle.reader().map_err(|e| e.to_string())?;
                                let mut out = std::fs::File::create(&tmp).map_err(|e| e.to_string())?;
                                std::io::copy(&mut rdr, &mut out).map_err(|e| e.to_string())?;
                                std::fs::rename(&tmp, &dst).map_err(|e| e.to_string())?;
                                Ok(dst.display().to_string())
                            })();
                            inbox.push(Msg::ModelCopied(r));
                        });
                    if res.is_err() {
                        s.notify("Не удалось скопировать модель");
                    }
                }
                tx.instant();
            }
            Ok(None) => {}
            Err(e) => s.notify(format!("Диалог недоступен: {e}")),
        });
    }

    /// Выбрать исполняемый файл llama-cli.
    pub fn pick_llm_cli(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: "llama-cli".into(),
            ..Default::default()
        };
        tx.open_file(options, |s: &mut State, result, tx| match result {
            Ok(Some(path)) => {
                s.llm.local_cli = path.display().to_string();
                s.persist_settings();
                s.notify("llama-cli выбран");
                tx.instant();
            }
            Ok(None) => {}
            Err(e) => s.notify(format!("Диалог недоступен: {e}")),
        });
    }

    /// Скачать GGUF-модель по ссылке/референсу в фоне (в папку данных приложения).
    pub fn start_model_download(&mut self) {
        if self.llm_dl.is_some() {
            self.notify("Загрузка уже идёт");
            return;
        }
        let input = self.llm_url_edit.text.trim().to_string();
        let Some((_, name)) = llm::resolve_model_ref(&input) else {
            self.notify("Укажите ссылку …/file.gguf или owner/repo:file.gguf");
            return;
        };
        self.persist_settings();
        self.llm_dl = Some((name.clone(), 0.0));
        let dir = store::data_dir().join("models");
        let inbox = self.inbox.clone();
        let res = std::thread::Builder::new()
            .name("dictaphone-dl".into())
            .spawn(move || {
                let inbox2 = inbox.clone();
                let name2 = name.clone();
                let res = llm::download_model(&input, &dir, move |done, total| {
                    let frac = total.filter(|t| *t > 0).map(|t| done as f32 / t as f32);
                    let _ = inbox2.push(Msg::ModelProgress {
                        name: name2.clone(),
                        frac,
                        mb: done as f32 / (1024.0 * 1024.0),
                    });
                });
                match res {
                    Ok(path) => {
                        let _ = inbox.push(Msg::ModelDone {
                            path: path.display().to_string(),
                        });
                    }
                    Err(e) => {
                        let _ = inbox.push(Msg::ModelFailed(e));
                    }
                }
            });
        if res.is_err() {
            self.llm_dl = None;
            self.notify("Не удалось запустить загрузку");
        }
    }

    /// Запустить ИИ-действие №`idx` над расшифровкой записи в фоне.
    pub fn start_ai_idx(&mut self, id: &str, idx: usize) {
        self.commit_act_edits();
        let Some(action) = self.ai_actions.get(idx).cloned() else {
            self.notify("Нет такого ИИ-действия");
            return;
        };
        self.run_ai(id, &action.name, &action.prompt);
    }

    /// Перегенерировать результат (по сохранённому в нём промпту/действию).
    pub fn regenerate_ai(&mut self, id: &str, result_idx: usize) {
        let Some(item) = self.items.iter().find(|i| i.id == id) else {
            return;
        };
        let Some(r) = item.ai_results.get(result_idx) else {
            return;
        };
        let name = r.action.clone();
        let prompt = if r.prompt.trim().is_empty() {
            self.ai_actions
                .iter()
                .find(|a| a.name == r.action)
                .map(|a| a.prompt.clone())
                .unwrap_or_else(|| a_default_prompt())
        } else {
            r.prompt.clone()
        };
        self.run_ai(id, &name, &prompt);
    }

    fn run_ai(&mut self, id: &str, action_name: &str, prompt: &str) {
        let Some(item) = self.items.iter().find(|i| i.id == id) else {
            return;
        };
        let Some(tr) = item.transcript() else {
            self.notify("Нет расшифровки для обработки");
            return;
        };
        let text = tr.text.clone();
        if text.trim().is_empty() {
            self.notify("Расшифровка пустая");
            return;
        }
        let cfg = self.llm.clone();
        if cfg.engine == "cloud" {
            if cfg.cloud_endpoint.trim().is_empty() || cfg.cloud_model.trim().is_empty() {
                self.notify("ИИ: укажите адрес и модель облачного API в настройках");
                return;
            }
        } else if cfg.local_model.trim().is_empty()
            || !std::path::Path::new(cfg.local_model.trim()).is_file()
        {
            self.notify("ИИ: выберите GGUF-модель в настройках");
            return;
        }
        if self.jobs.contains_key(id) {
            self.notify("Дождитесь завершения текущей обработки");
            return;
        }
        let model_name = if cfg.engine == "cloud" {
            cfg.cloud_model.trim().to_string()
        } else {
            std::path::Path::new(cfg.local_model.trim())
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.jobs.insert(
            id.to_string(),
            Job {
                stage: format!("ИИ: {action_name}…"),
                frac: None,
                cancel,
            },
        );
        let inbox = self.inbox.clone();
        let id_owned = id.to_string();
        let action_owned = action_name.to_string();
        let prompt_owned = prompt.to_string();
        let res = std::thread::Builder::new()
            .name("dictaphone-ai".into())
            .spawn(move || match crate::llm::process(&text, &prompt_owned, &cfg) {
                Ok(md) => inbox.push(Msg::AiDone {
                    id: id_owned,
                    action: action_owned,
                    prompt: prompt_owned,
                    md,
                    model: model_name,
                }),
                Err(e) => inbox.push(Msg::AiFailed {
                    id: id_owned,
                    error: e,
                }),
            });
        if res.is_err() {
            self.jobs.remove(id);
            self.notify("Не удалось запустить ИИ-обработку");
        }
    }

    /// Открыть результат ИИ для редактирования.
    pub fn start_ai_edit(&mut self, id: &str, result_idx: usize) {
        let md = self
            .items
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.ai_results.get(result_idx))
            .map(|r| r.text.clone())
            .unwrap_or_default();
        self.ai_edit = TextEdit::new(md);
        self.ai_editing = true;
    }

    /// Сохранить отредактированный результат ИИ (оригинал не меняется).
    pub fn save_ai_edit(&mut self, id: &str, result_idx: usize) {
        let md = self.ai_edit.text.clone();
        let root = self.project_root();
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id)
            && let Some(r) = item.ai_results.get_mut(result_idx)
        {
            r.text = md;
            if let Err(e) = store::save_item_in(&root, item) {
                self.notify(e);
            }
        }
        self.ai_editing = false;
        self.notify("Итог сохранён");
    }

    /// Переключить чекбокс `- [ ]` ↔ `- [x]` в Markdown-результате (строка `line_idx`).
    pub fn toggle_ai_checkbox(&mut self, id: &str, result_idx: usize, line_idx: usize) {
        let root = self.project_root();
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id)
            && let Some(r) = item.ai_results.get_mut(result_idx)
        {
            let mut lines: Vec<String> = r.text.lines().map(|s| s.to_string()).collect();
            if let Some(line) = lines.get_mut(line_idx) {
                let t = line.trim_start();
                let lead_len = line.len() - t.len();
                let lead = line[..lead_len].to_string();
                if let Some(rest) = t.strip_prefix("- [ ]") {
                    *line = format!("{lead}- [x]{rest}");
                } else if let Some(rest) = t.strip_prefix("- [x]").or_else(|| t.strip_prefix("- [X]")) {
                    *line = format!("{lead}- [ ]{rest}");
                }
            }
            r.text = lines.join("\n");
            if let Err(e) = store::save_item_in(&root, item) {
                self.notify(e);
            }
        }
    }

    /// Удалить результат ИИ-действия.
    pub fn delete_ai_result(&mut self, id: &str, result_idx: usize) {
        let root = self.project_root();
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id)
            && result_idx < item.ai_results.len()
        {
            item.ai_results.remove(result_idx);
            if let Err(e) = store::save_item_in(&root, item) {
                self.notify(e);
            }
        }
        self.detail_tab = 0;
        self.ai_editing = false;
        self.notify("Результат удалён");
    }

    /// Начать ручное редактирование оригинальной расшифровки.
    pub fn start_tr_edit(&mut self, id: &str) {
        let text = self
            .items
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.transcript())
            .map(|t| t.text.clone())
            .unwrap_or_default();
        self.tr_edit = TextEdit::new(text);
        self.tr_editing = true;
    }

    /// Сохранить отредактированную вручную расшифровку (оригинал правится руками).
    pub fn save_tr_edit(&mut self, id: &str) {
        let text = self.tr_edit.text.clone();
        let root = self.project_root();
        if let Some(item) = self.items.iter_mut().find(|i| i.id == id)
            && let Some(tr) = item.transcripts.last_mut()
        {
            tr.text = text;
            tr.words.clear();
            if let Err(e) = store::save_item_in(&root, item) {
                self.notify(e);
            }
        }
        self.tr_editing = false;
        self.notify("Текст сохранён");
    }

    pub fn pick_files(&mut self, tx: &mut Tx) {
        let options = rune::FileDialogOptions {
            title: "Импорт аудио".into(),
            ..Default::default()
        }
        .filter(
            "Аудио",
            &["wav", "mp3", "flac", "ogg", "oga", "opus", "m4a", "aac", "aiff"],
        );
        #[cfg(target_os = "android")]
        {
            // На Android путь к файлу недоступен (SAF) — читаем через FileHandle.
            tx.pick_files(options, |s: &mut State, result, tx| match result {
                Ok(Some(handles)) => {
                    s.import_handles(handles);
                    tx.instant();
                }
                Ok(None) => {}
                Err(e) => s.notify(format!("Диалог недоступен: {e}")),
            });
        }
        #[cfg(not(target_os = "android"))]
        {
            tx.open_files(options, |s: &mut State, result, tx| match result {
                Ok(Some(paths)) => s.import_paths(&paths, tx),
                Ok(None) => {}
                Err(e) => s.notify(format!("Диалог недоступен: {e}")),
            });
        }
    }

    /// Импорт файлов, полученных как `FileHandle` (Android SAF): читаем байты и декодируем.
    pub fn import_handles(&mut self, handles: Vec<rune::FileHandle>) {
        let root = self.project_root();
        let mut n = 0usize;
        for handle in handles {
            let name = handle.name().to_string();
            let ext = handle.extension().map(|e| e.to_ascii_lowercase());
            if let Some(e) = &ext
                && !audio::is_audio_ext(e)
            {
                continue;
            }
            let bytes = match handle.read_bytes() {
                Ok(b) => b,
                Err(e) => {
                    self.notify(format!("Не удалось прочитать файл: {e}"));
                    continue;
                }
            };
            n += 1;
            self.busy_imports += 1;
            let inbox = self.inbox.clone();
            let root = root.clone();
            let res = std::thread::Builder::new()
                .name("dictaphone-import".into())
                .spawn(move || match import_one_bytes(&name, bytes, ext.as_deref(), &root) {
                    Ok(item) => inbox.push(Msg::Added {
                        item,
                        from: AddedFrom::Import,
                        root,
                    }),
                    Err(e) => inbox.push(Msg::ImportFailed(e)),
                });
            if res.is_err() {
                self.busy_imports = self.busy_imports.saturating_sub(1);
                self.notify("Не удалось запустить поток импорта");
            }
        }
        if n == 0 {
            self.notify("Поддерживаются wav, mp3, flac, ogg, opus, m4a, aac");
        } else {
            self.notify(format!("Импорт: {n} файл(ов)…"));
        }
    }

    // -- транскрипция ------------------------------------------------------

    pub fn start_transcribe(&mut self, id: &str) {
        if self.jobs.contains_key(id) {
            return;
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.errors.remove(id);
        self.jobs.insert(
            id.to_string(),
            Job {
                stage: "Подготовка…".into(),
                frac: None,
                cancel: cancel.clone(),
            },
        );
        asr::spawn_job(
            id.to_string(),
            self.lang.clone(),
            store::audio_path_in(&self.project_root(), id),
            cancel,
            self.inbox.clone(),
        );
    }

    pub fn cancel_job(&mut self, id: &str) {
        if let Some(job) = self.jobs.get_mut(id) {
            job.cancel.store(true, Ordering::Relaxed);
            job.stage = "Отмена…".into();
        }
    }

    // -- воспроизведение ---------------------------------------------------

    pub fn toggle_play(&mut self, id: &str) {
        self.ensure_player(id);
        if let Some(player) = &self.player {
            if player.item_id == id {
                player.toggle();
            }
        }
    }

    // -- удаление ----------------------------------------------------------

    pub fn delete_item(&mut self, id: &str) {
        if let Some(job) = self.jobs.remove(id) {
            job.cancel.store(true, Ordering::Relaxed);
        }
        if let Some(player) = self.player.take() {
            if player.item_id == id {
                self.play_progress = 0.0;
            } else {
                self.player = Some(player);
            }
        }
        self.errors.remove(id);
        if let Err(e) = store::delete_item_in(&self.project_root(), id) {
            self.notify(e);
            return;
        }
        let pos = self.items.iter().position(|i| i.id == id);
        self.items.retain(|i| i.id != id);
        if self.selected.as_deref() == Some(id) {
            let next = pos
                .and_then(|p| self.items.get(p))
                .or_else(|| pos.and_then(|p| p.checked_sub(1)).and_then(|p| self.items.get(p)))
                .map(|i| i.id.clone());
            self.selected = next;
            self.sync_title_edit();
        }
        if self.title_edit.text.trim().is_empty() && self.selected.is_some() {
            self.sync_title_edit();
        }
    }

    // -- сообщения и тик ---------------------------------------------------

    fn apply(&mut self, msg: Msg) -> bool {
        match msg {
            Msg::Added { item, from, root } => {
                match from {
                    AddedFrom::Mic => self.saving = false,
                    AddedFrom::Import => {
                        self.busy_imports = self.busy_imports.saturating_sub(1);
                    }
                    AddedFrom::Scan => {}
                }
                // Запись из другого проекта (например, сканирование шло в фоне) — на диске
                // она уже есть, в текущий список её не подмешиваем.
                if root != self.project_root() {
                    return false;
                }
                let mut item = item;
                let id = item.id.clone();
                // Транскрипт живой записи мог прийти раньше самой записи.
                if let Some((pid, tr)) = self.pending_transcript.take() {
                    if pid == id {
                        item.transcripts.push(tr);
                        let root = self.project_root();
                        if let Err(e) = store::save_item_in(&root, &item) {
                            self.notify(e);
                        }
                    } else {
                        self.pending_transcript = Some((pid, tr));
                    }
                }
                let title = item.title.clone();
                let from_mic = matches!(from, AddedFrom::Mic);
                self.items.insert(0, item);
                if from_mic {
                    self.notify_open(format!("Запись сохранена: {title}"), &id);
                } else {
                    self.notify_open(format!("Добавлена запись: {title}"), &id);
                }
                true
            }
            Msg::AiDone {
                id,
                action,
                prompt,
                md,
                model,
            } => {
                self.jobs.remove(&id);
                self.errors.remove(&id);
                let root = self.project_root();
                let mut idx = None;
                if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
                    if let Some(pos) = item.ai_results.iter().position(|r| r.action == action) {
                        let r = &mut item.ai_results[pos];
                        r.text = md.clone();
                        r.prompt = prompt;
                        r.model = model;
                        r.created_at = store::now_unix();
                        idx = Some(pos);
                    } else {
                        item.ai_results.push(store::AiResult {
                            action,
                            prompt,
                            text: md.clone(),
                            model,
                            created_at: store::now_unix(),
                        });
                        idx = item.ai_results.len().checked_sub(1);
                    }
                    if let Err(e) = store::save_item_in(&root, item) {
                        self.notify(e);
                    }
                }
                if self.selected.as_deref() == Some(id.as_str()) {
                    if let Some(i) = idx {
                        self.detail_tab = i + 1;
                    }
                    if self.ai_editing {
                        self.ai_edit = TextEdit::new(md);
                    }
                }
                self.notify("ИИ-действие выполнено");
                true
            }
            Msg::AiFailed { id, error } => {
                self.jobs.remove(&id);
                self.errors.insert(id, error.clone());
                self.notify(format!("ИИ: {error}"));
                true
            }
            Msg::ModelProgress { name, frac, mb } => {
                if let Some(dl) = &mut self.llm_dl {
                    dl.0 = name;
                    dl.1 = frac.unwrap_or(0.0);
                }
                let _ = mb;
                true
            }
            Msg::ModelDone { path } => {
                self.llm_dl = None;
                self.llm.local_model = path.clone();
                self.persist_settings();
                let name = std::path::Path::new(&path)
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or(path);
                self.notify(format!("Модель скачана: {name}"));
                true
            }
            Msg::ModelFailed(e) => {
                self.llm_dl = None;
                self.notify(format!("Загрузка модели: {e}"));
                true
            }
            Msg::ModelCopied(Ok(path)) => {
                self.llm.local_model = path;
                self.persist_settings();
                self.notify("Модель выбрана");
                true
            }
            Msg::ModelCopied(Err(e)) => {
                self.notify(format!("Модель: {e}"));
                true
            }
            Msg::Progress { id, stage, frac } => {
                if let Some(job) = self.jobs.get_mut(&id) {
                    job.stage = stage;
                    job.frac = frac;
                }
                true
            }
            Msg::Transcript { id, transcript } => {
                self.jobs.remove(&id);
                self.errors.remove(&id);
                let root = self.project_root();
                if let Some(item) = self.items.iter_mut().find(|i| i.id == id) {
                    item.transcripts.push(transcript);
                    if let Err(e) = store::save_item_in(&root, item) {
                        self.notify(e);
                    }
                }
                self.notify("Транскрипция готова");
                if self.llm.auto && !self.ai_actions.is_empty() {
                    self.start_ai_idx(&id, 0);
                }
                true
            }
            Msg::Cancelled { id } => {
                self.jobs.remove(&id);
                self.notify("Транскрипция отменена");
                true
            }
            Msg::Failed { id, error } => {
                self.jobs.remove(&id);
                self.errors.insert(id, error);
                true
            }
            Msg::ImportFailed(e) => {
                self.busy_imports = self.busy_imports.saturating_sub(1);
                self.saving = false;
                self.notify(e);
                true
            }
            Msg::Notice(e) => {
                self.notify(e);
                true
            }
            Msg::ScanProgress {
                root,
                done,
                total,
                name,
            } => {
                if root == self.project_root() {
                    self.scan = Some(ScanUi { done, total, name });
                    return true;
                }
                false
            }
            Msg::ScanDone { root, added, total } => {
                if root == self.project_root() {
                    self.scan = None;
                    if total == 0 {
                        self.notify("В папке нет аудиофайлов");
                    } else if added == 0 {
                        self.notify(format!("Все аудио уже в библиотеке ({total})"));
                    } else {
                        self.notify(format!("Добавлено записей из папки: {added}"));
                    }
                    return true;
                }
                false
            }
            Msg::Live {
                rec_id,
                text,
                final_part,
            } => {
                if self.recording.as_ref().is_some_and(|r| r.id == rec_id) {
                    self.live = Some(LiveText { text, final_part });
                    return true;
                }
                false
            }
            Msg::LiveFinal { id, transcript } => {
                self.live = None;
                if let Some(tr) = transcript {
                    let has_text = !tr.text.trim().is_empty();
                    self.attach_transcript(&id, tr);
                    if self.llm.auto && has_text && !self.ai_actions.is_empty() {
                        self.start_ai_idx(&id, 0);
                    }
                }
                true
            }
            Msg::LiveFailed(e) => {
                self.live_rec = None;
                self.live = None;
                self.notify(format!("Живая транскрипция: {e}"));
                true
            }
        }
    }

    fn tick(&mut self) -> bool {
        let mut changed = false;
        if let Some(rec) = &mut self.recording {
            let fresh = rec.recorder.take_new_raw();
            if !fresh.is_empty()
                && let Some(live) = &mut self.live_rec
            {
                live.push_raw(&fresh);
            }
            rec.elapsed = rec.recorder.elapsed();
            let peak = rec.recorder.take_peak().clamp(0.0, 1.0);
            rec.level = (rec.level * 0.7).max(peak);
            if (rec.elapsed - rec.last_elapsed).abs() >= 0.08 {
                rec.last_elapsed = rec.elapsed;
                changed = true;
            }
            if (rec.level - rec.last_level).abs() >= 0.02 {
                rec.last_level = rec.level;
                changed = true;
            }
        }
        if let Some(player) = &self.player {
            let p = player.progress();
            if (p - self.play_progress).abs() >= 0.004 {
                self.play_progress = p;
                changed = true;
            }
        }
        // поиск по записям: обновляем строку запроса из поля
        if self.query != self.search.text.trim() {
            self.query = self.search.text.trim().to_string();
            changed = true;
        }
        if let Some(t) = &self.toast {
            let life = if t.open_id.is_some() { 5000 } else { 2600 };
            if t.at.elapsed() > Duration::from_millis(life) {
                self.toast = None;
                changed = true;
            }
        }
        // Переименование: название из поля сохраняется в запись (и на диск).
        let before = self.selected_item().map(|i| i.title.clone());
        self.flush_title();
        if before != self.selected_item().map(|i| i.title.clone()) {
            changed = true;
        }
        changed
    }
}

/// Декодировать файл в WAV 16 кГц и положить в библиотеку.
fn import_one(path: &PathBuf, root: &std::path::Path, origin: String) -> Result<Item, String> {
    let samples = audio::decode_to_16k(path)?;
    if samples.len() < SAMPLE_RATE as usize / 10 {
        return Err("Аудио слишком короткое".into());
    }
    let id = store::new_id();
    let now = store::now_unix();
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Импорт".to_string());
    let item = Item {
        id: id.clone(),
        title,
        created_at: now,
        duration: samples.len() as f32 / SAMPLE_RATE as f32,
        source: "import".to_string(),
        transcripts: Vec::new(),
        origin,
        ai_results: Vec::new(),
    };
    store::write_wav(&store::audio_path_in(root, &id), &samples)?;
    store::save_item_in(root, &item)?;
    Ok(item)
}

/// Импорт из байтов (SAF/FileHandle): декодировать, сохранить в папку проекта.
fn import_one_bytes(
    name: &str,
    bytes: Vec<u8>,
    ext: Option<&str>,
    root: &std::path::Path,
) -> Result<Item, String> {
    let samples = audio::decode_bytes_to_16k(bytes, ext)?;
    if samples.len() < SAMPLE_RATE as usize / 10 {
        return Err("Аудио слишком короткое".into());
    }
    let id = store::new_id();
    let now = store::now_unix();
    let stem = name.rsplit_once('.').map(|(s, _)| s).unwrap_or(name);
    let title = if stem.trim().is_empty() {
        "Импорт".to_string()
    } else {
        stem.trim().to_string()
    };
    let item = Item {
        id: id.clone(),
        title,
        created_at: now,
        duration: samples.len() as f32 / SAMPLE_RATE as f32,
        source: "import".to_string(),
        transcripts: Vec::new(),
        origin: String::new(),
        ai_results: Vec::new(),
    };
    store::write_wav(&store::audio_path_in(root, &id), &samples)?;
    store::save_item_in(root, &item)?;
    Ok(item)
}

/// Отладочный override числовой настройки через переменную окружения.
fn env_f32(key: &str) -> Option<f32> {
    std::env::var(key).ok().and_then(|v| v.parse().ok())
}

/// Вызывается каждый кадр; возвращает true, если состояние изменилось.
pub fn poll(s: &mut State, now: f64, tx: &mut Tx) -> bool {
    if std::env::var_os("DICTAPHONE_FRAME_LOG").is_some() {
        use std::sync::atomic::{AtomicU32, Ordering};
        static N: AtomicU32 = AtomicU32::new(0);
        static T0: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        let t0 = T0.get_or_init(std::time::Instant::now);
        let n = N.fetch_add(1, Ordering::Relaxed) + 1;
        if n % 60 == 0 {
            eprintln!("poll: {} calls in {:.2}s", n, t0.elapsed().as_secs_f32());
        }
    }
    let mut changed = false;
    for msg in s.inbox.take() {
        changed |= s.apply(msg);
    }
    changed |= s.tick();
    // Визуализация: кадр не чаще ~30 fps. Pixels::set сам будит окно на отрисовку,
    // а Rune вызывает poll на каждом кадре — без гейта цикл крутится на сотнях fps.
    if s.vis_mode != VisMode::None {
        let interval = Duration::from_millis(33);
        let elapsed = s.last_frame.elapsed();
        if elapsed >= interval {
            s.last_frame = Instant::now();
            s.render_vis(now);
            // мини-превью в настройках — тоже живое
            if s.tab == 2 {
                s.render_preview();
            }
        }
        let left = interval.saturating_sub(s.last_frame.elapsed());
        tx.wake_after(left.max(Duration::from_millis(1)));
    }
    if changed {
        tx.instant();
    }
    if s.recording.is_some() || s.player.is_some() {
        tx.wake_after(Duration::from_millis(80));
    }
    if s.toast.is_some() {
        tx.wake_after(Duration::from_millis(400));
    }
    changed
}

/// Нормализация адреса эндпоинта: http:// и https:// допустимы, без схемы → http://.
pub fn normalize_endpoint(raw: &str) -> Option<String> {
    let v = raw.trim();
    if v.is_empty() {
        return Some(String::new());
    }
    let with_scheme = if v.contains("://") {
        v.to_string()
    } else {
        format!("http://{v}")
    };
    let lower = with_scheme.to_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        Some(with_scheme)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Сцены для headless-снимков и spec
// ---------------------------------------------------------------------------

fn scene_empty(s: &mut State) {
    s.items.clear();
    s.selected = None;
}

fn scene_projects(s: &mut State) {
    s.projects = vec![
        PathBuf::from("C:/Users/lzrz/Audio/Диктофон"),
        PathBuf::from("C:/Users/lzrz/OneDrive/Заметки"),
        PathBuf::from("C:/Users/lzrz/Документы/Встречи"),
    ];
    s.project = 0;
    s.editing_project = Some(1);
    s.project_name_edit = TextEdit::new("Заметки");
    s.items.clear();
    s.selected = None;
}

fn scene_demo(s: &mut State) {
    s.projects = vec![
        PathBuf::from("C:/Users/lzrz/Audio/Диктофон"),
        PathBuf::from("C:/Users/lzrz/OneDrive/Заметки"),
    ];
    s.project = 0;
    let words = vec![
        store::Word {
            text: "Привет,".into(),
            start: 0.4,
            end: 0.7,
            join: false,
        },
        store::Word {
            text: "это".into(),
            start: 0.7,
            end: 0.85,
            join: false,
        },
        store::Word {
            text: "проверка".into(),
            start: 0.85,
            end: 1.3,
            join: false,
        },
        store::Word {
            text: "диктофона".into(),
            start: 1.3,
            end: 2.0,
            join: false,
        },
    ];
    let text = store::join_words(&words);
    s.items = vec![
        Item {
            id: "demo-1".into(),
            title: "Запись 18.12.2025 00:33".into(),
            created_at: 1_766_000_000,
            duration: 42.5,
            source: "mic".into(),
            ai_results: Vec::new(),
            transcripts: vec![Transcript {
                lang: "ru".into(),
                created_at: 1_766_000_100,
                text,
                words,
            }],
            origin: String::new(),
        },
        Item {
            id: "demo-2".into(),
            title: "Встреча команды".into(),
            created_at: 1_765_900_000,
            duration: 754.0,
            source: "import".into(),
            transcripts: Vec::new(),
            origin: String::new(),
            ai_results: Vec::new(),
        },
    ];
    s.selected = None;
    s.tab = 1;
    s.title_edit = rune::TextEdit::new("");
}

fn scene_detail(s: &mut State) {
    scene_demo(s);
    s.selected = Some("demo-1".into());
    s.title_edit = rune::TextEdit::new("Запись 18.12.2025 00:33");
}

fn scene_ai(s: &mut State) {
    scene_detail(s);
    if let Some(it) = s.items.first_mut() {
        it.ai_results = vec![
            store::AiResult {
                action: "Структурировать".into(),
                prompt: String::new(),
                text: "## Список покупок\n\n- [ ] Молоко 2 л\n- [x] Хлеб\n- [ ] Яйца, 10 шт\n\n\
                       ### Напоминания\n\n- Позвонить маме в **19:00**\n- Забрать посылку завтра\n\n\
                       > Купить до пятницы"
                    .into(),
                model: "Qwen3-0.6B".into(),
                created_at: store::now_unix(),
            },
            store::AiResult {
                action: "Кратко".into(),
                prompt: String::new(),
                text: "- Список покупок из трёх позиций\n- Напоминания: звонок и посылка"
                    .into(),
                model: "Qwen3-0.6B".into(),
                created_at: store::now_unix(),
            },
        ];
    }
    s.detail_tab = 1;
}

fn scene_light(s: &mut State) {
    s.theme = "light".into();
    s.vis_mode = VisMode::DotSphere;
    s.tab = 0;
}

fn scene_lightsphere(s: &mut State) {
    s.theme = "light".into();
    s.vis_mode = VisMode::Sphere;
    s.tab = 0;
}

fn scene_newproj(s: &mut State) {
    scene_projects(s);
    s.new_project = Some(TextEdit::new(""));
}

fn scene_toast(s: &mut State) {
    s.toast = Some(Toast {
        text: "Запись сохранена: Запись 29.12.2026 08:51".into(),
        at: Instant::now(),
        open_id: Some("demo-1".into()),
    });
}

fn scene_detail_blur0(s: &mut State) {
    scene_detail(s);
    s.blur = 0.0;
    s.blur_detail = 0.0;
}

fn scene_settings_themes(s: &mut State) {
    scene_settings(s);
    s.settings_tab = 2;
}

fn scene_settings_vis(s: &mut State) {
    scene_settings(s);
    s.settings_tab = 3;
}

fn scene_settings_ai(s: &mut State) {
    scene_settings(s);
    s.settings_tab = 1;
    s.sync_act_edits();
}

fn scene_setdots(s: &mut State) {
    scene_settings(s);
    s.vis_mode = VisMode::DotSphere;
}

fn scene_dots(s: &mut State) {
    s.tab = 0;
    s.vis_mode = VisMode::DotSphere;
}

fn scene_wide(s: &mut State) {
    scene_demo(s);
    s.wide = true;
    s.tab = 1;
}

fn scene_settings(s: &mut State) {
    scene_demo(s);
    s.tab = 2;
    s.endpoint_mode = "remote".into();
    s.endpoint = "http://192.168.1.10:8080/transcribe".into();
    s.endpoint_edit = TextEdit::new(s.endpoint.clone());
}

/// Спецификация приложения (desktop и Android).
pub fn spec() -> AppSpec<State> {
    AppSpec {
        scenes: &[
            ("empty", scene_empty),
            ("demo", scene_demo),
            ("projects", scene_projects),
            ("detail", scene_detail),
            ("settings", scene_settings),
            ("wide", scene_wide),
            ("dots", scene_dots),
            ("setdots", scene_setdots),
            ("ai", scene_ai),
            ("detail0", scene_detail_blur0),
            ("toast", scene_toast),
            ("newproj", scene_newproj),
            ("settings_ai", scene_settings_ai),
            ("settings_themes", scene_settings_themes),
            ("settings_vis", scene_settings_vis),
            ("light", scene_light),
            ("lightsphere", scene_lightsphere),
        ],
        setup: Some(|s: &mut State, waker| s.inbox.set_waker(waker)),
        poll: Some(poll),
        ..AppSpec::new(
            "Диктофон",
            if std::env::var_os("DICTAPHONE_SNAP_WIDE").is_some() {
                (1040.0, 720.0)
            } else {
                (440.0, 820.0)
            },
            State::default,
            view::view,
        )
    }
}

/// Точка входа (общая для Windows и Android).
pub fn start() {
    // Иконка окна/панели задач Windows и Linux (на Android иконка задаётся манифестом).
    #[cfg(not(target_os = "android"))]
    let _ = rune::set_app_icon(include_bytes!("../assets/icon.png"));
    rune::run(spec());
}
/// Промпт по умолчанию (если действие удалено, а результат остался).
pub fn a_default_prompt() -> String {
    store::default_ai_actions()
        .first()
        .map(|a| a.prompt.clone())
        .unwrap_or_else(|| "Структурируй текст в Markdown.".to_string())
}
