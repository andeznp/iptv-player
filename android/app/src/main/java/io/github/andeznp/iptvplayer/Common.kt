package io.github.andeznp.iptvplayer

import android.text.format.DateFormat
import androidx.compose.foundation.ExperimentalFoundationApi
import androidx.compose.foundation.background
import androidx.compose.foundation.combinedClickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListState
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.filled.Star
import androidx.compose.material.icons.filled.StarBorder
import androidx.compose.material.icons.filled.Tv
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.ModalBottomSheet
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import coil3.compose.AsyncImage
import io.github.andeznp.iptvplayer.core.ChannelInfo
import io.github.andeznp.iptvplayer.core.NowNext
import io.github.andeznp.iptvplayer.core.Program
import kotlinx.coroutines.delay
import kotlinx.coroutines.flow.debounce
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import java.util.Date

fun nowSeconds(): Long = System.currentTimeMillis() / 1000

@Composable
fun rememberClock(): Long {
    // Ticks every 30 s so progress bars and "now" move along.
    val t by produceState(nowSeconds()) {
        while (true) {
            delay(30_000)
            value = nowSeconds()
        }
    }
    return t
}

@Composable
fun formatTime(ts: Long): String {
    val ctx = LocalContext.current
    return remember(ts) { DateFormat.getTimeFormat(ctx).format(Date(ts * 1000)) }
}

fun progress(p: Program, now: Long): Float =
    if (p.stop <= p.start) 0f else ((now - p.start).toFloat() / (p.stop - p.start)).coerceIn(0f, 1f)

/**
 * Now/next for the rows on screen of a channel list, fetched as you scroll.
 * Refreshes when the guide finishes loading and every minute.
 */
@OptIn(kotlinx.coroutines.FlowPreview::class)
@Composable
fun rememberNowNext(state: AppState, channels: List<ChannelInfo>, listState: LazyListState): Map<UInt, NowNext> {
    val map = remember(channels) { mutableStateMapOf<UInt, NowNext>() }
    val guide by state.guide.collectAsState()
    val clock = rememberClock()
    LaunchedEffect(channels, guide, clock / 60) {
        snapshotFlow {
            val info = listState.layoutInfo
            val first = info.visibleItemsInfo.firstOrNull()?.index ?: 0
            val last = info.visibleItemsInfo.lastOrNull()?.index ?: 20
            (first - 5).coerceAtLeast(0) to (last + 10)
        }
            .distinctUntilChanged()
            .debounce(150)
            .collect { (from, to) ->
                val wanted = channels.subList(from.coerceAtMost(channels.size), to.coerceAtMost(channels.size)).map { it.index }
                if (wanted.isEmpty()) return@collect
                val result = io { state.core.nowNext(wanted, nowSeconds()) }
                result.forEach { map[it.index] = it }
            }
    }
    return map
}

