<img width="1200" height="512" alt="OpenIPTV_logo" width="49%" src="https://github.com/user-attachments/assets/a8603176-98ed-4958-8351-5e0c21652137" />

# OpenIPTV Player - Simple, full featured, IPTV Player

**Free Now, Free Forever!**

An open-source vibe coded IPTV player for Android TV, Android mobile and tablet, Windows and Linux desktops and Web, with iOS and MacOS coming soon. OpenIPTV Player does not provide any online playlists or online streams. You need to add a playlist that you are permitted to use. This can be an Xtream-style account, an M3U url, or for desktop and sync-hub, you can upload an M3U file. 

There is **no paywall, trial, or license key** required, and there is **zero telemetry** anywhere. The sync-hub does look to the github repository for new releases. You can disable the release check in the sync-hub settings or in the docker compose settings if you prefer to check for new releases manually. The player only checks the sync-hub for a new release.

If you enable the sync-hub on the desktop or in a docker container, you can add playlists through the web browser, and they will be shared automatically with designated users on sync-hub registered players. No more sharing your playlist account details with any third party online service, everything is kept on your local network. Also, with the Watch player enabled in the sync-hub, you can also watch your playlists via a web browser from anywhere, (a domain name and reverse proxy is highly recommended).

This is an independent clean-room implementation, and not affiliated with any commercial IPTV app or service.

Some of the features include:

* LiveTV, Movies and Series sections
* Advanced settings section
* Favourites and Catch Up available
* Local playlists can be used even when the player is registered with a sync-hub
* Self hosted Sync Hub via Docker or on a desktop installed player (current desktop players are Windows and Linux only)
* Sync Hub: distributes user designated playlists across registered players - sync-hub automatically ensures playlists are not being used on multiple players that exceed the playlist connection limits
* Sync Hub: when profiles are enabled, a profile screen is displayed on all connected players except mobile - can be hidden/unhidden in settings and use will use the profile that hid the profile screen
* Sync Hub: roaming profiles, a user's favourites, recently watched and video watch statuses are saved to the Sync Hub and then sync'd to any connected sync-hub player when a user logs in
* Sync Hub: Order and/or hide categories of a playlist, make category selection much easier.
* Sync Hub: backup and restore data
* Watch (Web player) - when sync hub is enabled on Docker, the "Watch" player is enabled by default. On a desktop player it must manually enabled. Watch is automatically connected to the sync hub when enabled.

