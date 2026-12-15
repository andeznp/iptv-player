package io.github.andeznp.iptvplayer

import androidx.activity.compose.BackHandler
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.automirrored.filled.ViewList
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.ArrowDropDown
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Folder
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.PlayArrow
import androidx.compose.material.icons.filled.Search
import androidx.compose.material.icons.filled.Star
import androidx.compose.material3.Button
import androidx.compose.material3.Card
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.ListItem
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.Scaffold
import androidx.compose.material3.Text
import androidx.compose.material3.TextField
import androidx.compose.material3.TextFieldDefaults
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.produceState
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.focus.FocusRequester
import androidx.compose.ui.focus.focusRequester
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import io.github.andeznp.iptvplayer.core.CategoryInfo
import io.github.andeznp.iptvplayer.core.ChannelInfo
import io.github.andeznp.iptvplayer.core.PlaylistInfo
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun BrowseScreen(
    state: AppState,
    onPlay: (UInt, List<UInt>) -> Unit,
    onEditSource: (String?) -> Unit,
    onGuide: (String, String) -> Unit,
) {
    val playlist by state.playlist.collectAsStateWithLifecycle()
    val sources by state.sources.collectAsStateWithLifecycle()
    val guide by state.guide.collectAsStateWithLifecycle()
    val theme by state.theme.collectAsStateWithLifecycle()
    var categoryId by rememberSaveable { mutableStateOf<String?>(null) }
    var search by rememberSaveable { mutableStateOf<String?>(null) }
    var sourceMenu by remember { mutableStateOf(false) }
    var moreMenu by remember { mutableStateOf(false) }
    val loaded = (playlist as? PlaylistState.Loaded)?.info
    val category = loaded?.categories?.firstOrNull { it.id == categoryId }

    // A new playlist starts at its category list.
    LaunchedEffect(loaded?.sourceId) {
        if (loaded != null && categoryId != null && loaded.categories.none { it.id == categoryId }) categoryId = null
    }
    BackHandler(enabled = search != null || categoryId != null) {
        if (search != null) search = null else categoryId = null
    }

    Scaffold(
        topBar = {
            TopAppBar(
                navigationIcon = {
                    if (search != null || category != null) IconButton(onClick = {
                        if (search != null) search = null else categoryId = null
                    }) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") }
                },
                title = {
                    when {
                        search != null -> SearchField(search!!, onChange = { search = it })
                        category != null -> Text(category.name, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        else -> Box {
                            Row(
                                Modifier.clickable(enabled = sources.isNotEmpty()) { sourceMenu = true },
                                verticalAlignment = Alignment.CenterVertically,
                            ) {
                                Text(
                                    sources.firstOrNull { it.id == loaded?.sourceId }?.name
                                        ?: (playlist as? PlaylistState.Loading)?.sourceName ?: "IPTV Player",
                                    maxLines = 1, overflow = TextOverflow.Ellipsis,
                                )
                                if (sources.isNotEmpty()) Icon(Icons.Default.ArrowDropDown, "Choose playlist")
                            }
                            DropdownMenu(expanded = sourceMenu, onDismissRequest = { sourceMenu = false }) {
                                sources.forEach { s ->
                                    DropdownMenuItem(
                                        text = { Text(s.name) },
                                        leadingIcon = { if (s.id == loaded?.sourceId) Icon(Icons.Default.Check, null) },
                                        onClick = { sourceMenu = false; categoryId = null; state.load(s.id) },
                                    )
                                }
                                HorizontalDivider()
                                DropdownMenuItem(
                                    text = { Text("Add playlist") },
                                    leadingIcon = { Icon(Icons.Default.Add, null) },
                                    onClick = { sourceMenu = false; onEditSource(null) },
                                )
                            }
                        }
                    }
                },
                actions = {
                    if (loaded != null && search == null) {
                        IconButton(onClick = { search = "" }) { Icon(Icons.Default.Search, "Search channels") }
                        if (category != null && loaded.hasGuide) IconButton(onClick = { onGuide(category.id, category.name) }) {
                            Icon(Icons.AutoMirrored.Filled.ViewList, "TV guide")
                        }
                    }
                    Box {
                        IconButton(onClick = { moreMenu = true }) { Icon(Icons.Default.MoreVert, "More") }
                        DropdownMenu(expanded = moreMenu, onDismissRequest = { moreMenu = false }) {
                            val activeId = loaded?.sourceId ?: (playlist as? PlaylistState.Failed)?.sourceId
                            if (activeId != null) DropdownMenuItem(
                                text = { Text("Edit playlist") },
                                onClick = { moreMenu = false; onEditSource(activeId) },
                            )
                            DropdownMenuItem(text = { Text("Add playlist") }, onClick = { moreMenu = false; onEditSource(null) })
                            if (loaded != null) {
                                DropdownMenuItem(text = { Text("Reload channels") }, onClick = { moreMenu = false; state.load(loaded.sourceId) })
                                if (loaded.hasGuide) DropdownMenuItem(
                                    text = { Text("Update TV guide") },
                                    onClick = { moreMenu = false; state.loadGuide(force = true) },
                                )
                            }
                            HorizontalDivider()
                            listOf("system" to "Theme: follow phone", "light" to "Theme: light", "dark" to "Theme: dark").forEach { (key, label) ->
                                DropdownMenuItem(
                                    text = { Text(label) },
                                    leadingIcon = { if (theme == key) Icon(Icons.Default.Check, null) },
                                    onClick = { moreMenu = false; state.setTheme(key) },
                                )
                            }
                        }
                    }
                },
            )
        },
    ) { padding ->
        Box(Modifier.fillMaxSize().padding(padding)) {
            when (val p = playlist) {
                PlaylistState.None -> if (sources.isEmpty()) Welcome(onAdd = { onEditSource(null) }) else Centered { CircularProgressIndicator() }
                is PlaylistState.Loading -> Centered {
                    CircularProgressIndicator()
                    Spacer(Modifier.height(16.dp))
                    Text("Loading channels…")
                }
                is PlaylistState.Failed -> Centered {
                    Text(
                        if (p.login) "The server refused the login." else "Could not load the playlist.",
                        style = MaterialTheme.typography.titleMedium,
                    )
                    Spacer(Modifier.height(8.dp))
                    Text(p.message, textAlign = TextAlign.Center, color = MaterialTheme.colorScheme.onSurfaceVariant)
                    Spacer(Modifier.height(16.dp))
                    Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
                        Button(onClick = { state.load(p.sourceId) }) { Text("Try again") }
                        OutlinedButton(onClick = { onEditSource(p.sourceId) }) { Text("Edit playlist") }
                    }
                }
                is PlaylistState.Loaded -> when {
                    search != null -> SearchResults(state, search!!, onPlay)
                    category != null -> ChannelList(state, category.id, onPlay)
                    else -> Categories(p.info, guide, onOpen = { categoryId = it.id }, onResume = { idx ->
                        onPlay(idx, listOf(idx))
                    }, state = state)
                }
            }
        }
    }
}

