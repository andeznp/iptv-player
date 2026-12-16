package io.github.andeznp.iptvplayer

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.horizontalScroll
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.rememberScrollState
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.runtime.snapshotFlow
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalDensity
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.IntOffset
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.andeznp.iptvplayer.core.ChannelInfo
import io.github.andeznp.iptvplayer.core.Program
import kotlinx.coroutines.flow.distinctUntilChanged

private val RowHeight = 64.dp
private val NameWidth = 112.dp
private val DpPerMinute = 4.dp
private const val HoursBack = 1L
private const val HoursAhead = 24L

/** Timeline grid for the channels of one category. */
@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun GuideScreen(state: AppState, categoryId: String, title: String, onBack: () -> Unit, onPlay: (UInt, List<UInt>) -> Unit) {
    val guide by state.guide.collectAsStateWithLifecycle()
    val now = rememberClock()
    // Grid starts on the half hour before "now minus an hour".
    val start = remember { (nowSeconds() - HoursBack * 3600) / 1800 * 1800 }
    val end = start + (HoursBack + HoursAhead) * 3600
    val channels by produceState<List<ChannelInfo>?>(null, categoryId) { value = io { state.core.channels(categoryId) } }
    val programs = remember { mutableStateMapOf<UInt, List<Program>>() }
    val hScroll = rememberScrollState()
    val listState = rememberLazyListState()
    val density = LocalDensity.current
    var sheet by remember { mutableStateOf<ChannelInfo?>(null) }

    // Open on the half hour before "now", so the first time label starts at the edge.
    LaunchedEffect(Unit) {
        val slot = maxOf(start, (nowSeconds() - 1800) / 1800 * 1800)
        val px = with(density) { (DpPerMinute * ((slot - start) / 60f)).toPx() }
        hScroll.scrollTo(px.toInt().coerceAtLeast(0))
    }
    // Programs for the rows on screen.
    LaunchedEffect(channels, guide) {
        val list = channels ?: return@LaunchedEffect
        programs.clear()
        snapshotFlow { listState.layoutInfo.visibleItemsInfo.map { it.index } }
            .distinctUntilChanged()
            .collect { visible ->
                for (i in visible) {
                    val ch = list.getOrNull(i) ?: continue
                    if (programs.containsKey(ch.index)) continue
                    programs[ch.index] = io { state.core.programs(ch.index, start, end) }
                }
            }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(title, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                navigationIcon = { IconButton(onClick = onBack) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") } },
            )
        },
    ) { padding ->
        val list = channels
        if (list == null) {
            Box(Modifier.fillMaxSize().padding(padding), Alignment.Center) { CircularProgressIndicator() }
            return@Scaffold
        }
        val indexes = remember(list) { list.map { it.index } }
        val totalWidth = DpPerMinute * ((end - start) / 60f)
        Column(Modifier.fillMaxSize().padding(padding)) {
            // Time ruler. A label whose half hour began off screen slides
            // along the left edge (read while placing: no recomposition on scroll).
            Row(Modifier.height(28.dp)) {
                Box(Modifier.width(NameWidth))
                Box(Modifier.horizontalScroll(hScroll).width(totalWidth).fillMaxHeight()) {
                    val slotPx = with(density) { (DpPerMinute * 30f).roundToPx() }
                    val labelPx = with(density) { 64.dp.roundToPx() }
                    var t = start
                    while (t < end) {
                        val xPx = with(density) { (DpPerMinute * ((t - start) / 60f)).roundToPx() }
                        Text(
                            formatTime(t),
                            style = MaterialTheme.typography.labelMedium,
                            maxLines = 1,
                            softWrap = false,
                            modifier = Modifier
                                .offset {
                                    val sticky = hScroll.value.coerceIn(xPx, maxOf(xPx, xPx + slotPx - labelPx))
                                    IntOffset(sticky, 0)
                                }
                                .padding(start = 4.dp),
                        )
                        t += 1800
                    }
                }
            }
            HorizontalDivider()
            LazyColumn(state = listState) {
                items(list, key = { it.index.toLong() }) { ch ->
                    Row(Modifier.height(RowHeight)) {
                        Column(
                            Modifier
                                .width(NameWidth)
                                .fillMaxHeight()
                                .clickable { onPlay(ch.index, indexes) }
                                .padding(6.dp),
                            verticalArrangement = androidx.compose.foundation.layout.Arrangement.Center,
                            horizontalAlignment = Alignment.CenterHorizontally,
                        ) {
                            Logo(ch.logo, 28)
                            Text(ch.name, style = MaterialTheme.typography.labelSmall, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        Box(Modifier.horizontalScroll(hScroll).width(totalWidth).fillMaxHeight()) {
                            programs[ch.index]?.forEach { p ->
                                ProgramCell(p, start, end, now, scrolledPx = { hScroll.value }) { sheet = ch }
                            }
                            // "Now" line.
                            Box(
                                Modifier
                                    .offset(x = DpPerMinute * ((now - start) / 60f))
                                    .width(2.dp)
                                    .fillMaxHeight()
                                    .background(MaterialTheme.colorScheme.primary)
                            )
                        }
                    }
                    HorizontalDivider()
                }
            }
        }
    }
    sheet?.let { ch ->
        ScheduleSheet(state, ch, onDismiss = { sheet = null }, onPlay = {
            sheet = null
            onPlay(ch.index, channels.orEmpty().map { it.index })
        })
    }
}

@Composable
private fun ProgramCell(p: Program, start: Long, end: Long, now: Long, scrolledPx: () -> Int, onClick: () -> Unit) {
    val from = maxOf(p.start, start)
    val to = minOf(p.stop, end)
    if (to <= from) return
    val x: Dp = DpPerMinute * ((from - start) / 60f)
    val w: Dp = DpPerMinute * ((to - from) / 60f)
    val live = p.start <= now && now < p.stop
    val density = LocalDensity.current
    val xPx = with(density) { x.roundToPx() }
    val maxInsetPx = with(density) { (w - 60.dp).coerceAtLeast(0.dp).roundToPx() }
    val textColor = if (live) MaterialTheme.colorScheme.onSecondaryContainer else MaterialTheme.colorScheme.onSurfaceVariant
    Column(
        Modifier
            .offset(x = x)
            .width(w)
            .fillMaxHeight()
            .padding(1.dp)
            .background(
                if (live) MaterialTheme.colorScheme.secondaryContainer else MaterialTheme.colorScheme.surfaceVariant,
                MaterialTheme.shapes.small,
            )
            .border(0.5.dp, MaterialTheme.colorScheme.outlineVariant, MaterialTheme.shapes.small)
            .clickable(onClick = onClick)
            .padding(horizontal = 6.dp, vertical = 4.dp),
    ) {
        // A program that began off screen keeps its title at the visible edge
        // (read while placing, so scrolling doesn't recompose every cell).
        Column(Modifier.offset { IntOffset((scrolledPx() - xPx).coerceIn(0, maxInsetPx), 0) }) {
            Text(p.title, style = MaterialTheme.typography.labelLarge, color = textColor, maxLines = 2, overflow = TextOverflow.Ellipsis)
            Text(formatTime(p.start), style = MaterialTheme.typography.labelSmall, color = textColor.copy(alpha = 0.8f))
        }
    }
}
