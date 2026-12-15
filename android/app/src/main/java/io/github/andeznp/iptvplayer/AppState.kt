package io.github.andeznp.iptvplayer

import android.content.Context
import android.net.Uri
import io.github.andeznp.iptvplayer.core.CoreException
import io.github.andeznp.iptvplayer.core.IptvCore
import io.github.andeznp.iptvplayer.core.PlaylistInfo
import io.github.andeznp.iptvplayer.core.SourceForm
import io.github.andeznp.iptvplayer.core.SourceFormKind
import io.github.andeznp.iptvplayer.core.SourceInfo
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.MutableSharedFlow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.SharedFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.util.UUID

const val FAVORITES_ID = "__favorites__"
const val ALL_ID = "__all__"

sealed interface PlaylistState {
    data object None : PlaylistState
    data class Loading(val sourceName: String) : PlaylistState
    data class Loaded(val info: PlaylistInfo) : PlaylistState
    data class Failed(val sourceId: String, val message: String, val login: Boolean) : PlaylistState
}

sealed interface GuideState {
    data object None : GuideState
    data object Loading : GuideState
    data class Ready(val matched: Int, val channels: Int) : GuideState
    data class Failed(val message: String) : GuideState
}

/** App-wide state shared by the browse screen and the player. */
class AppState(private val context: Context, val core: IptvCore, private val scope: CoroutineScope) {
    private val _sources = MutableStateFlow<List<SourceInfo>>(emptyList())
    val sources: StateFlow<List<SourceInfo>> = _sources

    private val _playlist = MutableStateFlow<PlaylistState>(PlaylistState.None)
    val playlist: StateFlow<PlaylistState> = _playlist

    private val _guide = MutableStateFlow<GuideState>(GuideState.None)
    val guide: StateFlow<GuideState> = _guide

    /** Bumped whenever favorites change, so lists reload. */
    private val _favoritesVersion = MutableStateFlow(0)
    val favoritesVersion: StateFlow<Int> = _favoritesVersion

    /** Each star change (channel index, now favorite), for lists already on screen. */
    private val _favoriteChanges = MutableSharedFlow<Pair<UInt, Boolean>>(extraBufferCapacity = 16)
    val favoriteChanges: SharedFlow<Pair<UInt, Boolean>> = _favoriteChanges

    private val _theme = MutableStateFlow("system")
    val theme: StateFlow<String> = _theme

    /** Channel indexes of the list the player was opened from (channel up/down). */
    @Volatile var zapList: List<UInt> = emptyList()

    private var loadJob: Job? = null
    private var guideJob: Job? = null
    private var started = false

    /** First screen shown: read saved sources and load the active one. */
    fun start() {
        if (started) return
        started = true
        scope.launch {
            val (list, active, theme) = io { Triple(core.sources(), core.activeSource(), core.theme()) }
            _sources.value = list
            _theme.value = theme
            active?.let { load(it) }
        }
    }

    fun load(sourceId: String) {
        val name = _sources.value.firstOrNull { it.id == sourceId }?.name ?: ""
        loadJob?.cancel()
        guideJob?.cancel()
        _guide.value = GuideState.None
        _playlist.value = PlaylistState.Loading(name)
        loadJob = scope.launch {
            try {
                val info = io { core.load(sourceId) }
                _playlist.value = PlaylistState.Loaded(info)
                if (info.hasGuide) loadGuide(force = false)
            } catch (e: CoreException) {
                _playlist.value = PlaylistState.Failed(sourceId, e.message ?: "Error", e is CoreException.Login)
            }
        }
    }

    fun loadGuide(force: Boolean) {
        guideJob?.cancel()
        _guide.value = GuideState.Loading
        guideJob = scope.launch {
            _guide.value = try {
                val g = io { core.loadGuide(force) }
                GuideState.Ready(g.matched.toInt(), g.channels.toInt())
            } catch (e: CoreException) {
                GuideState.Failed(e.message ?: "Error")
            }
        }
    }

    /** Saves the source (and makes it active), then loads it. Returns an error message. */
    suspend fun saveSource(form: SourceForm): String? = try {
        val id = io { core.saveSource(form) }
        _sources.value = io { core.sources() }
        load(id)
        null
    } catch (e: CoreException) {
        e.message
    }

    suspend fun removeSource(id: String) {
        io {
            // A playlist file copied into app storage goes with it.
            val kind = core.sourceForm(id)?.kind
            val playlists = File(context.filesDir, "playlists").absolutePath
            if (kind is SourceFormKind.M3u && kind.location.startsWith(playlists)) File(kind.location).delete()
            core.removeSource(id)
        }
        _sources.value = io { core.sources() }
        val next = io { core.activeSource() }
        if (next != null) load(next) else {
            _playlist.value = PlaylistState.None
            _guide.value = GuideState.None
        }
    }

    suspend fun toggleFavorite(index: UInt): Boolean {
        val on = io { core.toggleFavorite(index) }
        refreshPlaylistInfo()
        _favoritesVersion.value++
        _favoriteChanges.tryEmit(index to on)
        return on
    }

    private suspend fun refreshPlaylistInfo() {
        val info = io { core.playlist() } ?: return
        if (_playlist.value is PlaylistState.Loaded) _playlist.value = PlaylistState.Loaded(info)
    }

    fun setTheme(theme: String) {
        _theme.value = theme
        scope.launch { io { core.setTheme(theme) } }
    }

    /** Copies a picked playlist file into app storage (the core reads plain files). */
    suspend fun importPlaylistFile(uri: Uri): String = io {
        val dir = File(context.filesDir, "playlists").apply { mkdirs() }
        val file = File(dir, "${UUID.randomUUID()}.m3u")
        context.contentResolver.openInputStream(uri).use { input ->
            requireNotNull(input) { "Could not open the file." }
            file.outputStream().use { input.copyTo(it) }
        }
        file.absolutePath
    }
}

suspend fun <T> io(block: () -> T): T = withContext(Dispatchers.IO) { block() }

val Context.app: IptvApp get() = applicationContext as IptvApp
