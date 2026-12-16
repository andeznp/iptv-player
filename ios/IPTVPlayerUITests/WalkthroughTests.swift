import XCTest

/// Walks through the app on a simulated iPhone against a fake provider and
/// keeps screenshots of each screen.
final class WalkthroughTests: XCTestCase {
    private var server: TinyServer!

    override func setUpWithError() throws {
        continueAfterFailure = false
        server = try TinyServer()
        let base = server.base
        let now = Int(Date().timeIntervalSince1970)
        server.routes["/get.m3u"] = ("audio/x-mpegurl", """
        #EXTM3U
        #EXTINF:-1 tvg-id="news.test" group-title="News",Test News
        \(base)/live/1.ts
        #EXTINF:-1 tvg-id="sport.test" group-title="Sport",Test Sport
        \(base)/live/2.ts
        #EXTINF:-1 group-title="Sport",Sport Extra
        \(base)/live/3.ts
        """)
        let f = DateFormatter()
        f.dateFormat = "yyyyMMddHHmmss Z"
        f.timeZone = TimeZone(identifier: "UTC")
        f.locale = Locale(identifier: "en_US_POSIX")
        func t(_ offset: Int) -> String { f.string(from: Date(timeIntervalSince1970: TimeInterval(now + offset))) }
        server.routes["/epg.xml"] = ("application/xml", """
        <?xml version="1.0"?><tv>
        <channel id="news.test"><display-name>Test News</display-name></channel>
        <channel id="sport.test"><display-name>Test Sport</display-name></channel>
        <programme start="\(t(-1800))" stop="\(t(1800))" channel="news.test"><title>Morning News</title><desc>The headlines.</desc></programme>
        <programme start="\(t(1800))" stop="\(t(5400))" channel="news.test"><title>Weather</title></programme>
        <programme start="\(t(-3600))" stop="\(t(3600))" channel="sport.test"><title>Football Live</title></programme>
        <programme start="\(t(3600))" stop="\(t(9000))" channel="sport.test"><title>Match Review</title></programme>
        </tv>
        """)
    }

    override func tearDown() {
        server?.stop()
    }

    private func shot(_ app: XCUIApplication, _ name: String) {
        let a = XCTAttachment(screenshot: app.screenshot())
        a.name = name
        a.lifetime = .keepAlways
        add(a)
    }

    /// Any element whose text contains `text` (SwiftUI joins a row's texts into one label).
    private func find(_ app: XCUIApplication, _ text: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }

    private func field(_ app: XCUIApplication, _ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }

    func testWalkthrough() throws {
        let app = XCUIApplication()
        app.launch()

        // Add the playlist through the form, as a user would.
        let welcome = app.buttons["welcomeAdd"]
        if welcome.waitForExistence(timeout: 10) {
            shot(app, "01-welcome")
            welcome.tap()
        } else {
            app.buttons["moreMenu"].tap()
            app.buttons["addPlaylist"].tap()
        }
        app.buttons["M3U link or file"].tap()
        let name = field(app, "name")
        name.tap()
        name.typeText("Test TV")
        let link = field(app, "playlistLink")
        link.tap()
        link.typeText("\(server.base)/get.m3u?username=me&password=secret")
        let epg = field(app, "epgLink")
        epg.tap()
        epg.typeText("\(server.base)/epg.xml")
        shot(app, "02-add-playlist")
        app.buttons["save"].tap()

        // Categories.
        XCTAssertTrue(find(app, "All channels").waitForExistence(timeout: 20))
        XCTAssertTrue(find(app, "TV guide for 2 of 3 channels").waitForExistence(timeout: 20))
        shot(app, "03-categories")

        // A category with now/next from the guide.
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Sport")).firstMatch.tap()
        XCTAssertTrue(find(app, "Football Live").waitForExistence(timeout: 10))
        app.buttons["Add to favorites"].firstMatch.tap()
        shot(app, "04-channels")

        // TV guide grid.
        app.buttons["openGuide"].tap()
        XCTAssertTrue(find(app, "Match Review").waitForExistence(timeout: 10))
        shot(app, "05-guide")
        app.navigationBars.buttons.element(boundBy: 0).tap()
        app.navigationBars.buttons.element(boundBy: 0).tap()

        // Favorites has the starred channel.
        app.buttons.matching(NSPredicate(format: "label BEGINSWITH %@", "Favorites")).firstMatch.tap()
        XCTAssertTrue(app.buttons["channel-Test Sport"].waitForExistence(timeout: 5))
        app.navigationBars.buttons.element(boundBy: 0).tap()

        // Search.
        let search = app.searchFields.firstMatch
        if !search.exists { app.swipeDown() }
        search.tap()
        search.typeText("extra")
        XCTAssertTrue(app.buttons["channel-Sport Extra"].waitForExistence(timeout: 5))
        shot(app, "06-search")

        // The player opens; the fake stream is refused, so it tries again.
        app.buttons["channel-Sport Extra"].tap()
        XCTAssertTrue(app.buttons["Back"].waitForExistence(timeout: 10))
        shot(app, "07-player")
        let gaveUp = app.buttons["Back to channels"]
        if gaveUp.waitForExistence(timeout: 60) {
            shot(app, "08-player-failed")
            gaveUp.tap()
        } else {
            app.tap()
            app.buttons["Back"].tap()
        }
        XCTAssertTrue(app.searchFields.firstMatch.waitForExistence(timeout: 10))
    }
}
