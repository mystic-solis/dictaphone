#![forbid(unsafe_code)]

//! Desktop-точка входа. На Android приложение запускается через `JNI_OnLoad`
//! (`rune::android_main!` в `lib.rs`), поэтому desktop-бинарник там пустой.

#[cfg(not(target_os = "android"))]
fn main() {
    dictaphone::app::start();
}

#[cfg(target_os = "android")]
fn main() {}
