# iPhone, iPad, and Apple TV

One SwiftUI app in `apple/`, with an iOS target (iPhone and iPad) and a tvOS target built from the same sources. As on Android, every playlist, guide, sync, and lock rule stays in `openiptv-core`, reached through `openiptv-mobile`'s UniFFI bindings, here generated as Swift. The Mac desktop is a separate, later job: the egui desktop built for macOS, not this app.

## Status

Started on 13 November 2026 without a Mac, so **nothing here has been built or run yet**. What was checked on Windows:

- The Swift bindings generate from `openiptv-mobile` (about 7,000 lines, the same interface Android uses).
- Core and the bindings have no Android-only code. `InstallTarget` knows iOS and Apple TV.
- `cargo check --target aarch64-apple-ios` gets as far as `ring`'s C code, which needs Apple's compiler (`xcrun`), so the Rust build itself waits for a Mac.

What exists: `apple/build-rust.sh` (the Rust library as an XCFramework, the bindings, the version), `apple/project.yml` (the Xcode project, through XcodeGen), and a plain starter app in `apple/Sources`: the store with its secrets in the Keychain, Home, Live TV and Movies categories and titles, and a player. It is there to prove the pieces on a device, not as the real screens.

## What is needed

- **A Mac** with Apple silicon (a base Mac mini is plenty) and Xcode from the App Store. Apple's tools run nowhere else. A rented cloud Mac also works.
- **Rust** with the iOS targets, and nightly for tvOS, which is a tier 3 target with no standard library shipped:

  ```bash
  rustup target add aarch64-apple-ios aarch64-apple-ios-sim
  rustup toolchain install nightly --component rust-src
  brew install xcodegen
  ```

- **An Apple ID.** A free one runs the app on your own iPhone, iPad, or Apple TV from Xcode, but the install stops working after 7 days and needs reinstalling, and at most 3 apps at a time. The paid Developer Program ($99 a year) gives year-long installs, TestFlight for other people, and the App Store.

## Building

```bash
apple/build-rust.sh            # TVOS=0 for iPhone and iPad only; PROFILE=debug for a quicker build
open apple/OpenIPTV.xcodeproj
```

In Xcode, pick your team under each target's **Signing & Capabilities**, choose a simulator or a connected device, and run. An Apple TV pairs with Xcode over the network: on the TV, **Settings**, **Remotes and Devices**, **Remote App and Devices**, then Xcode's **Window**, **Devices and Simulators**.

`apple/Generated`, `apple/Frameworks`, and the `.xcodeproj` are made by the script and not committed.

## Decisions and open questions

- **Settings on Apple TV.** tvOS gives apps no lasting storage: only Caches is writable, and the system may empty it when space runs low. The starter keeps `settings.json` there. Secrets survive in the Keychain, and a paired TV gets its playlists back from the Sync Hub at the next check. What still needs a design is everything else a TV keeps on its own (favourites and history without profiles, its pairing keys). A likely answer is to mirror `settings.json` into `UserDefaults`, which lasts but is limited to about 500 KB on tvOS, and check the size against a real Xtream account's history.
- **Playback.** AVPlayer plays HLS (with MPEG-TS or fMP4 pieces) and MP4/MOV, with H.264, HEVC, AAC, MP3, AC-3, and E-AC-3, Dolby being built in on Apple. It does not play:
  - A raw MPEG-TS stream over HTTP, which is how Xtream live channels come by default. The starter sends those through core's recorder (`TimeshiftSession`), which already serves a live channel as local HLS for pausing on Android, so pause and rewind come with it.
  - MKV, AVI, DTS, or MPEG-2 video. Many panel movies are MKV, so a second engine will be needed. The likely choice is VLCKit (LGPL 2.1, used by VLC on the App Store), used only for what AVPlayer refuses. Because this app's own source is open, LGPL's relinking terms are met. Decide when movies are tested.
- **Plain HTTP.** Panels and M3U lists are usually HTTP, so App Transport Security is turned off (`NSAllowsArbitraryLoads`). App Review asks why; the answer is that users bring their own servers.
- **Finding the Sync Hub.** `NWBrowser` for `_openiptv._tcp`, which needs the Local Network prompt (`NSLocalNetworkUsageDescription` and `NSBonjourServices`, already in `project.yml`). Pairing with the eight-digit token works on a TV remote as on Android TV, and phones sign in as on Android phones.
- **App updates.** Apple devices cannot install an app the way the hub serves Android's APK. Updates come through TestFlight or the App Store, and without the paid program, by reinstalling from Xcode. Settings can still say a newer release exists, as the desktop does.
- **Backups.** The TV can use the same `BackupShare` web page as Android TV. iPhone and iPad can use the system's Files picker.
- **App Store.** Apple approves IPTV players that bring no content of their own. The Demo playlist's channels need checking against that before submitting.

## Order of work

1. On a Mac: run `build-rust.sh`. tvOS first: `ring` must build for `aarch64-apple-tvos`, which is the first thing likely to need work.
2. Run the starter on the iPhone and Apple TV simulators, then on real devices: a playlist loads, a secret survives a relaunch, a live MPEG-TS channel and an MP4 movie play.
3. Settings storage on tvOS, as above.
4. The real screens, following Android's layouts and `Theme.kt`: Home, Live TV with the preview, Movies and Series, details, search, Catch Up, Settings, Playlists, the PIN, profiles, and the guide. tvOS moves focus by itself (the focus engine), so much of Android TV's focus code has no counterpart; phones follow `PhoneBrowse.kt` and the other phone screens.
5. The player's own features: channel changing, pause and rewind controls, subtitles, resume, Up next.
6. Sync: discovery, pairing, sign-in, connections, profiles.
7. A second engine for MKV and the rest.
8. Icons from `assets/home_icons` (iOS needs a 1024-pixel PNG; tvOS a layered icon and a top shelf image), packaging, and the release page.
