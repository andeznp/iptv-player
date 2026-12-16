import SwiftUI

private let rowHeight: CGFloat = 64
private let nameWidth: CGFloat = 112
private let rulerHeight: CGFloat = 28
private let pointsPerMinute: CGFloat = 4
private let hoursBack: Int64 = 1
private let hoursAhead: Int64 = 24

private func x(for t: Int64, from start: Int64) -> CGFloat {
    CGFloat(t - start) / 60 * pointsPerMinute
}

/// Timeline grid for the channels of one category. Channel names stay on the
/// left and the times on top while the grid scrolls both ways.
struct GuideView: View {
    @Environment(AppModel.self) private var model
    let category: CategoryInfo

    /// The grid starts on the half hour before "now minus an hour".
    @State private var start: Int64 = (nowSeconds() - hoursBack * 3600) / 1800 * 1800
    @State private var channels: [ChannelInfo]?
    /// Programs per channel, with the guide load they came from.
    @State private var programs: [UInt32: (stamp: Int, list: [Program])] = [:]
    @State private var schedule: ChannelInfo?
    @State private var pending: UInt32?

    private var end: Int64 { start + (hoursBack + hoursAhead) * 3600 }

    var body: some View {
        Group {
            if let list = channels {
                if list.isEmpty {
                    Text("No channels.").foregroundStyle(.secondary)
                } else {
                    grid(list)
                }
            } else {
                ProgressView()
            }
        }
        .navigationTitle(category.name)
        .navigationBarTitleDisplayMode(.inline)
        .task {
            let core = model.core
            let id = category.id
            channels = await io { core.channels(categoryId: id) }
        }
        .sheet(item: $schedule, onDismiss: {
            if let p = pending { model.play(p, list: (channels ?? []).map(\.index)) }
            pending = nil
        }) { ch in
            ScheduleSheet(channel: ch, onPlay: {
                pending = ch.index
                schedule = nil
            })
        }
    }

    private func grid(_ list: [ChannelInfo]) -> some View {
        let width = x(for: end, from: start)
        let indexes = list.map(\.index)
        // Open on the half hour before "now", so the first time label is at the edge.
        let slot = max(start, (nowSeconds() - 1800) / 1800 * 1800)
        return GeometryReader { geo in
            ScrollViewReader { proxy in
                ScrollView([.horizontal, .vertical]) {
                    VStack(alignment: .leading, spacing: 0) {
                        ruler(width: width)
                            .overlay(alignment: .topLeading) {
                                Color.clear.frame(width: 1, height: 1)
                                    .id("now")
                                    .padding(.leading, x(for: slot, from: start))
                            }
                            .zIndex(2)
                        LazyVStack(alignment: .leading, spacing: 0) {
                            ForEach(list) { ch in
                                row(ch, width: width, indexes: indexes)
                                    // Again when a newly loaded guide replaces the old one.
                                    .task(id: model.guideStamp) { await loadPrograms(ch.index, stamp: model.guideStamp) }
                            }
                        }
                    }
                    // A short list sits at the top, not in the middle: a 2D scroll
                    // view centres content smaller than itself.
                    .frame(minHeight: geo.size.height, alignment: .topLeading)
                }
                .defaultScrollAnchor(.topLeading)
                .onAppear { proxy.scrollTo("now", anchor: .topLeading) }
            }
        }
    }

    /// Time labels; stays at the top while scrolling down.
    private func ruler(width: CGFloat) -> some View {
        HStack(spacing: 0) {
            Color(.systemBackground)
                .frame(width: nameWidth, height: rulerHeight)
                .stickyLeading()
                .zIndex(1)
            ZStack(alignment: .topLeading) {
                ForEach(Array(stride(from: start, to: end, by: 1800)), id: \.self) { t in
                    Text(formatTime(t))
                        .font(.caption.monospacedDigit())
                        .foregroundStyle(.secondary)
                        .fixedSize()
                        .padding(.leading, 4)
                        .frame(height: rulerHeight)
                        .offset(x: x(for: t, from: start))
                }
            }
            .frame(width: width, height: rulerHeight, alignment: .topLeading)
        }
        .background(Color(.systemBackground))
        .overlay(alignment: .bottom) { Divider() }
        .visualEffect { content, geo in
            content.offset(y: max(0, -geo.frame(in: .scrollView).minY))
        }
    }

    private func row(_ ch: ChannelInfo, width: CGFloat, indexes: [UInt32]) -> some View {
        HStack(spacing: 0) {
            Button {
                model.play(ch.index, list: indexes)
            } label: {
                VStack(spacing: 2) {
                    LogoView(url: ch.logo, size: 28)
                    Text(ch.name).font(.caption2).lineLimit(1).foregroundStyle(.primary)
                }
                .padding(6)
                .frame(width: nameWidth, height: rowHeight)
                .background(Color(.systemBackground))
            }
            .buttonStyle(.plain)
            .stickyLeading()
            .zIndex(1)

            ZStack(alignment: .topLeading) {
                ForEach(Array((programs[ch.index]?.list ?? []).enumerated()), id: \.offset) { item in
                    ProgramCell(program: item.element, start: start, end: end, now: model.now) { schedule = ch }
                }
                // "Now" line.
                Rectangle()
                    .fill(Color.accentColor)
                    .frame(width: 2, height: rowHeight)
                    .offset(x: x(for: model.now, from: start))
                    .allowsHitTesting(false)
            }
            .frame(width: width, height: rowHeight, alignment: .topLeading)
        }
        .overlay(alignment: .bottom) { Divider() }
    }

    private func loadPrograms(_ index: UInt32, stamp: Int) async {
        guard programs[index]?.stamp != stamp else { return }
        let core = model.core
        let (from, to) = (start, end)
        let list = await io { core.programs(index: index, from: from, to: to) }
        programs[index] = (stamp, list)
    }
}

private struct ProgramCell: View {
    let program: Program
    let start: Int64
    let end: Int64
    let now: Int64
    let onTap: () -> Void

    var body: some View {
        let from = max(program.start, start)
        let to = min(program.stop, end)
        if to > from {
            let cellX = x(for: from, from: start)
            let w = x(for: to, from: start) - cellX
            let live = program.isLive(at: now)
            Button(action: onTap) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(program.title)
                        .font(.footnote.weight(.medium))
                        .lineLimit(2)
                    Text(formatTime(program.start))
                        .font(.caption2)
                        .opacity(0.8)
                }
                .foregroundStyle(live ? Color.primary : Color.secondary)
                // A program that began off screen keeps its title at the visible edge.
                .visualEffect { content, geo in
                    let shown = geo.frame(in: .scrollView).minX
                    let inset = min(max(0, nameWidth - shown), max(0, w - 72))
                    return content.offset(x: inset)
                }
                .padding(.horizontal, 6)
                .padding(.vertical, 4)
                .frame(width: max(w - 2, 0), height: rowHeight - 2, alignment: .topLeading)
                .background(
                    RoundedRectangle(cornerRadius: 6)
                        .fill(live ? Color.accentColor.opacity(0.25) : Color(.secondarySystemFill))
                )
                .clipShape(RoundedRectangle(cornerRadius: 6))
            }
            .buttonStyle(.plain)
            // Placed by layout (not offset), so the sticky title sees its real position.
            .padding(.leading, cellX + 1)
            .padding(.top, 1)
        }
    }
}

private extension View {
    /// Keeps the view at the left edge while the grid scrolls sideways.
    func stickyLeading() -> some View {
        visualEffect { content, geo in
            content.offset(x: max(0, -geo.frame(in: .scrollView).minX))
        }
    }
}
