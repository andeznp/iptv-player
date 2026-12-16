import AVFoundation
import Observation
import UIKit
import VLCKit

struct AudioTrackItem: Identifiable, Sendable {
    let id: Int
    let name: String
    let selected: Bool
}

/// Live TV playback with VLCKit. Only one stream is ever open (many accounts
/// allow one connection), and it is closed when the player can't be seen or
/// heard (unless it's in picture-in-picture or on a TV).
///
/// While AirPlay is chosen, channels play with Apple's player instead (HLS
/// link from the core): only it can send the picture over AirPlay, where the
/// TV opens the stream itself. VLC can only send the sound.
@MainActor
@Observable
final class PlayerController {
    static let maxAttempts = 6

    private(set) var index: UInt32?
    private(set) var channel: ChannelInfo?
    private(set) var status: String? = "Connecting…"
    private(set) var failed: String?
    private(set) var pipActive = false
    private(set) var pipPossible = false
    /// The video shows on a TV (AirPlay, screen mirroring or a cable).
    private(set) var onTV = false
    /// Apple's player is sending the video over AirPlay.
    private(set) var airPlayVideo = false
    var fill = false {
        didSet {
            let p = player, mode: VLCMediaPlayer.VideoFitMode = fill ? .larger : .smaller
            vlc.async { p.videoFitMode = mode }
        }
    }
    let list: [UInt32]

    @ObservationIgnored private let model: AppModel
    @ObservationIgnored let player = VLCMediaPlayer()
    /// libvlc calls that take its locks run here, never on the main thread
    /// (they can wait on the network or on the video output, which freezes the app).
    @ObservationIgnored private let vlc = DispatchQueue(label: "iptv.vlc", qos: .userInitiated)
    /// VLC draws its video inside this view; it moves to the TV when one is connected.
    @ObservationIgnored let videoContainer = VideoContainerView()
    @ObservationIgnored private weak var phoneHost: UIView?
    @ObservationIgnored private var bridge: VLCBridge!
    /// Weak, as in VLC's example: a new one comes with every new video output.
    @ObservationIgnored private weak var pip: (any VLCPictureInPictureWindowControlling)?
    @ObservationIgnored private let displayKey = UUID()

    /// Apple's player, used while AirPlay is the audio route.
    @ObservationIgnored private var airPlayer: AVPlayer?
    @ObservationIgnored private var airObservers: [NSKeyValueObservation] = []
    @ObservationIgnored private var routeObserver: NSObjectProtocol?
    @ObservationIgnored private var airPlayRoute = PlayerController.isAirPlayRoute()

    @ObservationIgnored private var attempts = 0
    @ObservationIgnored private var openTask: Task<Void, Never>?
    @ObservationIgnored private var retryTask: Task<Void, Never>?
    @ObservationIgnored private var timeoutTask: Task<Void, Never>?
    /// Events count only while we want the current channel to play.
    @ObservationIgnored private var wantPlaying = false
    @ObservationIgnored private var sawOpening = false
    @ObservationIgnored private var sawPlaying = false
    @ObservationIgnored private var visible = true
    @ObservationIgnored private var stoppedInBackground = false
    @ObservationIgnored private var closed = false

    init(model: AppModel, request: PlayRequest) {
        self.model = model
        self.list = request.list
        videoContainer.backgroundColor = .black
        bridge = VLCBridge(controller: self, player: player, container: videoContainer)
        player.delegate = bridge
        player.drawable = bridge
        player.videoFitMode = .smaller
        ExternalDisplay.shared.onChange[displayKey] = { [weak self] in self?.placeVideo() }
        routeObserver = NotificationCenter.default.addObserver(
            forName: AVAudioSession.routeChangeNotification, object: nil, queue: .main
        ) { [weak self] _ in
            MainActor.assumeIsolated { self?.routeChanged() }
        }
        play(request.index)
    }

    // MARK: AirPlay

    private static func isAirPlayRoute() -> Bool {
        AVAudioSession.sharedInstance().currentRoute.outputs.contains { $0.portType == .airPlay }
    }

    /// AirPlay was picked or dropped: reopen the channel with the right player.
    private func routeChanged() {
        let now = Self.isAirPlayRoute()
        guard now != airPlayRoute, !closed else { return }
        airPlayRoute = now
        // Picked while VLC plays, or dropped while Apple's player sends to the TV.
        if let index, failed == nil, !stoppedInBackground, now != (airPlayer != nil) { play(index) }
    }

