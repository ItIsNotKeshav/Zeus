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
import androidx.compose.animation.slideInVertically
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material3.Icon
import androidx.compose.material3.Text
import androidx.compose.runtime.CompositionLocalProvider
import androidx.compose.ui.Alignment
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import app.zeus.android.R
import app.zeus.android.ui.common.LocalAvatars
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

    CompositionLocalProvider(LocalAvatars provides engine.avatars) {
        BoxWithConstraints(Modifier.fillMaxSize().background(Zeus.colors.window)) {
            val layout = Layout.of(maxWidth, maxHeight)
            AnimatedContent(
                targetState = if (screen is Screen.Link) Screen.Link else Screen.Home,
                contentKey = { it::class },
                transitionSpec = { transition(initialState, targetState) },
                label = "linked",
            ) { top ->
                when {
                    top is Screen.Link -> LinkScreen(engine)
                    layout.split -> SplitHome(app, openChat, layout) { openChat = it }
                    else -> PhoneHome(app, screen)  { openChat = it }
                }
            }
        }
    }
}

/**
 * How the window is shared out. A phone shows one thing at a time. From
 * 600 dp wide (a tablet or an open foldable, either way up) the chats sit
 * beside the open chat: about 40% in portrait, 35% in landscape, never
 * narrower than a phone's list or so wide the chat feels cramped.
 */
private data class Layout(val split: Boolean, val listWidth: Dp) {
    companion object {
        fun of(width: Dp, height: Dp): Layout {
            if (width < 600.dp) return Layout(false, width)
            val landscape = width > height
            val share = if (landscape) 0.35f else 0.40f
            val list = (width * share).coerceIn(300.dp, if (landscape) 440.dp else 380.dp)
            return Layout(true, list)
        }
    }
}

@Composable
private fun PhoneHome(app: ZeusApp, screen: Screen, onOpenChat: (String?) -> Unit) {
    AnimatedContent(
        targetState = screen,
        contentKey = { it::class },
        transitionSpec = { transition(initialState, targetState) },
        label = "screen",
    ) { target ->
        when (target) {
            is Screen.Chat -> ChatScreen(app, target.id, onBack = { onOpenChat(null) })
            else -> HomeScreen(app, selected = null, onOpenChat = { onOpenChat(it) })
        }
    }
}

@Composable
private fun SplitHome(app: ZeusApp, openChat: String?, layout: Layout, onOpenChat: (String?) -> Unit) {
    val colors = Zeus.colors
    Row(Modifier.fillMaxSize()) {
        Box(Modifier.width(layout.listWidth).fillMaxHeight()) {
            HomeScreen(app, selected = openChat, onOpenChat = { onOpenChat(it) })
        }
        Box(Modifier.width(1.dp).fillMaxHeight().background(colors.outline))
        Box(Modifier.weight(1f).fillMaxHeight().background(colors.chat)) {
            // Switching chats: the new one rises a little and fades in over the old.
            AnimatedContent(
                targetState = openChat,
                transitionSpec = {
                    (fadeIn(Motion.panel()) + slideInVertically(Motion.panel()) { it / 24 })
                        .togetherWith(fadeOut(Motion.closing(Motion.PANEL)))
                },
                label = "pane",
            ) { chat ->
                if (chat == null) {
                    EmptyPane()
                } else {
                    ChatScreen(app, chat, onBack = { onOpenChat(null) }, showBack = false)
                }
            }
        }
    }
}

@Composable
private fun EmptyPane() {
    val colors = Zeus.colors
    Column(
        Modifier.fillMaxSize(),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) {
        Icon(
            painterResource(R.drawable.ic_notification),
            null,
            tint = colors.dim,
            modifier = Modifier.size(56.dp),
        )
        Spacer(Modifier.height(16.dp))
        Text("Pick a chat to start", color = colors.secondary, fontSize = 17.sp, fontWeight = FontWeight.Medium)
        Spacer(Modifier.height(6.dp))
        Text("Your messages stay end-to-end encrypted.", color = colors.dim, fontSize = 14.sp)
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
