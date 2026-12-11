package app.zeus.android

import android.content.Context

/** The installed version, without turning on BuildConfig generation. */
object BuildConfigCompat {
    fun versionName(context: Context): String =
        runCatching { context.packageManager.getPackageInfo(context.packageName, 0).versionName }.getOrNull() ?: ""
}