    /// Play `url` with Apple's player, which sends the video over AirPlay.
    private func startAirPlay(_ url: URL, userAgent: String) {
        let asset = AVURLAsset(url: url, options: ["AVURLAssetHTTPHeaderFieldsKey": ["User-Agent": userAgent]])
        let item = AVPlayerItem(asset: asset)
        let p = AVPlayer(playerItem: item)
        p.allowsExternalPlayback = true
        p.usesExternalPlaybackWhileExternalScreenIsActive = true
        p.automaticallyWaitsToMinimizeStalling = true
        airPlayer = p
        airPlayVideo = true
        placeVideo()
        sawOpening = true
        sawPlaying = false
        wantPlaying = true
        airObservers = [
            item.observe(\.status) { [weak self] item, _ in
                let failedNow = item.status == .failed
                Task { @MainActor in
                    guard let self, failedNow, self.airPlayer === p, self.wantPlaying else { return }
                    self.reconnect(self.sawPlaying
                        ? "The stream stopped."
                        : "Your TV couldn't play this channel over AirPlay. The server may have refused it, or it is offline.")
                }
            },
            p.observe(\.timeControlStatus) { [weak self] p, _ in
                let playing = p.timeControlStatus == .playing
                let waiting = p.timeControlStatus == .waitingToPlayAtSpecifiedRate
                Task { @MainActor in
                    guard let self, self.airPlayer === p, self.wantPlaying else { return }
                    if playing {
                        self.sawPlaying = true
                        self.timeoutTask?.cancel()
                        self.status = nil
                        self.attempts = 0
                    } else if waiting, self.sawPlaying {
                        self.status = "Buffering…"
                    }
                }
            },
        ]
        p.play()
    }

    private func stopAirPlay() {
        airObservers = []
        airPlayer?.pause()
        airPlayer?.replaceCurrentItem(with: nil)
        airPlayer = nil
        if airPlayVideo {
            airPlayVideo = false
            placeVideo()
        }
    }

    // MARK: Video placement

    /// The phone's video area appeared (or changed).
    func attach(phoneHost view: UIView) {
        phoneHost = view
        placeVideo()
    }

    private func placeVideo() {
        let tv = ExternalDisplay.shared.host
        onTV = tv != nil || airPlayVideo
        if onTV, pipActive { pip?.stopPictureInPicture() }
        guard let target = tv ?? phoneHost, videoContainer.superview !== target else {
            updateIdleTimer()
            return
        }
        videoContainer.removeFromSuperview()
        videoContainer.frame = target.bounds
        videoContainer.autoresizingMask = [.flexibleWidth, .flexibleHeight]
        target.addSubview(videoContainer)
        // The TV went away while the app was in the background: nobody sees it now.
        if !visible && !onTV && !pipActive { goneToBackground() }
        updateIdleTimer()
    }

    // MARK: Playing

    /// Close the current stream and open channel `idx`.
    func play(_ idx: UInt32, keepAttempts: Bool = false) {
        guard !closed else { return }
        openTask?.cancel()
        retryTask?.cancel()
        timeoutTask?.cancel()
        if !keepAttempts { attempts = 0 }
        index = idx
        failed = nil
        status = "Connecting…"
        // The old connection must be closed before the new one opens.
        stopPlayer()
        updateIdleTimer()
        let core = model.core
        openTask = Task {
            let (info, stream, airURL) = await io {
                (core.channel(index: idx), core.stream(index: idx), core.airplayUrl(index: idx))
            }
            // VLC stops in the background: let the old connection close first
            // (up to 2 s), or a one-connection account may refuse the new one.
            for _ in 0..<40 where ![.stopped, .nothingSpecial, .error].contains(player.state) {
                try? await Task.sleep(for: .milliseconds(50))
            }
            guard !Task.isCancelled, !closed else { return }
            channel = info
            guard let stream, let url = URL(string: stream.url), let media = VLCMedia(url: url) else {
                status = nil
                failed = "This channel has no stream address."
                updateIdleTimer()
                return
            }
            if airPlayRoute, let airURL, let url = URL(string: airURL) {
                startAirPlay(url, userAgent: stream.userAgent)
                startTimeout()
                return
            }
            media.addOption(":http-user-agent=\(stream.userAgent)")
            if let referrer = stream.referrer { media.addOption(":http-referrer=\(referrer)") }
            // VLC can't send other custom headers; user agent and referrer
            // are the ones providers check.
            media.addOption(":network-caching=2000")
            sawOpening = false
            sawPlaying = false
            wantPlaying = true
            let p = player
            vlc.async {
                p.media = media
                p.play()
            }
            startTimeout()
        }
    }

