import Foundation
import Observation
import SwiftUI

enum PlaylistState {
    case none
    case loading(sourceId: String, sourceName: String)
    case loaded(PlaylistInfo)
    case failed(sourceId: String, message: String, login: Bool)

    var info: PlaylistInfo? {
        if case .loaded(let i) = self { return i }
        return nil
    }
}

enum GuideState: Equatable {
    case none
    case loading
    case ready(matched: Int, channels: Int)
    case failed(String)
}

/// What the full-screen player was opened with.
struct PlayRequest: Identifiable {
    let id = UUID()
    let index: UInt32
    /// Channels of the list it was opened from (channel up/down).
    let list: [UInt32]
}

/// App-wide state shared by the screens and the player. Everything that isn't
/// drawing the screens lives in the Rust core; this only calls it off the main
/// thread and keeps the answers for SwiftUI.
@MainActor
@Observable
final class AppModel {
    let core: IptvCore
    /// Private app storage given to the core (playlist files copied here too).
    let dataDir: URL

    var sources: [SourceInfo] = []
    var playlist: PlaylistState = .none
    var guide: GuideState = .none
    /// Changes whenever the guide finished loading, so rows ask again.
    var guideStamp = 0
    /// Changes whenever a star is tapped, so the favorites list reloads.
    var favoritesVersion = 0
    /// Star taps since lists were fetched (channel index -> now favorite).
    var starred: [UInt32: Bool] = [:]
    var theme = "system"
    /// Ticks every 30 s so progress bars and "now" move along.
    var now = nowSeconds()
    var playRequest: PlayRequest?

    private var loadGeneration = 0
    private var guideGeneration = 0
    private var started = false

    init(core: IptvCore, dataDir: URL) {
        self.core = core
        self.dataDir = dataDir
    }

    static func makeDefault() -> AppModel {
        let fm = FileManager.default
        let support = fm.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("IPTVPlayer", isDirectory: true)
        let caches = fm.urls(for: .cachesDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("IPTVPlayer", isDirectory: true)
        try? fm.createDirectory(at: support, withIntermediateDirectories: true)
        try? fm.createDirectory(at: caches, withIntermediateDirectories: true)
        // Kept out of iCloud and computer backups: imported playlist files
        // carry the login in their links.
        var values = URLResourceValues()
        values.isExcludedFromBackup = true
        var folder = support
        try? folder.setResourceValues(values)
        let core = IptvCore(dataDir: support.path, cacheDir: caches.path, secrets: KeychainSecrets())
        return AppModel(core: core, dataDir: support)
    }

    var colorScheme: ColorScheme? {
        switch theme {
        case "dark": return .dark
        case "light": return .light
        default: return nil
        }
    }

    func isFavorite(_ ch: ChannelInfo) -> Bool { starred[ch.index] ?? ch.favorite }

    /// First screen shown: read saved sources and load the active one.
    func start() {
        guard !started else { return }
        started = true
        Task {
            while !Task.isCancelled {
                try? await Task.sleep(for: .seconds(30))
                now = nowSeconds()
            }
        }
        Task {
            let core = self.core
            let (list, active, theme) = await io { (core.sources(), core.activeSource(), core.theme()) }
            sources = list
            self.theme = theme
            if let active { load(active) }
        }
    }

    func load(_ sourceId: String) {
        let name = sources.first { $0.id == sourceId }?.name ?? ""
        loadGeneration += 1
        guideGeneration += 1
        let generation = loadGeneration
        guide = .none
        playlist = .loading(sourceId: sourceId, sourceName: name)
        let core = self.core
        Task {
            do {
                let info = try await ioThrowing { try core.load(sourceId: sourceId) }
                guard generation == loadGeneration else { return }
                starred = [:]
                playlist = .loaded(info)
                if info.hasGuide { loadGuide(force: false) }
            } catch {
                guard generation == loadGeneration else { return }
                playlist = .failed(sourceId: sourceId, message: error.userMessage, login: error.isLoginError)
            }
        }
    }

    func loadGuide(force: Bool) {
        guideGeneration += 1
        let generation = guideGeneration
        guide = .loading
        let core = self.core
        Task {
            let result: GuideState
            do {
                let g = try await ioThrowing { try core.loadGuide(force: force) }
                result = .ready(matched: Int(g.matched), channels: Int(g.channels))
            } catch {
                result = .failed(error.userMessage)
            }
            guard generation == guideGeneration else { return }
            guide = result
            guideStamp += 1
        }
    }

    /// Saves the source (and makes it active), then loads it. Returns an error message.
    func saveSource(_ form: SourceForm) async -> String? {
        let core = self.core
        do {
            let id = try await ioThrowing { try core.saveSource(form: form) }
            sources = await io { core.sources() }
            load(id)
            return nil
        } catch {
            return error.userMessage
        }
    }

    func removeSource(_ id: String) async {
        let core = self.core
        let data = dataDir
        let failure: String? = await io {
            // A playlist file copied into app storage goes with it.
            if case .m3u(let location, _)? = core.sourceForm(id: id)?.kind, location.hasPrefix("playlists/") {
                try? FileManager.default.removeItem(at: data.appendingPathComponent(location))
            }
            do { try core.removeSource(id: id); return nil } catch { return error.userMessage }
        }
        if let failure { print("Removing the playlist failed: \(failure)") }
        sources = await io { core.sources() }
        if let next = await io({ core.activeSource() }) {
            load(next)
        } else {
            loadGeneration += 1
            guideGeneration += 1
            playlist = .none
            guide = .none
        }
    }

    @discardableResult
    func toggleFavorite(_ index: UInt32) async -> Bool {
        let core = self.core
        let on = await io { core.toggleFavorite(index: index) }
        starred[index] = on
        favoritesVersion += 1
        if case .loaded = playlist, let info = await io({ core.playlist() }), case .loaded = playlist {
            playlist = .loaded(info)
        }
        return on
    }

    func setTheme(_ theme: String) {
        self.theme = theme
        let core = self.core
        Task.detached { core.setTheme(theme: theme) }
    }

    var playlistsDir: URL { dataDir.appendingPathComponent("playlists", isDirectory: true) }

    /// Copies a picked playlist file into app storage (the core reads plain
    /// files) and returns its path inside the data folder, which survives
    /// iOS moving the app's folder when it's updated.
    func importPlaylistFile(_ url: URL) async throws -> String {
        let dir = playlistsDir
        return try await ioThrowing {
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let name = UUID().uuidString + ".m3u"
            try FileManager.default.copyItem(at: url, to: dir.appendingPathComponent(name))
            return "playlists/" + name
        }
    }

    func play(_ index: UInt32, list: [UInt32]) {
        playRequest = PlayRequest(index: index, list: list)
    }
}
