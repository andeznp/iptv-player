package io.github.andeznp.iptvplayer

import android.app.PictureInPictureParams
import android.content.Intent
import android.content.res.Configuration
import android.os.Build
import android.os.Bundle
import android.util.Rational
import android.view.ViewGroup
import android.view.WindowManager
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.annotation.OptIn
import androidx.compose.animation.AnimatedVisibility
import androidx.compose.animation.fadeIn
import androidx.compose.animation.fadeOut
import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.detectTapGestures
import androidx.compose.foundation.gestures.detectVerticalDragGestures
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.safeDrawingPadding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.ViewList
import androidx.compose.material.icons.filled.AspectRatio
import androidx.compose.material.icons.filled.Audiotrack
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.KeyboardArrowUp
import androidx.compose.material.icons.filled.PictureInPictureAlt
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.StarBorder
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.compose.ui.viewinterop.AndroidView
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.media3.common.C
import androidx.media3.common.MediaItem
import androidx.media3.common.MimeTypes
import androidx.media3.common.PlaybackException
import androidx.media3.common.Player
import androidx.media3.common.TrackSelectionOverride
import androidx.media3.common.util.UnstableApi
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.ExoPlayer
import androidx.media3.exoplayer.source.DefaultMediaSourceFactory
import androidx.media3.ui.AspectRatioFrameLayout
import androidx.media3.ui.PlayerView
import io.github.andeznp.iptvplayer.core.ChannelInfo
import io.github.andeznp.iptvplayer.core.NowNext
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

/**
 * Full-screen live TV. Only one stream is ever open (many accounts allow one
 * connection), and it is closed as soon as the player leaves the screen.
 */
@OptIn(UnstableApi::class)
class PlayerActivity : ComponentActivity() {
    private val state get() = app.state
    private lateinit var player: ExoPlayer

    private val index = mutableStateOf<UInt?>(null)
    private val channel = mutableStateOf<ChannelInfo?>(null)
    private val status = mutableStateOf<String?>("Connecting…")
    private val failed = mutableStateOf<String?>(null)
    private val inPip = mutableStateOf(false)
    private val fill = mutableStateOf(false)

    private var openJob: Job? = null
    private var retryJob: Job? = null
    private var attempts = 0
    private var stoppedInBackground = false
    private var sourceId: String? = null
    private var visible = false

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        WindowCompat.setDecorFitsSystemWindows(window, false)
        WindowInsetsControllerCompat(window, window.decorView).apply {
            hide(WindowInsetsCompat.Type.systemBars())
            systemBarsBehavior = WindowInsetsControllerCompat.BEHAVIOR_SHOW_TRANSIENT_BARS_BY_SWIPE
        }

        val renderers = DefaultRenderersFactory(this)
            // The phone's own decoders first; FFmpeg for audio it can't decode (AC3, E-AC3...).
            .setExtensionRendererMode(DefaultRenderersFactory.EXTENSION_RENDERER_MODE_ON)
            .setEnableDecoderFallback(true)
        player = ExoPlayer.Builder(this, renderers)
            // Keeps Wi-Fi and the CPU awake during playback (also in picture-in-picture).
            .setWakeMode(C.WAKE_MODE_NETWORK)
            .build()
        player.addListener(listener)
        player.playWhenReady = true