    private func startTimeout() {
        timeoutTask = Task {
            try? await Task.sleep(for: .seconds(25))
            guard !Task.isCancelled, wantPlaying, !sawPlaying else { return }
            reconnect("The channel didn't start.")
        }
    }

    func retry() {
        if let index { play(index) }
    }

    func zap(_ step: Int) {
        guard list.count > 1, let cur = index else { return }
        let pos = list.firstIndex(of: cur) ?? 0
        let next = ((pos + step) % list.count + list.count) % list.count
        play(list[next])
    }

    private func stopPlayer() {
        wantPlaying = false
        stopAirPlay()
        let p = player
        vlc.async { if p.media != nil { p.stop() } }
    }

    /// Retry with growing pauses; from the third try, the next server.
    private func reconnect(_ reason: String) {
        guard let idx = index, !closed else { return }
        wantPlaying = false
        timeoutTask?.cancel()
        if attempts >= Self.maxAttempts {
            status = nil
            failed = reason
            stopPlayer()
            updateIdleTimer()
            return
        }
        attempts += 1
        status = "Reconnecting… (\(attempts) of \(Self.maxAttempts))"
        let attempt = attempts
        let core = model.core
        retryTask?.cancel()
        retryTask = Task {
            try? await Task.sleep(for: .seconds(attempt))
            guard !Task.isCancelled else { return }
            if attempt >= 3 { _ = await io { core.nextServer() } }
            guard !Task.isCancelled else { return }
            play(idx, keepAttempts: true)
        }
    }

    // MARK: VLC events (on the main thread)

    func stateChanged(_ state: VLCMediaPlayerState) {
        pip?.invalidatePlaybackState()
        guard wantPlaying, airPlayer == nil else { return }
        switch state {
        case .opening:
            sawOpening = true
        case .playing:
            sawPlaying = true
            timeoutTask?.cancel()
            status = nil
            attempts = 0
        case .error:
            reconnect(sawPlaying ? "The stream stopped." : "Could not play this channel. The server may have refused it (another device may be using your account), or it is offline.")
        case .stopped:
            // A live stream never ends on its own: the server dropped it.
            // (A stop from before this channel opened is the old stream's.)
            if sawOpening {
                reconnect(sawPlaying ? "The stream stopped." : "Could not play this channel. The server may have refused it (another device may be using your account), or it is offline.")
            }
        default:
            break
        }
    }

    func bufferingChanged(_ progress: Float) {
        guard wantPlaying, airPlayer == nil, sawPlaying, failed == nil else { return }
        status = progress < 1 ? "Buffering…" : nil
    }

    func pictureInPictureReady(_ controller: any VLCPictureInPictureWindowControlling) {
        pip = controller
        pipPossible = true
        controller.stateChangeEventHandler = { [weak self] started in
            Task { @MainActor in self?.pipChanged(started) }
        }
    }

    private func pipChanged(_ started: Bool) {
        pipActive = started
        guard !started else { return }
        // Picture-in-picture closed while the app is in the background: the
        // player can't be seen any more, so free the connection. (Coming back
        // to full screen makes the app active first.)
        Task {
            try? await Task.sleep(for: .seconds(1))
            if UIApplication.shared.applicationState == .background, !pipActive { goneToBackground() }
        }
    }

    func startPictureInPicture() {
        guard !onTV else { return }
        pip?.startPictureInPicture()
    }

    // MARK: Audio tracks

    func audioTrackItems() async -> [AudioTrackItem] {
        let p = player
        return await withCheckedContinuation { done in
            vlc.async {
                let items = p.audioTracks.enumerated().map { i, t in
                    AudioTrackItem(id: i, name: t.trackName.isEmpty ? "Track \(i + 1)" : t.trackName, selected: t.isSelected)
                }
                done.resume(returning: items)
            }
        }
    }

    func selectAudioTrack(_ id: Int) {
        let p = player
        vlc.async {
            let tracks = p.audioTracks
            guard tracks.indices.contains(id) else { return }
            tracks[id].isSelectedExclusively = true
        }
    }

    // MARK: Lifecycle

    /// The app moved to the background or came back.
    func scene(active: Bool) {
        if active {
            visible = true
            if stoppedInBackground {
                stoppedInBackground = false
                if failed == nil, let index { play(index) }
            }
        } else {
            visible = false
            // Out of sight: close the connection so other devices can use the
            // account, unless the video is still on screen somewhere. (Picture-
            // in-picture may report that it started a moment after this.)
            Task {
                try? await Task.sleep(for: .seconds(1))
                if !visible && !pipActive && !onTV { goneToBackground() }
            }
        }
        updateIdleTimer()
    }

