package app.zeus.android

import android.app.Application
import androidx.lifecycle.DefaultLifecycleObserver
import androidx.lifecycle.LifecycleOwner
import androidx.lifecycle.ProcessLifecycleOwner
import app.zeus.android.data.ZeusDatabase
import app.zeus.android.diag.Logs
import app.zeus.android.engine.Engine
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.gif.AnimatedImageDecoder
import coil3.video.VideoFrameDecoder

class ZeusApp : Application(), SingletonImageLoader.Factory {
    val db by lazy { ZeusDatabase.open(this) }
    val engine by lazy { Engine(this, db) }
    val settings by lazy { Settings(this) }

    override fun onCreate() {
        super.onCreate()
        Logs.init(this, settings.verboseLogs.value)
        // While Zeus is on screen the phone stays quiet, as with WhatsApp Web.
        ProcessLifecycleOwner.get().lifecycle.addObserver(
            object : DefaultLifecycleObserver {
                override fun onStart(owner: LifecycleOwner) = engine.setForeground(true)
                override fun onStop(owner: LifecycleOwner) = engine.setForeground(false)
            },
        )
    }

    override fun newImageLoader(context: PlatformContext): ImageLoader =
        ImageLoader.Builder(context)
            .components {
                add(AnimatedImageDecoder.Factory())
                add(VideoFrameDecoder.Factory())
            }
            .build()
}
