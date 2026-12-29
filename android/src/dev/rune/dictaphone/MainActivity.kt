package dev.rune.dictaphone

import android.Manifest
import android.content.pm.PackageManager
import android.os.Bundle
import dev.rune.RuneActivity
import java.lang.ref.WeakReference

/**
 * Хост-активность приложения: наследует RuneActivity и обеспечивает разрешение RECORD_AUDIO.
 * Запрос показывается при старте; Rust-код перед началом записи вызывает
 * [ensureRecordPermission] (через JNI), чтобы запросить доступ, если его ещё нет.
 */
class MainActivity : RuneActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        current = WeakReference(this)
        ensureRecordPermission()
    }

    override fun onDestroy() {
        if (current?.get() === this) current = null
        super.onDestroy()
    }

    companion object {
        private var current: WeakReference<MainActivity>? = null

        /** `true`, если RECORD_AUDIO уже выдан; иначе запускает системный запрос. */
        @JvmStatic
        fun ensureRecordPermission(): Boolean {
            val a = current?.get() ?: return false
            if (a.checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED) {
                return true
            }
            a.runOnUiThread {
                a.requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), REQUEST_RECORD_AUDIO)
            }
            return false
        }

        private const val REQUEST_RECORD_AUDIO = 0x4d49
    }
}
