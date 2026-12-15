package io.github.andeznp.iptvplayer

import android.app.Application
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.disk.DiskCache
import coil3.disk.directory
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import io.github.andeznp.iptvplayer.core.IptvCore
import io.github.andeznp.iptvplayer.core.SecretStore
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob

open class IptvApp : Application(), SingletonImageLoader.Factory {
    /** The shared Rust core. Its calls block: use them on [Dispatchers.IO]. */
    lateinit var core: IptvCore
        private set
    lateinit var state: AppState
        private set
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)

    override fun onCreate() {
        super.onCreate()
        core = IptvCore(filesDir.absolutePath, cacheDir.absolutePath, createSecretStore())
        state = AppState(this, core, scope)
    }

    /** Tests swap this for an in-memory store (Robolectric has no Keystore). */
    protected open fun createSecretStore(): SecretStore = KeystoreSecrets(this)

    override fun newImageLoader(context: PlatformContext): ImageLoader =
        ImageLoader.Builder(context)
            .components { add(OkHttpNetworkFetcherFactory()) }
            .diskCache {
                DiskCache.Builder().directory(cacheDir.resolve("logos")).maxSizeBytes(64L * 1024 * 1024).build()
            }
            .build()
}