@Composable
private fun Centered(content: @Composable () -> Unit) {
    Column(
        Modifier.fillMaxSize().padding(24.dp),
        verticalArrangement = Arrangement.Center,
        horizontalAlignment = Alignment.CenterHorizontally,
    ) { content() }
}

@Composable
private fun Welcome(onAdd: () -> Unit) = Centered {
    Text("Welcome", style = MaterialTheme.typography.headlineMedium)
    Spacer(Modifier.height(8.dp))
    Text(
        "Add your IPTV provider's Xtream login or an M3U playlist link to start watching.",
        textAlign = TextAlign.Center,
        color = MaterialTheme.colorScheme.onSurfaceVariant,
    )
    Spacer(Modifier.height(24.dp))
    Button(onClick = onAdd) { Text("Add playlist") }
}

@Composable
private fun SearchField(value: String, onChange: (String) -> Unit) {
    val focus = remember { FocusRequester() }
    LaunchedEffect(Unit) { focus.requestFocus() }
    TextField(
        value = value,
        onValueChange = onChange,
        placeholder = { Text("Search all channels") },
        singleLine = true,
        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Search),
        keyboardActions = KeyboardActions(),
        trailingIcon = { if (value.isNotEmpty()) IconButton(onClick = { onChange("") }) { Icon(Icons.Default.Close, "Clear") } },
        colors = TextFieldDefaults.colors(
            focusedContainerColor = Color.Transparent,
            unfocusedContainerColor = Color.Transparent,
            focusedIndicatorColor = Color.Transparent,
            unfocusedIndicatorColor = Color.Transparent,
        ),
        modifier = Modifier.fillMaxWidth().focusRequester(focus),
    )
}

