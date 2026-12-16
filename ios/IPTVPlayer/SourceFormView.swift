import SwiftUI
import UniformTypeIdentifiers

/// Add or edit a playlist (Xtream login or M3U link/file).
struct SourceFormView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.dismiss) private var dismiss
    let sourceId: String?

    @State private var xtream = true
    @State private var name = ""
    @State private var servers = ""
    @State private var username = ""
    @State private var password = ""
    @State private var showPassword = false
    @State private var hls = false
    @State private var location = ""
    @State private var epgUrl = ""
    @State private var loaded = false
    @State private var error: String?
    @State private var saving = false
    @State private var confirmDelete = false
    @State private var pickFile = false

    private var editing: Bool { sourceId != nil }

    var body: some View {
        NavigationStack {
            Form {
                if !editing {
                    Picker("Kind", selection: $xtream) {
                        Text("Xtream login").tag(true)
                        Text("M3U link or file").tag(false)
                    }
                    .pickerStyle(.segmented)
                    .listRowBackground(Color.clear)
                    .listRowInsets(EdgeInsets())
                    .accessibilityIdentifier("sourceKind")
                }
                Section {
                    TextField("Name", text: $name)
                        .accessibilityIdentifier("name")
                }
                if xtream {
                    Section {
                        TextField("Server address", text: $servers, axis: .vertical)
                            .lineLimit(1...4)
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .accessibilityIdentifier("servers")
                        TextField("Username", text: $username)
                            .textContentType(.username)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .accessibilityIdentifier("username")
                        HStack {
                            Group {
                                if showPassword {
                                    TextField(editing ? "Password (unchanged)" : "Password", text: $password)
                                } else {
                                    SecureField(editing ? "Password (unchanged)" : "Password", text: $password)
                                }
                            }
                            .textContentType(.password)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .accessibilityIdentifier("password")
                            Button {
                                showPassword.toggle()
                            } label: {
                                Image(systemName: showPassword ? "eye.slash" : "eye")
                            }
                            .buttonStyle(.borderless)
                            .accessibilityLabel(showPassword ? "Hide password" : "Show password")
                        }
                    } footer: {
                        Text("For example http://host:8080. Several addresses (one per line) are tried in order. The password is kept in this phone's Keychain only.")
                    }
                    Section {
                        Toggle("Use HLS streams (.m3u8)", isOn: $hls)
                    } footer: {
                        Text("Try this if channels stutter or don't start. Off uses MPEG-TS.")
                    }
                } else {
                    Section {
                        TextField("Playlist link", text: $location, axis: .vertical)
                            .lineLimit(1...3)
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .accessibilityIdentifier("playlistLink")
                        Button("Choose a file instead") { pickFile = true }
                    }
                    Section {
                        TextField("TV guide link (optional)", text: $epgUrl)
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .accessibilityIdentifier("epgLink")
                    } footer: {
                        Text("XMLTV link. Leave empty to use the one in the playlist.")
                    }
                }
                if let error {
                    Section {
                        Text(error).foregroundStyle(.red)
                    }
                }
                Section {
                    Button {
                        save()
                    } label: {
                        Text(saving ? "Saving…" : "Save and load").frame(maxWidth: .infinity)
                    }
                    .disabled(saving || !loaded)
                    .accessibilityIdentifier("save")
                    if editing {
                        Button("Delete playlist", role: .destructive) { confirmDelete = true }
                            .frame(maxWidth: .infinity)
                    }
                }
            }
            .navigationTitle(editing ? "Edit playlist" : "Add playlist")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button("Cancel") { dismiss() }
                }
            }
            .fileImporter(isPresented: $pickFile, allowedContentTypes: [.item]) { result in
                switch result {
                case .success(let url):
                    Task {
                        do {
                            location = try await model.importPlaylistFile(url)
                            if name.trimmingCharacters(in: .whitespaces).isEmpty { name = "Playlist file" }
                        } catch {
                            self.error = "Could not open the file: \(error.localizedDescription)"
                        }
                    }
                case .failure(let e):
                    error = e.localizedDescription
                }
            }
            .confirmationDialog("Delete this playlist?", isPresented: $confirmDelete, titleVisibility: .visible) {
                Button("Delete", role: .destructive) {
                    guard let id = sourceId else { return }
                    Task {
                        await model.removeSource(id)
                        dismiss()
                    }
                }
            } message: {
                Text("Its saved login and favorites are removed from this phone.")
            }
            .task { await fill() }
        }
        .interactiveDismissDisabled(saving)
    }

    private func fill() async {
        guard let id = sourceId, !loaded else {
            loaded = true
            return
        }
        let core = model.core
        let form = await io { core.sourceForm(id: id) }
        if let form {
            name = form.name
            switch form.kind {
            case .xtream(let s, let u, _, let h):
                xtream = true
                servers = s.joined(separator: "\n")
                username = u
                hls = h
            case .m3u(let loc, let epg):
                xtream = false
                location = loc
                epgUrl = epg ?? ""
            }
        }
        loaded = true
    }

    private func save() {
        error = nil
        saving = true
        let kind: SourceFormKind
        if xtream {
            let list = servers
                .split(whereSeparator: { $0 == "\n" || $0 == "," || $0 == " " })
                .map { $0.trimmingCharacters(in: .whitespaces) }
                .filter { !$0.isEmpty }
            kind = .xtream(servers: list, username: username, password: password, hls: hls)
        } else {
            let epg = epgUrl.trimmingCharacters(in: .whitespacesAndNewlines)
            kind = .m3u(location: location.trimmingCharacters(in: .whitespacesAndNewlines), epgUrl: epg.isEmpty ? nil : epg)
        }
        let form = SourceForm(id: sourceId, name: name, kind: kind)
        Task {
            let message = await model.saveSource(form)
            saving = false
            if let message { error = message } else { dismiss() }
        }
    }
}
