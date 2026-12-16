import AVKit
import SwiftUI

private struct HideKey: Equatable {
    let shown: Bool
    let channel: UInt32?
}

private struct NowKey: Equatable {
    let channel: UInt32?
    let minute: Int64
    let guideStamp: Int
}

/// Full-screen live TV: tap for the controls, swipe up/down (or the arrows)
/// to change channel.
struct PlayerScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    @Environment(\.scenePhase) private var scenePhase
    let request: PlayRequest

    @State private var controller: PlayerController?
    @State private var controls = true
    @State private var schedule = false
    @State private var audioChoices: [AudioTrackItem] = []
    @State private var audioDialog = false
    @State private var nowNext: NowNext?

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if let c = controller {
                screen(c)
            }
        }
        .statusBarHidden(!controls)
        .persistentSystemOverlays(.hidden)
        .onAppear {
            if controller == nil { controller = PlayerController(model: model, request: request) }
        }
        .onDisappear { controller?.close() }
        .onChange(of: scenePhase) { _, phase in
            switch phase {
            case .active: controller?.scene(active: true)
            case .background: controller?.scene(active: false)
            default: break
            }
        }
    }

    @ViewBuilder
    private func screen(_ c: PlayerController) -> some View {
        ZStack {
            VideoHost(controller: c)
                .ignoresSafeArea()

            // Taps and swipes over the whole picture.
            Color.clear
                .contentShape(Rectangle())
                .ignoresSafeArea()
                .onTapGesture { withAnimation(.easeInOut(duration: 0.2)) { controls.toggle() } }
                .gesture(
                    DragGesture(minimumDistance: 30)
                        .onEnded { v in
                            guard abs(v.translation.height) > abs(v.translation.width) else { return }
                            if v.translation.height < -80 { c.zap(+1) } else if v.translation.height > 80 { c.zap(-1) }
                        }
                )

            if c.onTV {
                VStack(spacing: 12) {
                    Image(systemName: "tv").font(.system(size: 48))
                    Text("Playing on your TV").font(.headline)
                }
                .foregroundStyle(.white.opacity(0.8))
                .allowsHitTesting(false)
            }

            if let msg = c.status, c.failed == nil {
                VStack(spacing: 12) {
                    ProgressView().tint(.white).controlSize(.large)
                    Text(msg).foregroundStyle(.white)
                }
                .allowsHitTesting(false)
            }

            if let msg = c.failed {
                VStack(spacing: 16) {
                    Text(msg)
                        .font(.headline)
                        .foregroundStyle(.white)
                        .multilineTextAlignment(.center)
                    HStack(spacing: 12) {
                        Button("Try again") { c.retry() }
                            .buttonStyle(.borderedProminent)
                        Button("Back to channels") { close(c) }
                            .buttonStyle(.bordered)
                            .tint(.white)
                    }
                }
                .padding(32)
            }

            if controls {
                controlsOverlay(c)
                    .transition(.opacity)
            }
        }
        // Controls hide after a few seconds.
        .task(id: HideKey(shown: controls, channel: c.index)) {
            guard controls else { return }
            try? await Task.sleep(for: .seconds(5))
            guard !Task.isCancelled else { return }
            withAnimation(.easeInOut(duration: 0.3)) { controls = false }
        }
        .task(id: NowKey(channel: c.channel?.index, minute: model.now / 60, guideStamp: model.guideStamp)) {
            guard let index = c.channel?.index else { nowNext = nil; return }
            let core = model.core
            nowNext = await io { core.nowNext(indexes: [index], now: nowSeconds()).first }
        }
        .sheet(isPresented: $schedule) {
            if let ch = c.channel {
                ScheduleSheet(channel: ch, onPlay: nil)
            }
        }
        .confirmationDialog("Audio", isPresented: $audioDialog, titleVisibility: .visible) {
            ForEach(audioChoices) { t in
                Button((t.selected ? "✓ " : "") + t.name) { c.selectAudioTrack(t.id) }
            }
        } message: {
            if audioChoices.isEmpty { Text("No other audio tracks.") }
        }
    }

    private func controlsOverlay(_ c: PlayerController) -> some View {
        VStack(spacing: 0) {
            // Top bar.
            HStack(spacing: 4) {
                iconButton("chevron.down", label: "Back") { close(c) }
                Spacer(minLength: 4)
                if let ch = c.channel {
                    let fav = model.isFavorite(ch)
                    iconButton(fav ? "star.fill" : "star", label: fav ? "Remove from favorites" : "Add to favorites") {
                        Task { await model.toggleFavorite(ch.index) }
                    }
                    iconButton("calendar", label: "TV guide") { schedule = true }
                }
                iconButton("speaker.wave.2", label: "Audio track") {
                    Task {
                        audioChoices = await c.audioTrackItems()
                        audioDialog = true
                    }
                }
                iconButton(c.fill ? "arrow.down.right.and.arrow.up.left" : "arrow.up.left.and.arrow.down.right",
                           label: c.fill ? "Fit to screen" : "Fill screen") { c.fill.toggle() }
                if c.pipPossible && !c.onTV {
                    iconButton("pip.enter", label: "Picture in picture") { c.startPictureInPicture() }
                }
                RoutePicker()
                    .frame(width: 44, height: 44)
                    .accessibilityLabel("AirPlay")
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(LinearGradient(colors: [.black.opacity(0.7), .clear], startPoint: .top, endPoint: .bottom).ignoresSafeArea())

            Spacer()

            // Channel up / down.
            if c.list.count > 1 {
                HStack {
                    Spacer()
                    VStack(spacing: 8) {
                        iconButton("chevron.up", label: "Previous channel", size: 28) { c.zap(-1) }
                        iconButton("chevron.down", label: "Next channel", size: 28) { c.zap(+1) }
                    }
                    .padding(.trailing, 8)
                }
            }

            Spacer()

            // Channel, and now / next.
            VStack(alignment: .leading, spacing: 6) {
                if let ch = c.channel {
                    HStack(spacing: 10) {
                        LogoView(url: ch.logo, size: 36)
                        Text(ch.name)
                            .font(.title3.bold())
                            .foregroundStyle(.white)
                            .lineLimit(1)
                    }
                    .padding(.bottom, 4)
                }
                if let cur = nowNext?.now {
                    HStack(spacing: 12) {
                        Text("\(formatTime(cur.start)) – \(formatTime(cur.stop))")
                            .foregroundStyle(.white.opacity(0.8))
                            .font(.subheadline.monospacedDigit())
                        Text(cur.title)
                            .foregroundStyle(.white)
                            .fontWeight(.semibold)
                            .lineLimit(1)
                    }
                    ProgramProgress(value: cur.progress(at: model.now))
                    if let nx = nowNext?.next {
                        Text("Next: \(formatTime(nx.start))  \(nx.title)")
                            .foregroundStyle(.white.opacity(0.8))
                            .font(.subheadline)
                            .lineLimit(1)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.horizontal, 24)
            .padding(.vertical, 12)
            .background(LinearGradient(colors: [.clear, .black.opacity(0.8)], startPoint: .top, endPoint: .bottom).ignoresSafeArea())
        }
    }

    private func iconButton(_ symbol: String, label: String, size: CGFloat = 20, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: symbol)
                .font(.system(size: size, weight: .semibold))
                .foregroundStyle(.white)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
        }
        .accessibilityLabel(label)
    }

    private func close(_ c: PlayerController) {
        c.close()
        dismiss()
    }
}

/// The phone's video area. The player puts VLC's view in it (or on the TV).
private struct VideoHost: UIViewRepresentable {
    let controller: PlayerController

    func makeUIView(context: Context) -> HostView {
        let v = HostView()
        v.backgroundColor = .black
        controller.attach(phoneHost: v)
        return v
    }

    func updateUIView(_ uiView: HostView, context: Context) {}

    final class HostView: UIView {
        override func layoutSubviews() {
            super.layoutSubviews()
            for v in subviews { v.frame = bounds }
        }
    }
}

/// The system AirPlay button: sends the sound to an AirPlay speaker or TV.
/// (The picture goes to a TV through screen mirroring; see ExternalDisplay.)
private struct RoutePicker: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let v = AVRoutePickerView()
        v.tintColor = .white
        v.activeTintColor = .systemBlue
        v.prioritizesVideoDevices = true
        return v
    }

    func updateUIView(_ uiView: AVRoutePickerView, context: Context) {}
}
