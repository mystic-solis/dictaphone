//! Диктофон: запись с микрофона, импорт аудио, транскрипция on-device (tinyasr).
//!
//! Desktop-точка входа — `src/main.rs`; Android-точка входа (`JNI_OnLoad`) — `android_main!` ниже.

#[cfg(target_os = "android")]
pub mod android_perm;
pub mod app;
pub mod asr;
pub mod audio;
pub mod llm;
pub mod store;
pub mod view;
pub mod vis;

rune::android_main!(app::start);
