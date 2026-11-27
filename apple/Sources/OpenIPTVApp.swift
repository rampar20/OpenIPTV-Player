import SwiftUI

/// The app for iPhone, iPad, and Apple TV. Every playlist, guide, and sync rule lives in
/// openiptv-core, reached through the generated `openiptv_mobile.swift`, as on Android.
@main
struct OpenIPTVApp: App {
    @StateObject private var model = AppModel()

    var body: some Scene {
        WindowGroup {
            ContentView()
                .environmentObject(model)
        }
    }
}
