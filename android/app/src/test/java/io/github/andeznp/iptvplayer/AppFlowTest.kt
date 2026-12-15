package io.github.andeznp.iptvplayer

import androidx.compose.ui.test.ExperimentalTestApi
import androidx.compose.ui.test.hasSetTextAction
import androidx.compose.ui.test.hasText
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.compose.ui.test.longClick
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onFirst
import androidx.compose.ui.test.onNodeWithContentDescription
import androidx.compose.ui.test.onNodeWithText
import androidx.compose.ui.test.onRoot
import androidx.compose.ui.test.performClick
import androidx.compose.ui.test.performTextInput
import androidx.compose.ui.test.performTouchInput
import com.github.takahirom.roborazzi.captureRoboImage
import io.github.andeznp.iptvplayer.core.SecretStore
import org.junit.AfterClass
import org.junit.Assert.assertFalse
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File
import java.net.InetAddress
import java.net.ServerSocket
import kotlin.concurrent.thread
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.TimeZone
import java.util.concurrent.ConcurrentHashMap

/** Robolectric has no Android Keystore. */
class TestApp : IptvApp() {
    override fun createSecretStore(): SecretStore = MemorySecrets

    object MemorySecrets : SecretStore {
        val map = ConcurrentHashMap<String, String>()
        override fun get(key: String) = map[key]
        override fun set(key: String, value: String): Boolean { map[key] = value; return true }
        override fun delete(key: String) { map.remove(key) }
    }
}

/**
 * Walks through the app against a local fake provider: add an M3U playlist,
 * browse, search, favorites, schedule and the guide grid. Screenshots go to
 * app/build/screenshots/.
 */
