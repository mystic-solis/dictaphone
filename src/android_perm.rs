//! Запрос разрешения RECORD_AUDIO на Android из Rust-кода.
//!
//! Kotlin-сторона (`dev.rune.dictaphone.MainActivity.ensureRecordPermission`) проверяет
//! разрешение и при отсутствии показывает системный диалог. Метод возвращает `true`,
//! только если разрешение уже выдано.

use jni::objects::JValueOwned;
use jni::JavaVM;

const ACTIVITY_CLASS: &str = "dev/rune/dictaphone/MainActivity";

/// `true`, если RECORD_AUDIO уже выдан; иначе запускает системный запрос и возвращает `false`.
pub fn ensure_record_permission() -> bool {
    let Some(vm_ptr) = rune::android::java_vm() else {
        return false;
    };
    // SAFETY: указатель получен от Rune (JNI_OnLoad) и живёт столько же, сколько процесс.
    let Ok(vm) = (unsafe { JavaVM::from_raw(vm_ptr.as_ptr().cast()) }) else {
        return false;
    };
    let Ok(mut env) = vm.attach_current_thread() else {
        return false;
    };
    let Ok(class) = env.find_class(ACTIVITY_CLASS) else {
        return false;
    };
    match env.call_static_method(class, "ensureRecordPermission", "()Z", &[]) {
        Ok(JValueOwned::Bool(v)) => v != 0,
        Ok(_) => false,
        Err(_) => {
            let _ = env.exception_clear();
            false
        }
    }
}
