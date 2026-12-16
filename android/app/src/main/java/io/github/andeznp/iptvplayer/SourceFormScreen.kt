package io.github.andeznp.iptvplayer

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material.icons.filled.Delete
import androidx.compose.material.icons.filled.Visibility
import androidx.compose.material.icons.filled.VisibilityOff
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.Button
import androidx.compose.material3.Checkbox
import androidx.compose.material3.ExperimentalMaterial3Api
import androidx.compose.material3.Icon
import androidx.compose.material3.IconButton
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SecondaryTabRow
import androidx.compose.material3.Tab
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.TopAppBar
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.text.input.PasswordVisualTransformation
import androidx.compose.ui.text.input.VisualTransformation
import androidx.compose.ui.unit.dp
import io.github.andeznp.iptvplayer.core.SourceForm
import io.github.andeznp.iptvplayer.core.SourceFormKind
import kotlinx.coroutines.launch

@OptIn(ExperimentalMaterial3Api::class)
@Composable
fun SourceFormScreen(state: AppState, sourceId: String?, onDone: () -> Unit) {
    val scope = rememberCoroutineScope()
    var xtream by rememberSaveable { mutableStateOf(true) }
    var name by rememberSaveable { mutableStateOf("") }
    var servers by rememberSaveable { mutableStateOf("") }
    var username by rememberSaveable { mutableStateOf("") }
    var password by remember { mutableStateOf("") }
    var showPassword by rememberSaveable { mutableStateOf(false) }
    var hls by rememberSaveable { mutableStateOf(false) }
    var location by remember { mutableStateOf("") }
    var epgUrl by remember { mutableStateOf("") }
    // Links and the password are not kept in saved screen state (it outlives the
    // process); MainActivity handles rotation itself, so plain remember is enough.
    var loaded by remember { mutableStateOf(sourceId == null) }
    var error by rememberSaveable { mutableStateOf<String?>(null) }
    var saving by remember { mutableStateOf(false) }
    var confirmDelete by rememberSaveable { mutableStateOf(false) }
    val editing = sourceId != null

    LaunchedEffect(sourceId) {
        if (sourceId == null || loaded) return@LaunchedEffect
        val form = io { state.core.sourceForm(sourceId) }
        if (form != null) {
            name = form.name
            when (val k = form.kind) {
                is SourceFormKind.Xtream -> {
                    xtream = true
                    servers = k.servers.joinToString("\n")
                    username = k.username
                    password = k.password
                    hls = k.hls
                }
                is SourceFormKind.M3u -> {
                    xtream = false
                    location = k.location
                    epgUrl = k.epgUrl ?: ""
                }
            }
        }
        loaded = true
    }

    val pickFile = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocument()) { uri ->
        if (uri != null) scope.launch {
            location = runCatching { state.importPlaylistFile(uri) }.getOrElse { error = it.message; location }
            if (name.isBlank()) name = "Playlist file"
        }
    }

    fun save() {
        error = null
        saving = true
        val kind = if (xtream) {
            SourceFormKind.Xtream(
                servers = servers.split('\n', ',', ' ').map { it.trim() }.filter { it.isNotEmpty() },
                username = username,
                password = password,
                hls = hls,
            )
        } else {
            SourceFormKind.M3u(location = location, epgUrl = epgUrl.trim().ifEmpty { null })
        }
        scope.launch {
            val msg = state.saveSource(SourceForm(id = sourceId, name = name, kind = kind))
            saving = false
            if (msg == null) onDone() else error = msg
        }
    }

    Scaffold(
        topBar = {
            TopAppBar(
                title = { Text(if (editing) "Edit playlist" else "Add playlist") },
                navigationIcon = {
                    IconButton(onClick = onDone) { Icon(Icons.AutoMirrored.Filled.ArrowBack, "Back") }
                },
                actions = {
                    if (editing) IconButton(onClick = { confirmDelete = true }) {
                        Icon(Icons.Default.Delete, "Delete playlist")
                    }
                },
            )
        },
    ) { padding ->
        Column(
            Modifier
                .fillMaxSize()
                .padding(padding)
                .imePadding()
                .verticalScroll(rememberScrollState())
                .padding(16.dp),
            verticalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            if (!editing) {
                SecondaryTabRow(selectedTabIndex = if (xtream) 0 else 1) {
                    Tab(selected = xtream, onClick = { xtream = true }, text = { Text("Xtream login") })
                    Tab(selected = !xtream, onClick = { xtream = false }, text = { Text("M3U link or file") })
                }
            }
            OutlinedTextField(
                value = name, onValueChange = { name = it },
                label = { Text("Name") }, singleLine = true, modifier = Modifier.fillMaxWidth(),
            )
            if (xtream) {
                OutlinedTextField(
                    value = servers, onValueChange = { servers = it },
                    label = { Text("Server address") },
                    supportingText = { Text("For example http://host:8080. Several addresses (one per line) are tried in order.") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    minLines = 1, maxLines = 4, modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = username, onValueChange = { username = it },
                    label = { Text("Username") }, singleLine = true,
                    keyboardOptions = KeyboardOptions(autoCorrectEnabled = false, imeAction = ImeAction.Next),
                    modifier = Modifier.fillMaxWidth(),
                )
                OutlinedTextField(
                    value = password, onValueChange = { password = it },
                    label = { Text("Password") }, singleLine = true,
                    placeholder = if (editing) ({ Text("Unchanged") }) else null,
                    supportingText = { Text("Stored encrypted on this phone only.") },
                    visualTransformation = if (showPassword) VisualTransformation.None else PasswordVisualTransformation(),
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Password, imeAction = ImeAction.Done),
                    trailingIcon = {
                        IconButton(onClick = { showPassword = !showPassword }) {
                            Icon(if (showPassword) Icons.Default.VisibilityOff else Icons.Default.Visibility, "Show password")
                        }
                    },
                    modifier = Modifier.fillMaxWidth(),
                )
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Checkbox(checked = hls, onCheckedChange = { hls = it })
                    Column {
                        Text("Use HLS streams (.m3u8)")
                        Text(
                            "Try this if channels stutter or don't start. Off uses MPEG-TS.",
                            style = MaterialTheme.typography.bodySmall,
                        )
                    }
                }
            } else {
                OutlinedTextField(
                    value = location, onValueChange = { location = it },
                    label = { Text("Playlist link") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    maxLines = 3, modifier = Modifier.fillMaxWidth(),
                )
                OutlinedButton(onClick = { pickFile.launch(arrayOf("*/*")) }) { Text("Choose a file instead") }
                OutlinedTextField(
                    value = epgUrl, onValueChange = { epgUrl = it },
                    label = { Text("TV guide link (optional)") },
                    supportingText = { Text("XMLTV link. Leave empty to use the one in the playlist.") },
                    keyboardOptions = KeyboardOptions(keyboardType = KeyboardType.Uri),
                    singleLine = true, modifier = Modifier.fillMaxWidth(),
                )
            }
            error?.let { Text(it, color = MaterialTheme.colorScheme.error) }
            Button(onClick = ::save, enabled = !saving && loaded, modifier = Modifier.fillMaxWidth()) {
                Text(if (saving) "Saving…" else "Save and load")
            }
        }
    }

    if (confirmDelete && sourceId != null) {
        AlertDialog(
            onDismissRequest = { confirmDelete = false },
            title = { Text("Delete this playlist?") },
            text = { Text("Its saved login and favorites are removed from this phone.") },
            confirmButton = {
                TextButton(onClick = {
                    confirmDelete = false
                    scope.launch {
                        state.removeSource(sourceId)
                        onDone()
                    }
                }) { Text("Delete") }
            },
            dismissButton = { TextButton(onClick = { confirmDelete = false }) { Text("Cancel") } },
        )
    }
}
