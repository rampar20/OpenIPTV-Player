# Prompt for Claude (or any coding agent)

Copy everything below the line into a new chat **inside the OpenIPTV-Player repo**.

---

You are implementing **OpenIPTV Player**, an original open-source IPTV client in **Rust**. Dual-license MIT OR Apache-2.0. No paywalls, trials, ads, or license keys. Not affiliated with any commercial IPTV brand. Do not copy another app’s source, assets, trademarks, or fonts.

## Product

A multi-platform player for playlists the user is authorized to use:

- Xtream Codes-style portals: `GET {base}/player_api.php?username=&password=&action=...`
  - actions: `get_live_categories`, `get_live_streams`, `get_vod_categories`, `get_vod_streams`, `get_series`, `get_series_categories`, `get_series_info`, `get_vod_info`
  - play: `{base}/live|movie|series/{user}/{pass}/{id}.{ext}`
  - catch-up: `{base}/streaming/timeshift.php?username=&password=&stream=&start=&duration=`
  - M3U dump: `{base}/get.php?username=&password=&type=m3u_plus&output=ts`
  - EPG: `{base}/xmltv.php?username=&password=`
- Generic M3U URL or file (`#EXTM3U` / `#EXTINF` with tvg-* and group-title)
- XMLTV EPG when the user provides a URL
- Local favorites, continue-watching, parental PIN, custom User-Agent
- Playback: mpv/libmpv on desktop, ExoPlayer on Android, AVPlayer on iOS, MSE/HLS on web — never steal another app’s binaries

## UI (similar job-to-be-done, original look)

Dark living-room/media layout:

1. Left nav: Home, Live TV, Movies, Series, Catch-up, Favorites, Playlists, Settings
2. Home: large tiles into those sections + continue watching
3. Content: category sidebar + poster/title grid + search
4. Player: transport, audio/subtitle tracks, fullscreen, PiP where the OS allows
5. Playlists: add Xtream (host, username, password) or M3U URL; edit/delete; no locked “demo you cannot remove” vendor catalog (a clearly labeled open demo is OK)
6. Settings: appearance, player, parental control, user-agent — **no billing**

10-foot focus navigation for Android TV. Phone: bottom nav. Desktop: side nav.

## Code that already exists

Workspace:

- `crates/openiptv-core` — M3U parser, Xtream client, XMLTV guide, catch-up URLs, demo catalog
- `crates/openiptv-desktop` — egui/eframe app with embedded webview playback
- `crates/openiptv-mobile` — catalog stub for the mobile shells

Extend these crates. Do not rewrite from scratch unless a crate is wrong.

## Platform roadmap (in order)

1. Harden desktop
2. `crates/openiptv-web` WASM UI sharing core
3. Android + Android TV
4. iOS

## Constraints

- `cargo test` must stay green
- No Google Pay / IAP
- No MAC/Stalker portal spoofing unless you implement Ministra/Stalker from **public** protocol docs in a clearly named module, with the same “authorized service” warning
- Do not add vendor artwork from `WindowsApps\...\flutter_assets`

Start by: reading `VIBE.md`, then running `cargo test`.