@RunWith(RobolectricTestRunner::class)
@Config(application = TestApp::class, qualifiers = "w411dp-h891dp-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
@OptIn(ExperimentalTestApi::class)
class AppFlowTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()

    private fun shot(name: String) {
        compose.waitForIdle()
        compose.onRoot().captureRoboImage("build/screenshots/$name.png")
    }

    private fun waitForText(text: String, timeout: Long = 15_000) =
        compose.waitUntil(timeout) { compose.onAllNodesWithText(text, substring = true).fetchSemanticsNodes().isNotEmpty() }

    @Test
    fun addPlaylistBrowseAndGuide() {
        waitForText("Welcome")
        shot("1-welcome")

        compose.onNodeWithText("Add playlist").performClick()
        compose.onNodeWithText("M3U link or file").performClick()
        compose.onNode(hasSetTextAction() and hasText("Name")).performTextInput("My TV")
        compose.onNode(hasSetTextAction() and hasText("Playlist link")).performTextInput("$base/get.php?username=me&password=secret&type=m3u_plus")
        shot("2-add-playlist")
        compose.onNodeWithText("Save and load").performClick()

        waitForText("All channels")
        waitForText("TV guide for")
        shot("3-categories")

        compose.onNodeWithText("News").performClick()
        waitForText("Morning News")
        shot("4-channels")

        // Favorite a channel, then check the Favorites list.
        compose.onAllNodesWithContentDescription("Add to favorites").onFirst().performClick()
        compose.waitUntil(5000) {
            compose.onAllNodesWithContentDescriptionCompat("Remove from favorites").isNotEmpty()
        }

        // Schedule sheet on long press.
        compose.onNodeWithText("One HD").performTouchInput { longClick() }
        waitForText("Weather")
        shot("5-schedule")
        compose.activityRule.scenario.onActivity { it.onBackPressedDispatcher.onBackPressed() }
        compose.waitForIdle()
        // (Robolectric's back may also leave the category.)
        if (compose.onAllNodesWithContentDescriptionCompat("TV guide").isEmpty()) {
            compose.onNodeWithText("News").performClick()
            compose.waitForIdle()
        }

        // Guide grid.
        compose.onNodeWithContentDescription("TV guide").performClick()
        waitForText("Morning News")
        shot("6-guide")
        compose.onNodeWithContentDescription("Back").performClick()
        compose.waitForIdle()
        compose.onNodeWithContentDescription("Back").performClick()
        waitForText("Favorites")
        shot("7-categories-with-favorite")

        // Search across all channels.
        compose.onNodeWithContentDescription("Search channels").performClick()
        compose.onNode(hasSetTextAction()).performTextInput("sport")
        waitForText("Sport Three")
        shot("8-search")

        // The login is in the (test) secret store, not in the settings file.
        val settings = File(compose.activity.filesDir, "settings.json").readText()
        assertFalse(settings, settings.contains("secret"))
    }

    private fun androidx.compose.ui.test.junit4.ComposeTestRule.onAllNodesWithContentDescriptionCompat(d: String) =
        onAllNodes(androidx.compose.ui.test.hasContentDescription(d)).fetchSemanticsNodes()

    private fun androidx.compose.ui.test.junit4.AndroidComposeTestRule<*, *>.onAllNodesWithContentDescription(d: String) =
        onAllNodes(androidx.compose.ui.test.hasContentDescription(d))

    companion object {
        private val server = ServerSocket(0, 50, InetAddress.getByName("127.0.0.1"))
        private val routes = HashMap<String, String>()
        val base: String

        private fun xmltvTime(ts: Long): String =
            SimpleDateFormat("yyyyMMddHHmmss Z", Locale.US).apply { timeZone = TimeZone.getTimeZone("UTC") }.format(Date(ts * 1000))

        init {
            base = "http://127.0.0.1:${server.localPort}"
            val now = System.currentTimeMillis() / 1000
            val half = now / 1800 * 1800
            val m3u = buildString {
                append("#EXTM3U url-tvg=\"$base/xmltv.xml\"\n")
                append("#EXTINF:-1 tvg-id=\"one\" group-title=\"News\",One HD\n$base/live/1.ts\n")
                append("#EXTINF:-1 tvg-id=\"two\" group-title=\"News\",News 24\n$base/live/2.ts\n")
                for (i in 1..12) append("#EXTINF:-1 group-title=\"Sport\",Sport Three $i\n$base/live/s$i.ts\n")
                append("#EXTINF:-1 group-title=\"Movies\",Cinema\n$base/live/m.ts\n")
            }
            val xml = buildString {
                append("<?xml version=\"1.0\"?><tv><channel id=\"one\"/><channel id=\"two\"/>")
                listOf("one" to listOf("Morning News", "Weather", "Talk Show", "Documentary", "Late Movie"),
                    "two" to listOf("Headlines", "Business Today", "World Report", "Sports Desk", "Night News"))
                    .forEach { (id, titles) ->
                        titles.forEachIndexed { i, t ->
                            val s = half - 1800 + i * 3600L
                            append("<programme start=\"${xmltvTime(s)}\" stop=\"${xmltvTime(s + 3600)}\" channel=\"$id\"><title>$t</title><desc>About $t.</desc></programme>")
                        }
                    }
                append("</tv>")
            }
            routes["/get.php"] = m3u
            routes["/xmltv.xml"] = xml
            // A tiny HTTP server: one request per connection.
            thread(isDaemon = true) {
                while (!server.isClosed) {
                    val sock = runCatching { server.accept() }.getOrNull() ?: break
                    thread(isDaemon = true) {
                        sock.use { s ->
                            val reader = s.getInputStream().bufferedReader()
                            val path = reader.readLine()?.split(' ')?.getOrNull(1)?.substringBefore('?') ?: "/"
                            while (true) { val l = reader.readLine() ?: break; if (l.isEmpty()) break }
                            val body = routes[path]?.toByteArray()
                            val head = if (body != null) "HTTP/1.1 200 OK" else "HTTP/1.1 404 Not Found"
                            val out = s.getOutputStream()
                            out.write("$head\r\nContent-Length: ${body?.size ?: 0}\r\nConnection: close\r\n\r\n".toByteArray())
                            body?.let { out.write(it) }
                            out.flush()
                        }
                    }
                }
            }
        }

        @JvmStatic @AfterClass fun stop() = server.close()
    }
}