**Status: Beta.** The features are settled and tested on several devices, though bugs remain. The version is shown at the bottom of Home and Settings screens. Downloads are located on the [Releases](https://github.com/rampar20/OpenIPTV-Player/releases) page.

## Screenshots

Shown with a publicly available [iptv-org](https://github.com/iptv-org/iptv) list. OpenIPTV comes with no online channels of its own.

**Android TV**

<p>
<img src="docs/screenshots/tv-home.png" width="49%" alt="Home on Android TV">
<img src="docs/screenshots/tv-live.png" width="49%" alt="Live TV with a channel previewing on Android TV">
</p>

**Desktop (Windows and Linux)**

<p>
<img src="docs/screenshots/desktop-home.png" width="49%" alt="Home on the desktop">
<img src="docs/screenshots/desktop-live.png" width="49%" alt="Live TV with a channel previewing on the desktop">
</p>

**Mobile**

<p>
<img src="docs/screenshots/phone-home.png" width="24%" alt="Home on a phone">
<img src="docs/screenshots/phone-live.png" width="24%" alt="Live TV on a phone">
<img src="docs/screenshots/watch-phone.png" width="24%" alt="Watch, the browser player, on a phone">
<img src="docs/screenshots/hub-admin-phone.png" width="24%" alt="The Sync Hub's admin page on a phone">
</p>

**Sync Hub**

The admin page, the same whether the hub runs in Docker or inside the desktop app, and Watch, its player for browsers:

<p>
<img src="docs/screenshots/hub-admin.png" width="49%" alt="The Sync Hub's admin page">
<img src="docs/screenshots/watch-home.png" width="49%" alt="Watch, the Sync Hub's browser player">
</p>

The desktop app running the hub (Settings, Sync):

<p>
<img src="docs/screenshots/desktop-hub.png" width="60%" alt="The desktop app's Sync window running a Sync Hub">
</p>

## Platforms

| Platform | State | Video |
| --- | --- | --- |
| Android TV | Works. Tested on a Chromecast with Google TV HD (Android 14), a Xiaomi Mi Box 4 (Android 9), an NVIDIA Shield TV (Android 11), and the Android 16 TV emulator | ExoPlayer, with FFmpeg for audio the device lacks |
| Windows | Works | WebView2 |
| Linux | Works. Tested on Linux Mint 22.3 under X11 and Wayland | WebKitGTK, which decodes through GStreamer |
| macOS | Shares the desktop code, but has not been tested | System webview |
| Android phones and tablets | Works, from the same APK. Tested on a Pixel 8 Pro and a OnePlus 6T | ExoPlayer |
| Any browser, and iPhone as a home-screen app | Watch, served by the IPTV-Sync Hub at `/watch/`. See [docs/WATCH.md](docs/WATCH.md) | The browser's own, with hls.js |
| iPhone, iPad, Apple TV apps | Started, not yet built. See [docs/APPLE.md](docs/APPLE.md) | AVPlayer |

## Features

On every platform:

- **Xtream Codes-style** accounts (`player_api.php`) and **M3U** links
- Live TV, Movies, Series, Favourites, Search, and Settings
- **Program guide** from an XMLTV link you enter, the link the M3U declares (`url-tvg`), or the Xtream panel
- **Catch-up**: resume movies and episodes, and replay a channel's archive (Xtream `tv_archive`, M3U `catchup`)
- **Parental lock**: put a PIN on categories, channels, movies, and series
- Hide and reorder categories
- **English, French, and Spanish**, chosen in Settings or for every device on the Sync Hub
- A built-in **demo** playlist of public test streams
- Posters, plots, and cast from TMDB. No key ships with the app, so enter your own under Settings. TMDB has not been tested on Android TV yet

On Android TV:

- Made for a remote, with D-pad focus and a 10-foot layout
- HLS, DASH, MPEG-TS, MP4, MKV, and AVI, with H.264, H.265, and MPEG-4 video
- Large accounts open quickly, because each category is fetched as it is needed

On the desktop:

- **Preview**, **Full app** (fills the window), and **Full screen** video
- HLS, MPEG-TS, and MP4 in an embedded player
- Grid and List views of the catalog

### Settings sync

Set up playlists once and send them to your TVs, so nobody has to type a login with a remote. The IPTV-Sync Hub holds them, with an admin page to add playlists and arrange their categories. Run it in Docker on a computer that stays on, or inside the desktop app: Settings, Sync, Sync Hub. The hub also saves a users favourites and Movies and Series status for roaming to other players.

```bash
docker compose up -d
docker logs iptv-sync-hub      # shows a setup token
```

Then open `http://THIS-COMPUTER:8080`, enter the token, choose a login, and add your playlists. TVs and other desktops choose Use Sync Hub and pair, each with an access token from that page. A client's copy is read-only while it follows the hub, except that it can reorder and hide categories for itself. If the hub cannot be reached or its list is removed, the copy stays and can be edited.

The hub also runs without Docker, as one program. [docs/SYNC_HUB.md](docs/SYNC_HUB.md) has the details, including what it stores.

## Packages

`scripts/package.sh` builds what this computer can into `dist/`, named `OpenIPTV-<version>-<stage>-<platform>`:

- On Windows, in Git Bash: the installer, the Android APK (for TVs, phones, and tablets), and the Sync Hub
- On Linux: the `.deb`, AppImage, Flatpak, Android APK, and Sync Hub

`--only apk` builds just those named, and `--publish` adds them to this version's release on the project's Gitea and on GitHub, with `--notes file.md` as its description. The script's header has the details, including signing the APK with your own key.

## Android TV: build

The app is in `android/`, written in Kotlin with Compose for TV. Its Gradle build compiles the Rust library and generates the Kotlin bindings.

You need the Android SDK, NDK `30.0.16248370`, `cargo-ndk`, and these Rust targets:

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android
```

Set `JAVA_HOME` to Android Studio's `jbr`, and set `sdk.dir` in `android/local.properties`. Then build and install on a TV connected through `adb`:

```bash
cd android
./gradlew :app:assembleDebug
adb install -r app/build/outputs/apk/debug/app-debug.apk
```

A debug build is noticeably slower on a TV. `./gradlew :app:assembleRelease` makes a release build, which you sign with your own key. The app needs Android 7.0 or newer.

## Desktop: build

```bash
cargo run -p openiptv-desktop
```

### Linux

```bash
sudo apt install build-essential pkg-config libwebkit2gtk-4.1-dev libdbus-1-dev gstreamer1.0-libav
```

The app always uses X11, so a Wayland session needs XWayland for video. Wayland has not been tested.

To add OpenIPTV to the application menu after a release build, run `crates/openiptv-desktop/packaging/linux/install-shortcut.sh`.

To build `.deb`, `.rpm`, AppImage, and Flatpak packages into `dist/`, run `crates/openiptv-desktop/packaging/linux/build-packages.sh`. Use `--only deb,rpm` to build some of them, and `--no-build` to reuse the last release build. It needs `dpkg-dev` and `fakeroot`, `rpm`, `curl`, and `flatpak-builder`. It skips a format whose tool is missing and says what to install.

Packages built on a distro run on others with the same glibc or newer. H.264 in the `.deb` and `.rpm` comes from the distro's `gstreamer1.0-libav` or `gstreamer1-libav`, and in the Flatpak from its runtime. The AppImage does not bundle that plugin, because distro FFmpeg builds are often GPL and include patented codecs, so it uses the system's copy.

If a firewall is running, allow UDP port 5353 so that this computer can find a Sync Hub on the network.

## Project layout

- `crates/openiptv-core`: everything the apps share, such as playlists, the guide, catch-up, settings, and sync
- `crates/openiptv-desktop`: the desktop app
- `crates/openiptv-mobile`: bindings from the core to the Android app
- `crates/openiptv-sync-hub`: the IPTV-Sync Hub, with its admin page
- `crates/openiptv-lan`: finding a Sync Hub on the local network
- `android/`: the Android TV app

```bash
cargo test --workspace
```

## Legal

- Use only with services and playlists you are authorized to access. OpenIPTV does not provide streams and does not bypass DRM.
- Do not copy another product's code, trademarks, artwork, or fonts into this repo.
- See [docs/CLEAN_ROOM.md](docs/CLEAN_ROOM.md).

Licensed under MIT OR Apache-2.0. The Android app includes FFmpeg 6.0 under the LGPL. See `android/decoder-ffmpeg/NOTICE`.
