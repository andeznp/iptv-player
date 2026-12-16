import SwiftUI

enum Route: Hashable {
    case category(CategoryInfo)
    case guide(CategoryInfo)
}

/// Add (sourceId nil) or edit a playlist.
struct EditTarget: Identifiable {
    let id = UUID()
    let sourceId: String?
}

/// The channel browser: categories, channel lists, search, and the menus.
struct RootView: View {
    @Environment(AppModel.self) private var model
    @State private var path: [Route] = []
    @State private var editing: EditTarget?
    @State private var query = ""

    var body: some View {
        @Bindable var model = model
        NavigationStack(path: $path) {
            content
                .navigationTitle(title)
                .navigationBarTitleDisplayMode(.inline)
                .toolbarTitleMenu { playlistMenu }
                .toolbar {
                    ToolbarItem(placement: .topBarTrailing) { moreMenu }
                }
                .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .automatic), prompt: "Search all channels")
                .navigationDestination(for: Route.self) { route in
                    switch route {
                    case .category(let c): ChannelListView(category: c)
                    case .guide(let c): GuideView(category: c)
                    }
                }
        }
        .sheet(item: $editing) { target in
            SourceFormView(sourceId: target.sourceId)
        }
        .fullScreenCover(item: $model.playRequest) { request in
            PlayerScreen(request: request)
        }
        // Another playlist starts at its category list.
        .onChange(of: model.playlist.info?.sourceId) {
            path = []
            query = ""
        }
    }

    private var title: String {
        if let id = model.playlist.info?.sourceId, let s = model.sources.first(where: { $0.id == id }) {
            return s.name
        }
        if case .loading(_, let name) = model.playlist, !name.isEmpty { return name }
        return "IPTV Player"
    }

    private var activeSourceId: String? {
        switch model.playlist {
        case .loaded(let info): return info.sourceId
        case .failed(let id, _, _): return id
        case .loading(let id, _): return id
        default: return nil
        }
    }

    @ViewBuilder private var content: some View {
        switch model.playlist {
        case .none:
            if model.sources.isEmpty {
                WelcomeView { editing = EditTarget(sourceId: nil) }
            } else {
                ProgressView()
            }
        case .loading(let sourceId, _):
            VStack(spacing: 16) {
                ProgressView("Loading channels…")
                Text("Big playlists can take a minute. If it never finishes, check the server address and login.")
                    .font(.footnote)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(.secondary)
                // Saving the form starts a new load; this one is then ignored.
                Button("Edit playlist") { editing = EditTarget(sourceId: sourceId) }
                    .buttonStyle(.bordered)
            }
            .padding(24)
        case .failed(let sourceId, let message, let login):
            VStack(spacing: 12) {
                Text(login ? "The server refused the login." : "Could not load the playlist.")
                    .font(.headline)
                Text(message)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(.secondary)
                HStack(spacing: 12) {
                    Button("Try again") { model.load(sourceId) }
                        .buttonStyle(.borderedProminent)
                    Button("Edit playlist") { editing = EditTarget(sourceId: sourceId) }
                        .buttonStyle(.bordered)
                }
                .padding(.top, 4)
            }
            .padding(24)
        case .loaded(let info):
            if query.trimmingCharacters(in: .whitespaces).isEmpty {
                CategoriesView(info: info)
            } else {
                SearchResultsView(query: query)
            }
        }
    }

    @ViewBuilder private var playlistMenu: some View {
        ForEach(model.sources, id: \.id) { s in
            Button {
                model.load(s.id)
            } label: {
                if s.id == model.playlist.info?.sourceId {
                    Label(s.name, systemImage: "checkmark")
                } else {
                    Text(s.name)
                }
            }
        }
        Divider()
        Button { editing = EditTarget(sourceId: nil) } label: { Label("Add playlist", systemImage: "plus") }
    }

    private var moreMenu: some View {
        Menu {
            if let id = activeSourceId {
                Button { editing = EditTarget(sourceId: id) } label: { Label("Edit playlist", systemImage: "pencil") }
            }
            Button { editing = EditTarget(sourceId: nil) } label: { Label("Add playlist", systemImage: "plus") }
                .accessibilityIdentifier("addPlaylist")
            if let info = model.playlist.info {
                Button { model.load(info.sourceId) } label: { Label("Reload channels", systemImage: "arrow.clockwise") }
                if info.hasGuide {
                    Button { model.loadGuide(force: true) } label: { Label("Update TV guide", systemImage: "calendar") }
                }
            }
            Picker("Theme", selection: Binding(get: { model.theme }, set: { model.setTheme($0) })) {
                Text("Follow phone").tag("system")
                Text("Light").tag("light")
                Text("Dark").tag("dark")
            }
            .pickerStyle(.menu)
        } label: {
            Image(systemName: "ellipsis.circle")
                .accessibilityLabel("More")
        }
        .accessibilityIdentifier("moreMenu")
    }
}

private struct WelcomeView: View {
    let onAdd: () -> Void

