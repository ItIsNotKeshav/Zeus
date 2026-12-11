package app.zeus.android.ui

import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.animation.AnimatedContent
import androidx.compose.animation.ContentTransform
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.animation.scaleIn
import androidx.compose.animation.scaleOut
import androidx.compose.animation.slideInHorizontally
import androidx.compose.animation.slideOutHorizontally
import androidx.compose.animation.togetherWith
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import app.zeus.android.ZeusApp
import app.zeus.android.ui.chat.ChatScreen
import app.zeus.android.ui.chats.HomeScreen
import app.zeus.android.ui.link.LinkScreen
import app.zeus.android.ui.theme.Motion
import app.zeus.android.ui.theme.Zeus
import app.zeus.core.LinkState
import kotlinx.coroutines.flow.MutableStateFlow

private sealed interface Screen {
    data object Link : Screen
    data object Home : Screen
    data class Chat(val id: String) : Screen
}

@Composable
fun ZeusRoot(app: ZeusApp, requestedChat: MutableStateFlow<String?>) {
    val engine = app.engine
    val link by engine.link.collectAsStateWithLifecycle()
    val me by engine.me.collectAsStateWithLifecycle()
    val requested by requestedChat.collectAsStateWithLifecycle()
    var openChat by rememberSaveable { mutableStateOf<String?>(null) }
    val context = LocalContext.current

    // Linked before and only reconnecting: show the chats, not the link screen.
    val needsLink = when (link) {
        LinkState.NeedsLink, LinkState.LoggedOut -> true
        else -> me == null && !engine.linkedBefore
    }
    val screen: Screen = when {
        needsLink -> Screen.Link
        openChat != null -> Screen.Chat(openChat!!)
        else -> Screen.Home
    }

    LaunchedEffect(requested) {
        requested?.let {
            openChat = it
            requestedChat.value = null
        }
    }
    LaunchedEffect(screen) {
        engine.setOpenChat((screen as? Screen.Chat)?.id)
    }
    LaunchedEffect(Unit) {
        for (error in engine.errors) Toast.makeText(context, error, Toast.LENGTH_SHORT).show()
    }
    BackHandler(enabled = screen is Screen.Chat) { openChat = null }

    Box(Modifier.fillMaxSize().background(Zeus.colors.window)) {
        AnimatedContent(
            targetState = screen,
            contentKey = { it::class },
            transitionSpec = { transition(initialState, targetState) },
            label = "screen",
        ) { target ->
            when (target) {
                Screen.Link -> LinkScreen(engine)
                Screen.Home -> HomeScreen(app, onOpenChat = { openChat = it })
                is Screen.Chat -> ChatScreen(app, target.id, onBack = { openChat = null })
            }
        }
    }
}

/** A chat slides in over the list; leaving runs at 0.7 of the time. */
private fun transition(from: Screen, to: Screen): ContentTransform = when {
    to is Screen.Chat && from !is Screen.Chat ->
        (slideInHorizontally(Motion.screen()) { it / 3 } + fadeIn(Motion.panel()))
            .togetherWith(slideOutHorizontally(Motion.screen()) { -it / 8 } + fadeOut(Motion.panel()))
    from is Screen.Chat && to !is Screen.Chat ->
        (slideInHorizontally(Motion.closing(Motion.SCREEN)) { -it / 8 } + fadeIn(Motion.closing(Motion.PANEL)))
            .togetherWith(
                slideOutHorizontally(Motion.closing(Motion.SCREEN)) { it / 3 } +
                    fadeOut(Motion.closing(Motion.PANEL)),
            )
    else ->
        (fadeIn(Motion.panel()) + scaleIn(Motion.panel(), initialScale = Motion.POPUP_SCALE))
            .togetherWith(fadeOut(Motion.closing(Motion.PANEL)) + scaleOut(Motion.closing(Motion.PANEL), targetScale = Motion.CLOSE_SCALE))
}
