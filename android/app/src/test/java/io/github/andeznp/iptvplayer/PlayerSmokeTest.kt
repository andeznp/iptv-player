package io.github.andeznp.iptvplayer

import android.content.Intent
import androidx.compose.ui.test.junit4.createEmptyComposeRule
import androidx.compose.ui.test.onAllNodesWithText
import androidx.compose.ui.test.onRoot
import androidx.test.core.app.ActivityScenario
import androidx.test.core.app.ApplicationProvider
import com.github.takahirom.roborazzi.captureRoboImage
import io.github.andeznp.iptvplayer.core.SourceForm
import io.github.andeznp.iptvplayer.core.SourceFormKind
import kotlinx.coroutines.runBlocking
import android.view.WindowManager
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config
import org.robolectric.annotation.GraphicsMode
import java.io.File

/** The player opens, fails on a dead stream, retries, and shows the error without crashing. */
@RunWith(RobolectricTestRunner::class)
@Config(application = TestApp::class, qualifiers = "w891dp-h411dp-land-xxhdpi")
@GraphicsMode(GraphicsMode.Mode.NATIVE)
class PlayerSmokeTest {
    @get:Rule val compose = createEmptyComposeRule()

    @Test
    fun deadStreamShowsReconnecting() {
        val app = ApplicationProvider.getApplicationContext<IptvApp>()
        // A local playlist whose only channel points at a closed port.
        val m3u = File(app.filesDir, "t.m3u").apply {
            writeText("#EXTM3U\n#EXTINF:-1 group-title=\"X\",Dead Channel\nhttp://127.0.0.1:9/live/1.ts\n")
        }
        runBlocking {
            app.core.saveSource(SourceForm(null, "Local", SourceFormKind.M3u(m3u.absolutePath, null)))
            app.core.load(app.core.activeSource()!!)
        }
        val intent = Intent(app, PlayerActivity::class.java).putExtra(PlayerActivity.EXTRA_INDEX, 0L)
        ActivityScenario.launch<PlayerActivity>(intent).use {
            compose.waitUntil(20_000) {
                compose.onAllNodesWithText("Reconnecting", substring = true).fetchSemanticsNodes().isNotEmpty() ||
                    compose.onAllNodesWithText("No connection", substring = true).fetchSemanticsNodes().isNotEmpty()
            }
            compose.onRoot().captureRoboImage("build/screenshots/9-player-reconnecting.png")
            // The screen must not go to sleep while a channel is playing or reconnecting.
            it.onActivity { a ->
                val flags = a.window.attributes.flags
                assertTrue(flags and WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON != 0)
            }
        }
    }
}