@OptIn(ExperimentalFoundationApi::class)
@Composable
fun ChannelRow(
    channel: ChannelInfo,
    nowNext: NowNext?,
    now: Long,
    onClick: () -> Unit,
    onLongClick: () -> Unit,
    onFavorite: () -> Unit,
) {
    Row(
        Modifier
            .fillMaxWidth()
            .combinedClickable(onClick = onClick, onLongClick = onLongClick)
            .padding(horizontal = 16.dp, vertical = 8.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Logo(channel.logo, 48)
        Spacer(Modifier.width(12.dp))
        Column(Modifier.weight(1f)) {
            Text(
                (channel.number?.let { "$it  " } ?: "") + channel.name,
                style = MaterialTheme.typography.titleMedium,
                maxLines = 1, overflow = TextOverflow.Ellipsis,
            )
            val cur = nowNext?.now
            if (cur != null) {
                Text(
                    cur.title, style = MaterialTheme.typography.bodyMedium,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                )
                LinearProgressIndicator(
                    progress = { progress(cur, now) },
                    modifier = Modifier.fillMaxWidth().padding(top = 4.dp).height(3.dp),
                    drawStopIndicator = {},
                )
            }
        }
        IconButton(onClick = onFavorite) {
            if (channel.favorite) Icon(Icons.Filled.Star, "Remove from favorites", tint = MaterialTheme.colorScheme.primary)
            else Icon(Icons.Filled.StarBorder, "Add to favorites")
        }
    }
}

@Composable
fun Logo(url: String?, sizeDp: Int) {
    Box(
        Modifier
            .size(sizeDp.dp)
            .clip(RoundedCornerShape(8.dp))
            .background(MaterialTheme.colorScheme.surfaceVariant),
        contentAlignment = Alignment.Center,
    ) {
        Icon(Icons.Default.Tv, null, tint = MaterialTheme.colorScheme.onSurfaceVariant, modifier = Modifier.size((sizeDp / 2).dp))
        if (!url.isNullOrBlank()) {
            AsyncImage(model = url, contentDescription = null, contentScale = ContentScale.Fit, modifier = Modifier.size(sizeDp.dp).padding(3.dp))
        }
    }
}

/** A channel's programs from now until tomorrow, with play and favorite buttons. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun ScheduleSheet(
    state: AppState,
    channel: ChannelInfo,
    onDismiss: () -> Unit,
    onPlay: (() -> Unit)?,
) {
    val scope = rememberCoroutineScope()
    var favorite by remember(channel) { mutableStateOf(channel.favorite) }
    val now = rememberClock()
    val programs by produceState<List<Program>?>(null, channel.index) {
        val t = nowSeconds()
        value = io { state.core.programs(channel.index, t - 2 * 3600, t + 24 * 3600) }
    }
    ModalBottomSheet(onDismissRequest = onDismiss) {
        Column(Modifier.padding(horizontal = 16.dp).padding(bottom = 24.dp)) {
            Row(verticalAlignment = Alignment.CenterVertically) {
                Logo(channel.logo, 40)
                Spacer(Modifier.width(12.dp))
                Text(channel.name, style = MaterialTheme.typography.titleLarge, modifier = Modifier.weight(1f), maxLines = 2)
                IconButton(onClick = {
                    scope.launch { favorite = state.toggleFavorite(channel.index) }
                }) {
                    if (favorite) Icon(Icons.Filled.Star, "Remove from favorites", tint = MaterialTheme.colorScheme.primary)
                    else Icon(Icons.Filled.StarBorder, "Add to favorites")
                }
                if (onPlay != null) TextButton(onClick = onPlay) { Text("Watch") }
            }
            Spacer(Modifier.height(8.dp))
            when (val list = programs) {
                null -> Box(Modifier.fillMaxWidth().padding(24.dp), Alignment.Center) { CircularProgressIndicator() }
                else -> if (list.isEmpty()) {
                    Text("No guide for this channel.", Modifier.padding(vertical = 24.dp), color = MaterialTheme.colorScheme.onSurfaceVariant)
                } else {
                    val visible = list.filter { it.stop > now }
                    LazyColumn(verticalArrangement = Arrangement.spacedBy(2.dp)) {
                        items(visible, key = { it.start }) { p -> ProgramItem(p, now) }
                    }
                }
            }
        }
    }
}

@Composable
private fun ProgramItem(p: Program, now: Long) {
    val live = p.start <= now && now < p.stop
    var open by remember { mutableStateOf(live) }
    val fg = if (live) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurface
    Column(
        Modifier
            .fillMaxWidth()
            .clip(RoundedCornerShape(8.dp))
            .background(if (live) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surface)
            .combinedClickable(onClick = { open = !open })
            .padding(10.dp)
    ) {
        Row {
            Text(formatTime(p.start), style = MaterialTheme.typography.labelLarge, color = fg, modifier = Modifier.width(72.dp))
            Text(p.title, style = MaterialTheme.typography.bodyLarge, color = fg, fontWeight = if (live) FontWeight.SemiBold else null)
        }
        if (live) LinearProgressIndicator(
            progress = { progress(p, now) },
            modifier = Modifier.fillMaxWidth().padding(top = 6.dp).height(3.dp),
            drawStopIndicator = {},
        )
        if (open && p.description.isNotBlank()) {
            Text(p.description, style = MaterialTheme.typography.bodySmall, color = fg, modifier = Modifier.padding(top = 6.dp))
        }
    }
    HorizontalDivider(color = MaterialTheme.colorScheme.surface)
}
