#![forbid(unsafe_code)]

//! Desktop-точка входа. На Android приложение запускается через `JNI_OnLoad`
//! (`rune::android_main!` в `lib.rs`), поэтому desktop-бинарник там пустой.
// В release-сборке под Windows не открываем консольное окно (лог rune вида
// «rune: GPU ...» не всплывает отдельным терминалом); в dev консоль остаётся для отладки.
#![cfg_attr(all(not(debug_assertions), not(target_os = "android")), windows_subsystem = "windows")]

#[cfg(not(target_os = "android"))]
fn main() {
    dictaphone::app::start();
}

#[cfg(target_os = "android")]
fn main() {}
