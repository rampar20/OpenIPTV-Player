import SwiftUI

/// A first, plain set of screens to prove the core library, the Keychain, and playback on
/// real devices. The real screens follow Android's layouts and Theme.kt's colours.
struct ContentView: View {
    @EnvironmentObject private var model: AppModel

    var body: some View {
        NavigationStack {
            Group {
                if model.loading {
                    ProgressView("Loading the playlist")
                } else {
                    HomeView()
                }
            }
            .navigationDestination(for: Kind.self) { CategoriesView(kind: $0) }
            .navigationDestination(for: Category.self) { ItemsView(category: $0) }
            .navigationDestination(for: Item.self) { PlayerScreen(item: $0) }
        }
        .task { await model.start() }
    }
}

private struct HomeView: View {
    @EnvironmentObject private var model: AppModel

    var body: some View {
        List {
            if let message = model.message {
                Section { Text(message) }
            }
            Section("Watch") {
                NavigationLink(Kind.live.title, value: Kind.live)
                NavigationLink(Kind.movie.title, value: Kind.movie)
            }
            Section("Playlists") {
                ForEach(model.playlists, id: \.id) { playlist in
                    Button {
                        Task { await model.open(playlist) }
                    } label: {
                        HStack {
                            Text(playlist.name)
                            Spacer()
                            if playlist.active { Text("Connected").foregroundStyle(.secondary) }
                        }
                    }
                }
            }
        }
        .navigationTitle("OpenIPTV")
    }
}

private struct CategoriesView: View {
    let kind: Kind
    @EnvironmentObject private var model: AppModel
    @State private var categories: [Category] = []
    @State private var problem: String?

    var body: some View {
        List(categories, id: \.id) { category in
            if category.locked {
                Label(category.name, systemImage: "lock.fill").foregroundStyle(.secondary)
            } else {
                NavigationLink(category.name, value: category)
            }
        }
        .overlay { if let problem { Text(problem).padding() } }
        .navigationTitle(kind.title)
        .task {
            do {
                categories = try await model.run { try $0.categories(kind: kind, includeHidden: false) }
            } catch {
                problem = error.localizedDescription
            }
        }
    }
}

private struct ItemsView: View {
    let category: Category
    @EnvironmentObject private var model: AppModel
    @State private var items: [Item] = []
    @State private var problem: String?

    var body: some View {
        List(items, id: \.id) { item in
            if item.blocked {
                Label(item.title, systemImage: "lock.fill").foregroundStyle(.secondary)
            } else {
                NavigationLink(item.title, value: item)
            }
        }
        .overlay { if let problem { Text(problem).padding() } }
        .navigationTitle(category.name)
        .task {
            do {
                items = try await model.run { try $0.items(category: category) }
            } catch {
                problem = error.localizedDescription
            }
        }
    }
}
