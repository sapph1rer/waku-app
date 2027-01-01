package dev.waku.app

import android.Manifest
import android.content.Intent
import android.os.Build
import androidx.activity.result.contract.ActivityResultContracts
import android.graphics.Color
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.SystemBarStyle
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import java.lang.ref.WeakReference

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge(SystemBarStyle.dark(Color.TRANSPARENT), SystemBarStyle.dark(Color.TRANSPARENT))
        WebBrowser.activity = WeakReference(this)
        window.decorView.postDelayed({ trimCaches(applicationContext) }, 5_000)
        if (savedInstanceState == null) take(intent)
        // Android 13+ asks once; the check itself runs in the background every few hours
        if (Build.VERSION.SDK_INT >= 33) registerForActivityResult(ActivityResultContracts.RequestPermission()) {}.launch(Manifest.permission.POST_NOTIFICATIONS)
        NewEps.schedule(applicationContext)
        setContent { WakuTheme { WakuApp() } }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        take(intent)
    }

    override fun onUserLeaveHint() {
        if (Pip.active && Build.VERSION.SDK_INT < 31) enterPictureInPictureMode(pipParams())
    }

    override fun onPictureInPictureModeChanged(isInPictureInPictureMode: Boolean, newConfig: android.content.res.Configuration) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        if (Pip.inPip && !isInPictureInPictureMode) Pip.leftAt = System.currentTimeMillis()
        Pip.inPip = isInPictureInPictureMode
    }

    private fun take(intent: Intent) {
        if (intent.getBooleanExtra(Updates.OPEN, false)) Updates.dismissed = false
        if (intent.getBooleanExtra(Downloads.OPEN, false)) Downloads.opened = true
        if (intent.getBooleanExtra(Pals.OPEN, false)) Pals.opened = true
        Share.offer(intent.dataString ?: intent.getStringExtra(Intent.EXTRA_TEXT))
    }
}