    var body: some View {
        VStack(spacing: 12) {
            Text("Welcome").font(.largeTitle.bold())
            Text("Add your IPTV provider's Xtream login or an M3U playlist link to start watching.")
                .multilineTextAlignment(.center)
                .foregroundStyle(.secondary)
            Button("Add playlist", action: onAdd)
                .buttonStyle(.borderedProminent)
                .padding(.top, 12)
                .accessibilityIdentifier("welcomeAdd")
        }
        .padding(24)
    }
}

private struct CategoriesView: View {
    @Environment(AppModel.self) private var model
    let info: PlaylistInfo
    @State private var last: ChannelInfo?

    var body: some View {
        List {
            if let ch = last {
                Section {
                    Button {
                        model.play(ch.index, list: [ch.index])
                    } label: {
                        HStack(spacing: 12) {
                            LogoView(url: ch.logo, size: 40)
                            VStack(alignment: .leading) {
                                Text("Continue watching").font(.caption).foregroundStyle(.secondary)
                                Text(ch.name).font(.headline).lineLimit(1)
                            }
                            Spacer()
                            Image(systemName: "play.fill")
                        }
                    }
                    .foregroundStyle(.primary)
                }
            }
            Section {
                ForEach(info.categories) { c in
                    NavigationLink(value: Route.category(c)) {
                        HStack {
                            Image(systemName: c.id == favoritesId ? "star.fill" : "folder")
                                .foregroundStyle(c.id == favoritesId ? Color.yellow : Color.accentColor)
                                .frame(width: 28)
                                .accessibilityHidden(true)
                            Text(c.name).lineLimit(1)
                            Spacer()
                            Text("\(c.count)").foregroundStyle(.secondary)
                        }
                    }
                    .accessibilityIdentifier("category-\(c.name)")
                }
            } footer: {
                if let status { Text("\(info.channelCount) channels. \(status)") }
            }
        }
        .task(id: info.lastChannel) {
            guard let idx = info.lastChannel else { last = nil; return }
            let core = model.core
            last = await io { core.channel(index: idx) }
        }
    }

    private var status: String? {
        switch model.guide {
        case .none: return nil
        case .loading: return "Loading TV guide…"
        case .ready(let matched, let channels): return matched > 0 ? "TV guide for \(matched) of \(channels) channels." : nil
        case .failed(let message): return "TV guide could not load: \(message)"
        }
    }
}

struct ChannelListView: View {
    @Environment(AppModel.self) private var model
    let category: CategoryInfo
    @State private var channels: [ChannelInfo]?

    /// Only the favorites list itself reloads when a star is tapped; other
    /// lists update the row in place.
    private var reloadKey: Int { category.id == favoritesId ? model.favoritesVersion : 0 }

    var body: some View {
        Group {
            if let list = channels {
                if list.isEmpty {
                    Text(category.id == favoritesId
                         ? "No favorites yet. Tap the star next to a channel to add it."
                         : "No channels.")
                        .multilineTextAlignment(.center)
                        .foregroundStyle(.secondary)
                        .padding(24)
                } else {
                    ChannelsList(channels: list)
                }
            } else {
                ProgressView()
            }
        }
        .navigationTitle(category.name)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if model.playlist.info?.hasGuide == true {
                ToolbarItem(placement: .topBarTrailing) {
                    NavigationLink(value: Route.guide(category)) {
                        Image(systemName: "calendar")
                    }
                    .accessibilityLabel("TV guide")
                    .accessibilityIdentifier("openGuide")
                }
            }
        }
        .task(id: reloadKey) {
            let core = model.core
            let id = category.id
            channels = await io { core.channels(categoryId: id) }
        }
    }
}

private struct SearchResultsView: View {
    @Environment(AppModel.self) private var model
    let query: String
    @State private var results: [ChannelInfo]?

    var body: some View {
        Group {
            if let list = results {
                if list.isEmpty {
                    Text("No channels found.").foregroundStyle(.secondary)
                } else {
                    ChannelsList(channels: list)
                }
            } else {
                ProgressView()
            }
        }
        .task(id: query) {
            // Wait for typing to pause.
            try? await Task.sleep(for: .milliseconds(200))
            guard !Task.isCancelled else { return }
            let core = model.core
            let q = query
            let found = await io { core.search(query: q) }
            guard !Task.isCancelled else { return }
            results = found
        }
    }
}

/// Rows of channels: tap to watch, star to add to favorites, press and hold
/// for the schedule.
struct ChannelsList: View {
    @Environment(AppModel.self) private var model
    let channels: [ChannelInfo]
    @State private var schedule: ChannelInfo?
    /// "Watch" in the schedule: opened once the sheet is gone (two
    /// presentations at once can be dropped).
    @State private var pending: UInt32?

    var body: some View {
        let indexes = channels.map(\.index)
        List(channels) { ch in
            ChannelRow(channel: ch, onPlay: { model.play(ch.index, list: indexes) }, onSchedule: { schedule = ch })
        }
        .listStyle(.plain)
        .sheet(item: $schedule, onDismiss: {
            if let p = pending { model.play(p, list: indexes) }
            pending = nil
        }) { ch in
            ScheduleSheet(channel: ch, onPlay: {
                pending = ch.index
                schedule = nil
            })
        }
    }
}