@Composable
private fun Categories(
    info: PlaylistInfo,
    guide: GuideState,
    onOpen: (CategoryInfo) -> Unit,
    onResume: (UInt) -> Unit,
    state: AppState,
) {
    val last by produceState<ChannelInfo?>(null, info.lastChannel) {
        value = info.lastChannel?.let { io { state.core.channel(it) } }
    }
    LazyColumn(contentPadding = PaddingValues(bottom = 24.dp)) {
        last?.let { ch ->
            item(key = "resume") {
                Card(
                    onClick = { onResume(ch.index) },
                    modifier = Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 8.dp),
                ) {
                    Row(Modifier.padding(12.dp), verticalAlignment = Alignment.CenterVertically) {
                        Logo(ch.logo, 40)
                        Spacer(Modifier.width(12.dp))
                        Column(Modifier.weight(1f)) {
                            Text("Continue watching", style = MaterialTheme.typography.labelMedium)
                            Text(ch.name, style = MaterialTheme.typography.titleMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        }
                        Icon(Icons.Default.PlayArrow, null)
                    }
                }
            }
        }
        items(info.categories, key = { it.id }) { c ->
            ListItem(
                headlineContent = { Text(c.name, maxLines = 1, overflow = TextOverflow.Ellipsis) },
                leadingContent = {
                    Icon(if (c.id == FAVORITES_ID) Icons.Default.Star else Icons.Default.Folder, null)
                },
                trailingContent = { Text(c.count.toString(), color = MaterialTheme.colorScheme.onSurfaceVariant) },
                modifier = Modifier.clickable { onOpen(c) },
            )
        }
        item(key = "status") {
            val text = when (guide) {
                GuideState.None -> null
                GuideState.Loading -> "Loading TV guide…"
                is GuideState.Ready -> if (guide.matched > 0) "TV guide for ${guide.matched} of ${guide.channels} channels" else null
                is GuideState.Failed -> "TV guide could not load: ${guide.message}"
            }
            text?.let {
                Text(
                    "${info.channelCount} channels. $it",
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                    modifier = Modifier.padding(16.dp),
                )
            }
        }
    }
}

@Composable
private fun ChannelList(state: AppState, categoryId: String, onPlay: (UInt, List<UInt>) -> Unit) {
    val favVersion by state.favoritesVersion.collectAsStateWithLifecycle()
    // Only the favorites list itself changes when a star is tapped; other
    // lists (up to all channels) update the row in place.
    val reloadKey = if (categoryId == FAVORITES_ID) favVersion else 0
    val channels by produceState<List<ChannelInfo>?>(null, categoryId, reloadKey) {
        value = io { state.core.channels(categoryId) }
    }
    when (val list = channels) {
        null -> Centered { CircularProgressIndicator() }
        else -> if (list.isEmpty()) Centered {
            Text(
                if (categoryId == FAVORITES_ID) "No favorites yet. Tap the star next to a channel to add it." else "No channels.",
                textAlign = TextAlign.Center,
            )
        } else Channels(state, list, onPlay)
    }
}

@Composable
private fun SearchResults(state: AppState, query: String, onPlay: (UInt, List<UInt>) -> Unit) {
    val results by produceState<List<ChannelInfo>>(emptyList(), query) {
        delay(200) // wait for typing to pause
        value = io { state.core.search(query) }
    }
    if (query.isNotBlank() && results.isEmpty()) Centered { Text("No channels found.") }
    else Channels(state, results, onPlay)
}

@Composable
private fun Channels(state: AppState, channels: List<ChannelInfo>, onPlay: (UInt, List<UInt>) -> Unit) {
    val listState = rememberLazyListState()
    val nowNext = rememberNowNext(state, channels, listState)
    val now = rememberClock()
    val scope = rememberCoroutineScope()
    var sheet by remember { mutableStateOf<ChannelInfo?>(null) }
    val indexes = remember(channels) { channels.map { it.index } }
    // Star taps since the list was fetched.
    val starred = remember(channels) { mutableStateMapOf<UInt, Boolean>() }
    LaunchedEffect(channels) { state.favoriteChanges.collect { (i, on) -> starred[i] = on } }
    LazyColumn(state = listState, contentPadding = PaddingValues(bottom = 24.dp)) {
        items(channels, key = { it.index.toLong() }) { item ->
            val ch = starred[item.index]?.let { item.copy(favorite = it) } ?: item
            ChannelRow(
                channel = ch,
                nowNext = nowNext[ch.index],
                now = now,
                onClick = { onPlay(ch.index, indexes) },
                onLongClick = { sheet = ch },
                onFavorite = { scope.launch { state.toggleFavorite(ch.index) } },
            )
        }
    }
    sheet?.let { ch ->
        ScheduleSheet(state, ch, onDismiss = { sheet = null }, onPlay = { sheet = null; onPlay(ch.index, indexes) })
    }
}
