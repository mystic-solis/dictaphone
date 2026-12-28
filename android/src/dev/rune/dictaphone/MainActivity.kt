package dev.rune.dictaphone

import android.Manifest
import android.content.pm.PackageManager
import android.os.Bundle
import dev.rune.RuneActivity

/**
 * Хост-активность приложения: наследует RuneActivity и при старте спрашивает
 * разрешение RECORD_AUDIO (Android 6+ выдаёт его только в рантайме).
 */
class MainActivity : RuneActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (checkSelfPermission(Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), REQUEST_RECORD_AUDIO)
        }
    }

    private companion object {
        const val REQUEST_RECORD_AUDIO = 0x4d49
    }
}
