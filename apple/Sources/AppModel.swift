import Foundation

/// Owns core's store. Its calls can wait on the network, so they run off the main thread.
@MainActor
final class AppModel: ObservableObject {
    let store: PlaylistStore
    @Published var playlists: [PlaylistInfo] = []
    @Published var loading = true
    @Published var message: String?

    init() {
        let files = FileManager.default
        let caches = files.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        #if os(tvOS)
        // tvOS gives apps no lasting storage, only Caches, which the system may empty.
        // The Keychain and the Sync Hub bring a TV's settings back; see docs/APPLE.md.
        let settingsFolder = caches
        #else
        let settingsFolder = files.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        #endif
        try? files.createDirectory(at: settingsFolder, withIntermediateDirectories: true)
        store = PlaylistStore(
            settingsPath: settingsFolder.appendingPathComponent("settings.json").path,
            cacheDir: caches.path,
            vault: KeychainVault()
        )
    }

    /// Runs one of core's calls on a background thread.
    func run<T>(_ work: @escaping (PlaylistStore) throws -> T) async throws -> T {
        let store = store
        return try await Task.detached { try work(store) }.value
    }

    /// Opens the playlist in use, as the TV's splash does.
    func start() async {
        message = store.startupNotice()
        await open(store.playlists().first(where: { $0.active }))
    }

    func open(_ playlist: PlaylistInfo?) async {
        loading = true
        do {
            playlists = try await run { store in
                if let playlist { try store.openPlaylist(id: playlist.id) }
                return store.playlists()
            }
        } catch {
            message = error.localizedDescription
            playlists = store.playlists()
        }
        loading = false
    }
}

extension Kind {
    var title: String {
        switch self {
        case .live: "Live TV"
        case .movie: "Movies"
        case .series: "Series"
        }
    }
}
