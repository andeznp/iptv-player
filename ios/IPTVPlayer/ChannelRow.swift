import SwiftUI

private struct NowNextKey: Equatable {
    let index: UInt32
    let guideStamp: Int
    let minute: Int64
}

struct ChannelRow: View {
    @Environment(AppModel.self) private var model
    let channel: ChannelInfo
    let onPlay: () -> Void
    let onSchedule: () -> Void
    @State private var nowNext: NowNext?

    var body: some View {
        let favorite = model.isFavorite(channel)
        HStack(spacing: 12) {
            Button(action: onPlay) {
                HStack(spacing: 12) {
                    LogoView(url: channel.logo, size: 48)
                    VStack(alignment: .leading, spacing: 2) {
                        Text((channel.number.map { "\($0)  " } ?? "") + channel.name)
                            .font(.headline)
                            .lineLimit(1)
                        if let cur = nowNext?.now {
                            Text(cur.title)
                                .font(.subheadline)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                            ProgramProgress(value: cur.progress(at: model.now))
                                .padding(.top, 2)
                        }
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("channel-\(channel.name)")

            Button {
                Task { await model.toggleFavorite(channel.index) }
            } label: {
                Image(systemName: favorite ? "star.fill" : "star")
                    .foregroundStyle(favorite ? Color.yellow : Color.secondary)
                    .font(.title3)
                    .frame(width: 44, height: 44)
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(favorite ? "Remove from favorites" : "Add to favorites")
        }
        .contextMenu {
            Button(action: onPlay) { Label("Watch", systemImage: "play.fill") }
            Button(action: onSchedule) { Label("Schedule", systemImage: "calendar") }
            Button {
                Task { await model.toggleFavorite(channel.index) }
            } label: {
                Label(favorite ? "Remove from favorites" : "Add to favorites", systemImage: favorite ? "star.slash" : "star")
            }
        }
        // Now/next for the rows on screen; again when the guide loads and every minute.
        .task(id: NowNextKey(index: channel.index, guideStamp: model.guideStamp, minute: model.now / 60)) {
            let core = model.core
            let index = channel.index
            nowNext = await io { core.nowNext(indexes: [index], now: nowSeconds()).first }
        }
    }
}

/// A channel's programs from now until tomorrow, with watch and favorite buttons.
struct ScheduleSheet: View {
    @Environment(AppModel.self) private var model
    let channel: ChannelInfo
    /// Nil when opened from the player itself.
    let onPlay: (() -> Void)?
    @State private var programs: [Program]?
    @State private var favorite: Bool?

    var body: some View {
        let isFavorite = favorite ?? model.isFavorite(channel)
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 12) {
                LogoView(url: channel.logo, size: 40)
                Text(channel.name).font(.title3.bold()).lineLimit(2)
                Spacer()
                Button {
                    Task { favorite = await model.toggleFavorite(channel.index) }
                } label: {
                    Image(systemName: isFavorite ? "star.fill" : "star")
                        .foregroundStyle(isFavorite ? Color.yellow : Color.secondary)
                        .font(.title3)
                }
                .accessibilityLabel(isFavorite ? "Remove from favorites" : "Add to favorites")
                if let onPlay {
                    Button("Watch", action: onPlay).buttonStyle(.borderedProminent)
                }
            }
            .padding([.horizontal, .top])

            if let list = programs {
                let visible = list.filter { $0.stop > model.now }
                if visible.isEmpty {
                    Text("No guide for this channel.")
                        .foregroundStyle(.secondary)
                        .padding()
                    Spacer()
                } else {
                    List(Array(visible.enumerated()), id: \.offset) { item in
                        ProgramItem(program: item.element, now: model.now)
                    }
                    .listStyle(.plain)
                }
            } else {
                ProgressView().frame(maxWidth: .infinity).padding(24)
                Spacer()
            }
        }
        .presentationDetents([.medium, .large])
        .task(id: channel.index) {
            let core = model.core
            let index = channel.index
            let t = nowSeconds()
            programs = await io { core.programs(index: index, from: t - 2 * 3600, to: t + 24 * 3600) }
        }
    }
}

private struct ProgramItem: View {
    let program: Program
    let now: Int64
    @State private var open: Bool?

    var body: some View {
        let live = program.isLive(at: now)
        let expanded = open ?? live
        VStack(alignment: .leading, spacing: 4) {
            HStack(alignment: .firstTextBaseline) {
                Text(formatTime(program.start))
                    .font(.subheadline.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .frame(width: 72, alignment: .leading)
                Text(program.title)
                    .fontWeight(live ? .semibold : .regular)
            }
            if live {
                ProgramProgress(value: program.progress(at: now))
            }
            if expanded && !program.description.isEmpty {
                Text(program.description)
                    .font(.footnote)
                    .foregroundStyle(.secondary)
            }
        }
        .padding(.vertical, 4)
        .listRowBackground(live ? Color.accentColor.opacity(0.12) : Color.clear)
        .contentShape(Rectangle())
        .onTapGesture { open = !expanded }
    }
}
