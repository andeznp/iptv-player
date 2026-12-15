package io.github.andeznp.iptvplayer

import android.content.Intent
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.BackHandler
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateListOf
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.saveable.rememberSaveableStateHolder
import androidx.compose.runtime.saveable.listSaver
import androidx.lifecycle.compose.collectAsStateWithLifecycle

/** Screens above the channel browser (the browser is always at the bottom). */
sealed interface Screen {
    /** Add (id = null) or edit a playlist. */
    data class EditSource(val id: String?) : Screen
    data class Guide(val categoryId: String, val title: String) : Screen
}

class MainActivity : ComponentActivity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        val state = app.state
        state.start()
        setContent {
            val theme by state.theme.collectAsStateWithLifecycle()
            IptvTheme(theme) {
                AppNavigation(state, onPlay = ::play)
            }
        }
    }

    private fun play(index: UInt, list: List<UInt>) {
        app.state.zapList = list
        startActivity(
            Intent(this, PlayerActivity::class.java)
                .putExtra(PlayerActivity.EXTRA_INDEX, index.toLong())
        )
    }
}

private val screenSaver = listSaver<MutableList<Screen>, String>(
    save = { list ->
        list.map {
            when (it) {
                is Screen.EditSource -> "edit:" + (it.id ?: "")
                is Screen.Guide -> "guide:" + it.categoryId + "\u0000" + it.title
            }
        }
    },
    restore = { saved ->
        mutableStateListOf<Screen>().apply {
            saved.forEach { s ->
                when {
                    s.startsWith("edit:") -> add(Screen.EditSource(s.removePrefix("edit:").ifEmpty { null }))
                    s.startsWith("guide:") -> s.removePrefix("guide:").split('\u0000', limit = 2).let {
                        add(Screen.Guide(it[0], it.getOrElse(1) { "" }))
                    }
                }
            }
        }
    },
)

@Composable
private fun AppNavigation(state: AppState, onPlay: (UInt, List<UInt>) -> Unit) {
    val stack = rememberSaveable(saver = screenSaver) { mutableStateListOf() }
    val top = stack.lastOrNull()
    // Keeps the browser's place (category, scroll) while another screen is on top.
    val saved = rememberSaveableStateHolder()
    BackHandler(enabled = top != null) { stack.removeAt(stack.lastIndex) }
    when (top) {
        null -> saved.SaveableStateProvider("browse") {
            BrowseScreen(
                state = state,
                onPlay = onPlay,
                onEditSource = { stack.add(Screen.EditSource(it)) },
                onGuide = { id, title -> stack.add(Screen.Guide(id, title)) },
            )
        }
        is Screen.EditSource -> SourceFormScreen(
            state = state,
            sourceId = top.id,
            onDone = { stack.removeAt(stack.lastIndex) },
        )
        is Screen.Guide -> GuideScreen(
            state = state,
            categoryId = top.categoryId,
            title = top.title,
            onBack = { stack.removeAt(stack.lastIndex) },
            onPlay = onPlay,
        )
    }
}
