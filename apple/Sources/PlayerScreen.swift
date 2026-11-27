import AVKit
import SwiftUI

/// Plays one title with AVPlayer, which takes HLS and MP4 but not a raw MPEG-TS stream.
/// So a live MPEG-TS channel goes through core's recorder, which serves it as local HLS, as
/// the Android app does for pausing live TV. See docs/APPLE.md for the formats AVPlayer lacks.
struct PlayerScreen: View {
    let item: Item
    @EnvironmentObject private var model: AppModel
    @StateObject private var playback = Playback()

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if let player = playback.player {
                VideoPlayer(player: player).ignoresSafeArea()
            } else if let message = playback.message {
                Text(message).foregroundStyle(.white).padding()
            } else {
                ProgressView().tint(.white)
            }
        }
        .task { await playback.start(item, model: model) }
        .onDisappear { playback.stop(model: model) }
    }
}

@MainActor
private final class Playback: ObservableObject {
    @Published var player: AVPlayer?
    @Published var message: String?
    private var recorder: TimeshiftSession?
    private var holding = false

    func start(_ item: Item, model: AppModel) async {
        // The Sync Hub's connection count, as Android's withConnection asks.
        let begin = (try? await model.run { $0.beginStream(title: item.title, take: true) })
        guard begin?.play ?? true else {
            message = "All \(begin?.max ?? 0) connections for this playlist are in use."
            return
        }
        holding = true

        var address = item.playUrl
        if item.kind == .live && canTimeshift(url: address) {
            let folder = FileManager.default.urls(for: .cachesDirectory, in: .userDomainMask)[0]
                .appendingPathComponent("timeshift")
            try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let megabytes = Self.recorderMegabytes(folder)
            let source = address
            recorder = try? await Task.detached {
                try TimeshiftSession.start(
                    url: source, userAgent: item.userAgent, referrer: item.referrer,
                    dir: folder.path, maxMegabytes: megabytes, maxMinutes: 30
                )
            }.value
            if let recorder { address = recorder.playlistUrl() }
        }
        guard let url = URL(string: address) else {
            message = "This address cannot be played."
            return
        }
        var headers: [String: String] = [:]
        if recorder == nil {
            if let agent = item.userAgent { headers["User-Agent"] = agent }
            if let referrer = item.referrer { headers["Referer"] = referrer }
        }
        let asset = AVURLAsset(url: url, options: headers.isEmpty ? nil : ["AVURLAssetHTTPHeaderFieldsKey": headers])
        let player = AVPlayer(playerItem: AVPlayerItem(asset: asset))
        self.player = player
        player.play()
    }

    func stop(model: AppModel) {
        player?.pause()
        player = nil
        let recorder = recorder
        let holding = holding
        self.recorder = nil
        self.holding = false
        Task.detached {
            recorder?.stop()
            if holding { _ = try? await model.run { $0.endStream() } }
        }
    }

    /// A twentieth of the free space, 64 to 256 MB, as on Android TV.
    private static func recorderMegabytes(_ folder: URL) -> UInt32 {
        let free = (try? folder.resourceValues(forKeys: [.volumeAvailableCapacityKey]))?.volumeAvailableCapacity ?? 0
        return UInt32(min(max(free / (1024 * 1024) / 20, 64), 256))
    }
}