    private func goneToBackground() {
        guard !closed, !stoppedInBackground else { return }
        openTask?.cancel()
        retryTask?.cancel()
        timeoutTask?.cancel()
        stopPlayer()
        stoppedInBackground = true
        updateIdleTimer()
    }

    /// The screen stays on while a channel plays, connects or reconnects, and
    /// may sleep once it has given up (error shown) or the player is hidden.
    private func updateIdleTimer() {
        UIApplication.shared.isIdleTimerDisabled = !closed && failed == nil && !stoppedInBackground && (visible || onTV)
    }

    /// The player screen closed.
    func close() {
        guard !closed else { return }
        closed = true
        openTask?.cancel()
        retryTask?.cancel()
        timeoutTask?.cancel()
        if pipActive { pip?.stopPictureInPicture() }
        wantPlaying = false
        stopAirPlay()
        if let routeObserver { NotificationCenter.default.removeObserver(routeObserver) }
        let p = player
        vlc.async {
            if p.media != nil { p.stop() }
            p.delegate = nil
            p.drawable = nil
        }
        ExternalDisplay.shared.onChange[displayKey] = nil
        videoContainer.removeFromSuperview()
        UIApplication.shared.isIdleTimerDisabled = false
    }
}

/// The view VLC draws into. Remembers its size for VLC, which may ask from
/// another thread.
final class VideoContainerView: UIView {
    private let lock = NSLock()
    nonisolated(unsafe) private var cachedBounds = CGRect.zero

    nonisolated var safeBounds: CGRect {
        lock.lock()
        defer { lock.unlock() }
        return cachedBounds
    }

    override func layoutSubviews() {
        super.layoutSubviews()
        lock.lock()
        cachedBounds = bounds
        lock.unlock()
        for v in subviews { v.frame = bounds }
    }
}

/// Talks to VLCKit: its delegate, the drawable it shows video in, and the
/// controls picture-in-picture uses. VLC may call it from its own threads.
final class VLCBridge: NSObject, VLCMediaPlayerDelegate, VLCDrawable, VLCPictureInPictureDrawable,
    VLCPictureInPictureMediaControlling
{
    private weak var controller: PlayerController?
    // Weak: the player holds this object strongly as its drawable.
    private weak var player: VLCMediaPlayer?
    private let container: VideoContainerView

    init(controller: PlayerController, player: VLCMediaPlayer, container: VideoContainerView) {
        self.controller = controller
        self.player = player
        self.container = container
    }

    // VLCMediaPlayerDelegate

    func mediaPlayerStateChanged(_ newState: VLCMediaPlayerState) {
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated { self?.controller?.stateChanged(newState) }
        }
    }

    func mediaPlayerBufferingChanged(_ progress: Float) {
        DispatchQueue.main.async { [weak self] in
            MainActor.assumeIsolated { self?.controller?.bufferingChanged(progress) }
        }
    }

    // VLCDrawable

    // VLCDrawable.h has no nullability marks, so its types import as optionals.

    func addSubview(_ view: UIView?) {
        guard let view else { return }
        let add = { [container] in
            view.frame = container.bounds
            view.autoresizingMask = [.flexibleWidth, .flexibleHeight]
            container.addSubview(view)
        }
        if Thread.isMainThread { add() } else { DispatchQueue.main.async(execute: add) }
    }

    func bounds() -> CGRect {
        container.safeBounds
    }

    // VLCPictureInPictureDrawable

    func mediaController() -> any VLCPictureInPictureMediaControlling {
        self
    }

    func pictureInPictureReady() -> ((any VLCPictureInPictureWindowControlling)?) -> Void {
        { [weak self] pip in
            guard let pip else { return }
            DispatchQueue.main.async {
                MainActor.assumeIsolated { self?.controller?.pictureInPictureReady(pip) }
            }
        }
    }

    // VLCPictureInPictureMediaControlling (live TV: no seeking)

    func play() { player?.play() }  // VLCKit queues play/pause itself

    func pause() { player?.pause() }

    func seek(by offset: Int64, completion: @escaping () -> Void) { completion() }

    func mediaLength() -> Int64 { 0 }

    func mediaTime() -> Int64 { player?.time.value?.int64Value ?? 0 }

    func isMediaSeekable() -> Bool { false }

    func isMediaPlaying() -> Bool { player?.state == .playing }
}
