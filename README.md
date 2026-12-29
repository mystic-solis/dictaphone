# Диктофон (Rune + tinyasr + Symphonia + CPAL)

Кроссплатформенный диктофон на Rust: запись с микрофона, импорт аудиофайлов (drag & drop),
сохранение записей в библиотеку и распознавание речи **на устройстве** (offline) моделью
`en-ru-uk` (русский / английский / украинский) с возможностью перетранскрибировать запись
на другом языке.

Стек: [Rune](https://github.com/anomalyco/rune) (UI, Windows + Android), [tinyasr](https://github.com/dkaraush/tinyasr)
(ASR, модель `en-ru-uk.tzf` + Silero VAD), [Symphonia](https://github.com/pdeljanov/Symphonia) (декодирование
wav/mp3/flac/ogg/opus/m4a/aac), [CPAL](https://github.com/RustAudio/cpal) (микрофон и воспроизведение).

## Возможности

- **Запись с микрофона**: кнопка «● Запись» → таймер + индикатор уровня → «■ Стоп». Запись сохраняется
  в библиотеку (WAV 16 кГц моно) и остаётся там «на будущее» — транскрибировать можно позже.
- **Живая транскрипция**: пока идёт запись, текст появляется на экране по мере речи (tinyasr `Session`:
  `push`/`finish`, VAD + передекодирование открытого предложения), а по «Стоп» финальный текст сразу
  сохраняется в запись как её транскрипт.
- **Импорт файлов**: кнопка «Импорт…» (нативный диалог) или перетаскивание файлов в окно (drag & drop).
  Поддерживаются wav, mp3, flac, ogg/oga, opus, m4a, aac, aiff; всё приводится к 16 кГц моно.
- **Проекты (как в Hermes)**: у каждого проекта своя папка со своими записями. В сайдбаре — список
  открытых проектов; «＋ Добавить папку…» на Windows открывает системный выбор папки, на Android
  спрашивает имя и создаёт `projects/<имя>` в хранилище приложения. Список проектов и выбранный
  сохраняются в `%APPDATA%\dictaphone\projects.json`. Записи проекта лежат прямо в его папке
  (`<папка>/<id>/audio.wav + meta.json`), поэтому папку можно переносить/бэкапить как есть.
- **Библиотека**: список записей проекта (название, длительность, дата, статус «✓ текст»), счётчик в шапке
  «Записей: N · суммарная длительность · с текстом: K». Запись можно **переименовать** — название
  редактируется прямо в шапке карточки и сохраняется на диск.
- **Транскрипция**: язык выбирается чипами RU / EN / UK, прогресс с процентами, отмена.
  Распознанный текст сохраняется в `meta.json` вместе с таймингами слов.
- **Перетранскрибирование**: кнопка «Перетранскрибировать» (например, запись на русском → текстом,
  затем EN). Каждая версия сохраняется в истории (`transcripts`), показывается последняя.
- **Воспроизведение**: «▶ Слушать» / «■ Стоп» с прогресс-баром.
- **Копирование текста** в буфер обмена, удаление записи.
- **Адаптивный UI**: узкое окно (< 720 pt, телефон) — один столбец с кнопкой «← Список».

## Запуск (Windows)

```sh
cargo run                      # окно приложения (tinyasr в dev-профиле собран с opt-level=3)
cargo run --example asr_cli -- testdata/ru.wav ru   # проверка тракта без UI (декод → tinyasr)
cargo test                     # тесты: декод, ресемплинг, хранилище, ASR (ru + en)
```

Headless-снимки UI (без окна, рендерит Rune):

```sh
cargo run -- --snap shot.png --scene demo     # сцена с примером записи и текста
cargo run -- --scene empty --snap empty.png
```

Модель `en-ru-uk.tzf` (33 МБ) и `silero_vad.onnx` вшиты в бинарник (`include_bytes!`), поэтому
приложение работает без внешних файлов. Для разработки можно подменить модель на диске:
переменная `DICTAPHONE_MODELS_DIR` (или каталог `assets/models` рядом с exe / в cwd).

## Android

Проект уже готов под сборку Rune: `crate-type = ["cdylib", "rlib"]`, `rune::android_main!(app::start)`
в `src/lib.rs`, `AndroidManifest.xml` (permission `RECORD_AUDIO`), `rune.toml`.

```sh
rustup target add aarch64-linux-android
cargo install --git https://github.com/anomalyco/rune rune-cli   # даёт команду `rune`

# JDK 21, Android SDK (platform-tools, platforms;android-35, build-tools;35.0.0), NDK 29, Kotlin (kotlinc)
# и NDK-clang для oboe-sys (cpal на Android):
export JAVA_HOME=... ANDROID_HOME=... ANDROID_NDK_HOME=$ANDROID_HOME/ndk/29.0.14206865 KOTLIN_HOME=...
B=$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/windows-x86_64/bin
export PATH=$JAVA_HOME/bin:$KOTLIN_HOME/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/build-tools/35.0.0:$B:$PATH
export CC_aarch64_linux_android=$B/clang.exe CXX_aarch64_linux_android=$B/clang++.exe AR_aarch64_linux_android=$B/llvm-ar.exe
export CFLAGS_aarch64_linux_android=--target=aarch64-linux-android26 CXXFLAGS_aarch64_linux_android=--target=aarch64-linux-android26

rune android build --release --abi arm64-v8a     # APK в target/rune-android/ (см. вывод)
rune android run --abi arm64-v8a
```

На Android запрос `RECORD_AUDIO` в рантайме делает `android/src/dev/rune/dictaphone/MainActivity.kt`
(наследник `RuneActivity`), подключённый через `[android] sources` в `rune.toml`.

Хранилище на Android — `rune::android::files_dir()/dictaphone` (см. `store::data_dir`).

**Что ещё не сделано для Android** (нужно на реальном устройстве): выдача разрешения
`RECORD_AUDIO` в рантайме (Android 6+ требует запрос у пользователя; манифеста недостаточно) —
без него запись с микрофона вернёт ошибку, импорт и транскрипция работают. Сборка APK в этой
сессии не проверялась (нет Android SDK/NDK на машине).

## Хранение

```
%APPDATA%\dictaphone\                 (Windows; Android: files_dir()/dictaphone)
  projects.json                       открытые проекты (папки) + выбранный
  recordings\<id>\                    проект по умолчанию («Мои записи»)
    audio.wav                         WAV 16 кГц, моно, PCM16
    meta.json                         Item: title, created_at, duration, source, transcripts[]
  projects\<имя>\<id>\               проекты, созданные на Android
```

Переменная `DICTAPHONE_DATA_DIR` переопределяет каталог данных (используется в тестах).

## Структура кода

| Файл | Что делает |
| --- | --- |
| `src/main.rs` | desktop-вход (`dictaphone::app::start()`) |
| `src/lib.rs` | модули + Android-вход (`rune::android_main!`) |
| `src/app.rs` | `State`, сообщения фоновых потоков (`Inbox`/`Msg`), запись/импорт/транскрипция/плеер/удаление, `poll`, сцены, `spec()` |
| `src/view.rs` | весь UI на Rune: сайдбар, список, панель записи, плеер, выбор языка, прогресс, текст, drag&drop оверлей, тост |
| `src/asr.rs` | загрузка модели (один раз на процесс), чанковая транскрипция с прогрессом и отменой |
| `src/audio.rs` | ресемплинг (оконный sinc), декод Symphonia, запись CPAL, воспроизведение CPAL |
| `src/store.rs` | библиотека: meta.json, WAV, форматирование текста из слов |
| `examples/asr_cli.rs` | CLI-проверка тракта без UI (декод → tinyasr) |
| `examples/live_cli.rs` | CLI-проверка живой транскрипции (WAV кусками как микрофон) |
| `tests/pipeline.rs` | тесты на `testdata/ru.wav` и `testdata/en.wav` (TTS-образцы) |

## Иконка

`assets/icon.png` (512×512, из `logo.svg`) — иконка окна и панели задач на Windows/Linux
(`rune::set_app_icon`), `assets/icon.ico` вшивается в `.exe` через `build.rs` (`winresource`).
На Android — `android/res/mipmap-*/ic_launcher*.png` + adaptive icon `mipmap-anydpi-v26/ic_launcher.xml`
(манифест: `android:icon="@mipmap/ic_launcher"`).

## Ограничения первой версии

- Нет поиска по тексту и экспорта в файл (копирование в буфер есть).
- Тайминги слов сохраняются, но в UI показаны только количество слов и полный текст.
- Модель одна: `en-ru-uk` (33 МБ, вшита). Автоопределения языка нет — язык выбирается вручную.
- Живая транскрипция идёт на выбранном языке; при смене языка по ходу записи её надо начать заново.

## ИИ-обработка расшифровок (настройки → ИИ)

Оригинал расшифровки не меняется; ИИ-результаты хранятся рядом в `meta.json` (`ai_results`) и
рендерятся как Markdown (заголовки, списки, чекбоксы `- [ ]`, код).

- **Движки:** локальный `llama.cpp`, встроенный в приложение (крэйт `llama-cpp-2`, один путь для
  Windows и Android, без внешних процессов) или облачный
  OpenAI-совместимый API (`…/v1/chat/completions`: OpenAI, OpenRouter, Groq, Ollama, LM Studio).
- **Модели до 1 млрд:** любая GGUF-модель; пресеты в настройках — Qwen3-0.6B (лучший русский,
  ~400 МБ Q4_K_M), Qwen2.5-0.5B, Gemma-3-1B-it, Llama-3.2-1B-Instruct. Кнопка «Скачать модель»
  тянет файл с Hugging Face (`owner/repo:file.gguf` или прямой URL) в `<данные>/models/`.
- **ИИ-действия:** редактируемые пары «название + промпт» (по умолчанию: Структурировать, Кратко,
  Задачи, Письмо). В карточке записи — кнопки быстрых действий; каждый результат — отдельная
  вкладка текста с «Редактировать / Перегенерировать / Копировать / Удалить результат».
- **Оригинал** можно править вручную кнопкой «Редактировать текст» на вкладке «Оригинал».
- **Авто-обработка** после расшифровки — переключатель «Обрабатывать сразу после расшифровки»
  (запускает первое действие).
- Проверка из CLI: `cargo run --example ai_cli -- <model.gguf> ["текст"] ["промпт"]`.

Локальный инференс — нативный `llama.cpp` (крэйт `llama-cpp-2`): собирается вместе с приложением
(cmake + C++ компилятор; для Android — NDK-тулчейн, как и для остальных нативных зависимостей).
Выбранный `.gguf` можно положить в память телефона и выбрать файл через системный диалог; скачивание
с Hugging Face работает на обеих платформах. ``llama-cli`` больше не требуется.

### Сборка с локальным LLM (llama.cpp)

Крэйт `llama-cpp-2` собирает llama.cpp через CMake и генерирует привязки через `bindgen`, которому
нужен `libclang`:

- Windows: установите LLVM/`pip install libclang` и задайте `LIBCLANG_PATH` на папку с
  `libclang.dll` (здесь — `.cargo/config.toml` → `C:/Tools/libclang`), плюс CMake и MSVC
  Build Tools (Visual Studio 2022).
- Android: NDK-тулчейн + CMake, как для остальных нативных зависимостей Rune; тот же код
  инференса работает без внешних процессов.
