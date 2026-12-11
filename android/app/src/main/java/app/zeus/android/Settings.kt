package app.zeus.android

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

enum class ThemeMode { System, Dark, Light }

/** The few choices Zeus keeps, in SharedPreferences. */
class Settings(context: Context) {
    private val prefs = context.getSharedPreferences("zeus", Context.MODE_PRIVATE)

    private val _theme = MutableStateFlow(
        runCatching { ThemeMode.valueOf(prefs.getString("theme", null) ?: "System") }.getOrDefault(ThemeMode.System),
    )
    val theme: StateFlow<ThemeMode> = _theme

    private val _stay = MutableStateFlow(prefs.getBoolean("stay_connected", true))
    val stayConnectedFlow: StateFlow<Boolean> = _stay

    val stayConnected: Boolean get() = _stay.value
    val linkedBefore: Boolean get() = prefs.getBoolean("linked", false)

    fun setTheme(mode: ThemeMode) {
        prefs.edit().putString("theme", mode.name).apply()
        _theme.value = mode
    }

    fun setStayConnected(on: Boolean) {
        prefs.edit().putBoolean("stay_connected", on).apply()
        _stay.value = on
    }
}