        setContent {
            IptvTheme("dark") {
                PlayerScreen()
            }
        }
        lifecycleScope.launch {
            // After Android restarted the app, nothing is loaded: start over from the channel list.
            val playing = io { state.core.playlist() }?.sourceId
            if (playing == null) {
                startActivity(Intent(this@PlayerActivity, MainActivity::class.java))
                close()
                return@launch
            }
            sourceId = playing
            open(intent.getLongExtra(EXTRA_INDEX, -1))
            // Another playlist opened (from the channel list, e.g. while in
            // picture-in-picture): channel numbers no longer match, so close.
            state.playlist.collect { p ->
                val id = (p as? PlaylistState.Loaded)?.info?.sourceId
                if (p is PlaylistState.Loading || (id != null && id != sourceId)) close()
            }
        }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        val raw = intent.getLongExtra(EXTRA_INDEX, -1)
        if (raw < 0) return
        if (stoppedInBackground) {
            index.value = raw.toUInt() // opened when the screen shows (onStart)
        } else {
            open(raw)
        }
    }

    private fun open(raw: Long) {
        if (raw < 0) { close(); return }
        play(raw.toUInt())
    }

    /** Close the current stream and open channel [idx]. */
    private fun play(idx: UInt, keepAttempts: Boolean = false) {
        openJob?.cancel()
        retryJob?.cancel()
        if (!keepAttempts) attempts = 0
        index.value = idx
        failed.value = null
        updatePip()
        updateScreenOn()
        status.value = "Connecting…"
        // Stop first: the old connection must be closed before the new one opens.
        player.stop()
        player.clearMediaItems()
        openJob = lifecycleScope.launch {
            val (info, stream) = io { state.core.channel(idx) to state.core.stream(idx) }
            channel.value = info
            if (stream == null) {
                failed.value = "This channel has no stream address."
                updateScreenOn()
                return@launch
            }
            val headers = buildMap {
                stream.headers.forEach { put(it.name, it.value) }
                stream.referrer?.let { put("Referer", it) }
            }
            val http = DefaultHttpDataSource.Factory()
                .setUserAgent(stream.userAgent)
                .setDefaultRequestProperties(headers)
                .setAllowCrossProtocolRedirects(true)
                .setConnectTimeoutMs(10_000)
                .setReadTimeoutMs(20_000)
            val item = MediaItem.Builder().setUri(stream.url).apply {
                if (stream.url.substringBefore('?').endsWith(".m3u8", ignoreCase = true)) setMimeType(MimeTypes.APPLICATION_M3U8)
            }.build()
            player.setMediaSource(DefaultMediaSourceFactory(http).createMediaSource(item))
            player.prepare()
            player.play()
        }
    }

    private fun zap(step: Int) {
        val list = state.zapList
        val cur = index.value ?: return
        if (list.size < 2) return
        val pos = list.indexOf(cur).takeIf { it >= 0 } ?: 0
        play(list[(pos + step).mod(list.size)])
    }

    private val listener = object : Player.Listener {
        override fun onPlaybackStateChanged(playbackState: Int) {
            when (playbackState) {
                Player.STATE_BUFFERING -> if (failed.value == null) status.value = status.value ?: "Buffering…"
                Player.STATE_READY -> {
                    status.value = null
                    attempts = 0
                }
                // A live stream never ends on its own: the server dropped it.
                Player.STATE_ENDED -> reconnect("The stream stopped.")
                Player.STATE_IDLE -> {}
            }
        }

        override fun onPlayerError(error: PlaybackException) {
            if (error.errorCode == PlaybackException.ERROR_CODE_BEHIND_LIVE_WINDOW) {
                player.seekToDefaultPosition()
                player.prepare()
                return
            }
            reconnect(describe(error))
        }
    }

    /** Retry with growing pauses; after two failures try the next server. */
    private fun reconnect(reason: String) {
        val idx = index.value ?: return
        if (attempts >= MAX_ATTEMPTS) {
            status.value = null
            failed.value = reason
            updatePip()
            updateScreenOn()
            return
        }
        attempts++
        status.value = "Reconnecting… ($attempts of $MAX_ATTEMPTS)"
        retryJob?.cancel()
        retryJob = lifecycleScope.launch {
            delay(1000L * attempts)
            // From the third try, switch to the next server (if there is one).
            if (attempts >= 3) io { state.core.nextServer() }
            play(idx, keepAttempts = true) // stops, then opens a fresh connection
        }
    }

    private fun describe(e: PlaybackException): String = when (e.errorCode) {
        PlaybackException.ERROR_CODE_IO_BAD_HTTP_STATUS ->
            "The server refused the stream. Another device may be using your account."
        PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_FAILED,
        PlaybackException.ERROR_CODE_IO_NETWORK_CONNECTION_TIMEOUT -> "No connection to the server."
        PlaybackException.ERROR_CODE_DECODER_INIT_FAILED,
        PlaybackException.ERROR_CODE_DECODING_FORMAT_UNSUPPORTED,
        PlaybackException.ERROR_CODE_DECODING_FORMAT_EXCEEDS_CAPABILITIES -> "This phone can't decode this channel's video."
        PlaybackException.ERROR_CODE_PARSING_CONTAINER_UNSUPPORTED,
        PlaybackException.ERROR_CODE_PARSING_CONTAINER_MALFORMED -> "The stream format isn't supported."
        else -> "Playback failed (${e.errorCodeName})."
    }

    // ----- lifecycle: the stream only runs while it can be seen -----

    override fun onStart() {
        super.onStart()
        visible = true
        updateScreenOn()
        if (stoppedInBackground) {
            // Posted, so a channel picked meanwhile (onNewIntent) is the one opened.
            window.decorView.post {
                if (stoppedInBackground && lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) {
                    stoppedInBackground = false
                    index.value?.let { play(it) }
                }
            }
        }
    }

    override fun onPause() {
        super.onPause()
        // Closing: free the connection now, before the next screen opens another.
        if (isFinishing) closeStream()
    }

    override fun onStop() {
        super.onStop()
        // Out of sight (also: screen locked during picture-in-picture):
        // close the connection so other devices can use the account.
        closeStream()
        stoppedInBackground = true
        visible = false
        updateScreenOn()
    }

    /** In picture-in-picture the player has a task of its own, which goes with it. */
    private fun close() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N && isInPictureInPictureMode) finishAndRemoveTask() else finish()
    }

    /**
     * The screen stays on while a channel plays, connects or reconnects, and
     * may sleep once it has given up (error shown) or the player is hidden.
     */
    private fun updateScreenOn() {
        val on = failed.value == null && visible
        if (on) window.addFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
        else window.clearFlags(WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
    }

    private fun closeStream() {
        retryJob?.cancel()
        openJob?.cancel()
        player.stop()
    }

    override fun onDestroy() {
        player.removeListener(listener)
        player.release()
        super.onDestroy()
    }

    override fun onUserLeaveHint() {
        super.onUserLeaveHint()
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) enterPip()
    }

    private fun enterPip() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.O) return
        if (!packageManager.hasSystemFeature(android.content.pm.PackageManager.FEATURE_PICTURE_IN_PICTURE)) return
        if (failed.value != null) return
        runCatching { enterPictureInPictureMode(pipParams()) }
    }

    private fun pipParams(): PictureInPictureParams {
        val b = PictureInPictureParams.Builder().setAspectRatio(Rational(16, 9))
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) b.setAutoEnterEnabled(failed.value == null).setSeamlessResizeEnabled(true)
        return b.build()
    }

    override fun onResume() {
        super.onResume()
        updatePip()
    }

    /** Android 12+: go to picture-in-picture by itself on Home, unless the channel failed. */
    private fun updatePip() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) runCatching { setPictureInPictureParams(pipParams()) }
    }

    override fun onPictureInPictureModeChanged(isInPictureInPictureMode: Boolean, newConfig: Configuration) {
        super.onPictureInPictureModeChanged(isInPictureInPictureMode, newConfig)
        inPip.value = isInPictureInPictureMode
        // Left picture-in-picture without coming back to full screen: the
        // window was closed, so the player is done.
        if (!isInPictureInPictureMode && !lifecycle.currentState.isAtLeast(Lifecycle.State.STARTED)) finishAndRemoveTask()
    }

    // ----- UI -----

    @Composable
    private fun PlayerScreen() {
        val scope = rememberCoroutineScope()
        var controls by remember { mutableStateOf(true) }
        var schedule by remember { mutableStateOf(false) }
        var audioDialog by remember { mutableStateOf(false) }
        val ch = channel.value
        val now = rememberClock()
        val nowNext by produceState<NowNext?>(null, ch?.index, now) {
            value = ch?.let { c -> io { state.core.nowNext(listOf(c.index), nowSeconds()).firstOrNull() } }
        }
        // Controls hide after a few seconds.
        LaunchedEffect(controls, ch?.index) {
            if (controls) { delay(5000); controls = false }
        }

        Box(
            Modifier
                .fillMaxSize()
                .background(Color.Black)
                .pointerInput(Unit) { detectTapGestures(onTap = { controls = !controls }) }
                .pointerInput(Unit) {
                    var total = 0f
                    detectVerticalDragGestures(
                        onDragStart = { total = 0f },
                        onDragEnd = {
                            if (total < -120) zap(+1) else if (total > 120) zap(-1)
                        },
                        onVerticalDrag = { _, dy -> total += dy },
                    )
                }
        ) {
            AndroidView(
                factory = { ctx ->
                    PlayerView(ctx).apply {
                        useController = false
                        keepScreenOn = true
                        setShowBuffering(PlayerView.SHOW_BUFFERING_NEVER)
                        layoutParams = ViewGroup.LayoutParams(ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT)
                        player = this@PlayerActivity.player
                    }
                },
                update = {
                    it.resizeMode = if (fill.value) AspectRatioFrameLayout.RESIZE_MODE_ZOOM else AspectRatioFrameLayout.RESIZE_MODE_FIT
                },
                modifier = Modifier.fillMaxSize(),
            )

            if (inPip.value) return@Box

            status.value?.let { msg ->
                Column(Modifier.align(Alignment.Center), horizontalAlignment = Alignment.CenterHorizontally) {
                    CircularProgressIndicator(color = Color.White)
                    Spacer(Modifier.height(12.dp))
                    Text(msg, color = Color.White)
                }
            }
            failed.value?.let { msg ->
                Column(
                    Modifier.align(Alignment.Center).padding(32.dp),
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text(msg, color = Color.White, style = MaterialTheme.typography.titleMedium)
                    Spacer(Modifier.height(16.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Button(onClick = { index.value?.let { play(it) } }) { Text("Try again") }
                        TextButton(onClick = { close() }) { Text("Back to channels") }
                    }
                }
            }

            AnimatedVisibility(controls, enter = fadeIn(), exit = fadeOut(), modifier = Modifier.fillMaxSize()) {
                Box(Modifier.fillMaxSize()) {
                    // Top bar.
                    Row(
                        Modifier
                            .fillMaxWidth()
                            .background(Brush.verticalGradient(listOf(Color.Black.copy(alpha = 0.7f), Color.Transparent)))
                            .safeDrawingPadding()
                            .padding(horizontal = 8.dp, vertical = 4.dp),
                        verticalAlignment = Alignment.CenterVertically,
                    ) {
                        IconButton(onClick = { close() }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back", tint = Color.White) }
                        if (ch != null) Logo(ch.logo, 36)
                        Spacer(Modifier.width(12.dp))
                        Text(
                            ch?.name ?: "", color = Color.White, style = MaterialTheme.typography.titleLarge,
                            maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f),
                        )
                        if (ch != null) IconButton(onClick = {
                            scope.launch {
                                val on = state.toggleFavorite(ch.index)
                                channel.value = ch.copy(favorite = on)
                            }
                        }) {
                            Icon(if (ch.favorite) Icons.Filled.Star else Icons.Filled.StarBorder, "Favorite", tint = Color.White)
                        }
                        IconButton(onClick = { schedule = true }) { Icon(Icons.AutoMirrored.Filled.ViewList, "TV guide", tint = Color.White) }
                        IconButton(onClick = { audioDialog = true }) { Icon(Icons.Default.Audiotrack, "Audio track", tint = Color.White) }
                        IconButton(onClick = { fill.value = !fill.value }) { Icon(Icons.Default.AspectRatio, "Fill screen", tint = Color.White) }
                        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) IconButton(onClick = { enterPip() }) {
                            Icon(Icons.Default.PictureInPictureAlt, "Picture in picture", tint = Color.White)
                        }
                    }
                    // Channel up / down.
                    if (state.zapList.size > 1) Column(Modifier.align(Alignment.CenterEnd).safeDrawingPadding().padding(8.dp)) {
                        IconButton(onClick = { zap(-1) }, modifier = Modifier.size(56.dp)) {
                            Icon(Icons.Default.KeyboardArrowUp, "Previous channel", tint = Color.White, modifier = Modifier.size(40.dp))
                        }
                        IconButton(onClick = { zap(+1) }, modifier = Modifier.size(56.dp)) {
                            Icon(Icons.Default.KeyboardArrowDown, "Next channel", tint = Color.White, modifier = Modifier.size(40.dp))
                        }
                    }
                    // Now / next.
                    nowNext?.now?.let { cur ->
                        Column(
                            Modifier
                                .align(Alignment.BottomStart)
                                .fillMaxWidth()
                                .background(Brush.verticalGradient(listOf(Color.Transparent, Color.Black.copy(alpha = 0.8f))))
                                .safeDrawingPadding()
                                .padding(horizontal = 24.dp, vertical = 12.dp),
                        ) {
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Text("${formatTime(cur.start)} – ${formatTime(cur.stop)}", color = Color.White.copy(alpha = 0.8f))
                                Spacer(Modifier.width(12.dp))
                                Text(cur.title, color = Color.White, fontWeight = FontWeight.SemiBold, maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                            LinearProgressIndicator(
                                progress = { progress(cur, now) },
                                modifier = Modifier.fillMaxWidth().padding(vertical = 6.dp).height(3.dp),
                                drawStopIndicator = {},
                            )
                            nowNext?.next?.let { nx ->
                                Text("Next: ${formatTime(nx.start)}  ${nx.title}", color = Color.White.copy(alpha = 0.8f), maxLines = 1, overflow = TextOverflow.Ellipsis)
                            }
                        }
                    }
                }
            }
        }

        if (schedule && ch != null) ScheduleSheet(state, ch, onDismiss = { schedule = false }, onPlay = null)
        if (audioDialog) AudioTracksDialog(onDismiss = { audioDialog = false })
    }

    @Composable
    private fun AudioTracksDialog(onDismiss: () -> Unit) {
        val groups = remember { player.currentTracks.groups.filter { it.type == C.TRACK_TYPE_AUDIO } }
        AlertDialog(
            onDismissRequest = onDismiss,
            title = { Text("Audio") },
            text = {
                Column {
                    if (groups.isEmpty()) Text("No other audio tracks.")
                    groups.forEach { g ->
                        for (i in 0 until g.length) {
                            val f = g.getTrackFormat(i)
                            val label = listOfNotNull(
                                f.label, f.language?.uppercase(), f.sampleMimeType?.substringAfter('/')?.uppercase(),
                                if (f.channelCount > 0) "${f.channelCount} ch" else null,
                            ).joinToString(" · ").ifEmpty { "Track ${i + 1}" }
                            TextButton(
                                onClick = {
                                    player.trackSelectionParameters = player.trackSelectionParameters.buildUpon()
                                        .setOverrideForType(TrackSelectionOverride(g.mediaTrackGroup, i))
                                        .build()
                                    onDismiss()
                                },
                                enabled = g.isTrackSupported(i),
                            ) { Text((if (g.isTrackSelected(i)) "✓ " else "") + label) }
                        }
                    }
                }
            },
            confirmButton = { TextButton(onClick = onDismiss) { Text("Close") } },
        )
    }

    companion object {
        const val EXTRA_INDEX = "index"
        private const val MAX_ATTEMPTS = 6
    }
}

