import XCTest
@testable import IPTVPlayer

/// The shared Rust core through its Swift bindings, with the real Keychain.
final class CoreTests: XCTestCase {
    private var dir: URL!

    override func setUpWithError() throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: dir.appendingPathComponent("data/playlists"), withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: dir)
    }

    func testKeychainRoundTrip() {
        let store = KeychainSecrets(service: "io.github.andeznp.iptvplayer.tests")
        let key = UUID().uuidString
        XCTAssertNil(store.get(key: key))
        XCTAssertTrue(store.set(key: key, value: "first"))
        XCTAssertTrue(store.set(key: key, value: "second"))
        XCTAssertEqual(store.get(key: key), "second")
        store.delete(key: key)
        XCTAssertNil(store.get(key: key))
    }

    func testPlaylistFileEndToEnd() throws {
        let data = dir.appendingPathComponent("data")
        let file = data.appendingPathComponent("playlists/test.m3u")
        try """
        #EXTM3U
        #EXTINF:-1 tvg-id="one.uk" group-title="News",One HD
        http://127.0.0.1:9/live/1.ts
        #EXTINF:-1 group-title="Sport",Sport Two
        http://127.0.0.1:9/live/2.ts
        #EXTINF:-1 group-title="Sport",Sport Three Extra
        http://127.0.0.1:9/live/3.ts
        """.write(to: file, atomically: true, encoding: .utf8)

        let secrets = KeychainSecrets(service: "io.github.andeznp.iptvplayer.tests")
        let core = IptvCore(dataDir: data.path, cacheDir: dir.appendingPathComponent("cache").path, secrets: secrets)
        let id = try core.saveSource(form: SourceForm(id: nil, name: "Test", kind: .m3u(location: "playlists/test.m3u", epgUrl: nil)))
        defer { try? core.removeSource(id: id) }
        XCTAssertEqual(core.activeSource(), id)

        let info = try core.load(sourceId: id)
        XCTAssertEqual(info.channelCount, 3)
        XCTAssertEqual(info.categories.map(\.name), ["Favorites", "All channels", "News", "Sport"])

        let sport = core.channels(categoryId: info.categories[3].id)
        XCTAssertEqual(sport.map(\.name), ["Sport Two", "Sport Three Extra"])
        XCTAssertEqual(core.search(query: "three sport").map(\.name), ["Sport Three Extra"])

        XCTAssertTrue(core.toggleFavorite(index: 2))
        XCTAssertEqual(core.channels(categoryId: favoritesId).map(\.index), [2])

        let stream = try XCTUnwrap(core.stream(index: 1))
        XCTAssertEqual(stream.url, "http://127.0.0.1:9/live/2.ts")
        XCTAssertEqual(core.playlist()?.lastChannel, 1)

        // The link is a secret: kept in the Keychain, not in the settings file.
        XCTAssertNotNil(secrets.get(key: id))
        let saved = try FileManager.default.contentsOfDirectory(at: data, includingPropertiesForKeys: nil)
            .filter { $0.pathExtension == "json" }
            .map { try String(contentsOf: $0, encoding: .utf8) }
            .joined()
        XCTAssertFalse(saved.contains("test.m3u"))

        try core.removeSource(id: id)
        XCTAssertNil(secrets.get(key: id))
        XCTAssertTrue(core.sources().isEmpty)
    }

    func testFileOutsideAppStorageIsRefused() {
        let core = IptvCore(dataDir: dir.appendingPathComponent("data").path, cacheDir: dir.path,
                            secrets: KeychainSecrets(service: "io.github.andeznp.iptvplayer.tests"))
        XCTAssertThrowsError(try core.saveSource(form: SourceForm(id: nil, name: "x", kind: .m3u(location: "/etc/hosts", epgUrl: nil)))) { e in
            XCTAssertEqual(e.userMessage, "The playlist link must start with http:// or https://.")
        }
    }
}
