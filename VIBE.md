# Vibe coding brief for Claude (or any coding agent)

Use this if you continue OpenIPTV Player in another session. Do **not** copy
code, images, fonts, or API keys from any commercial IPTV app.

## Product

**OpenIPTV Player** — MIT OR Apache-2.0 IPTV front-end. Users bring Xtream
Codes or M3U playlists. No paywall, no feature flags, no store account.

Repo root: this workspace (`crates/openiptv-core`, `crates/openiptv-desktop`, `crates/openiptv-mobile`).

## Already done

- Xtream authenticate + live/VOD/series lists and media URL construction
- M3U Plus parser with tests
- Desktop UI (egui): Live/Movies/Series, category rail, search, favorites, series seasons and episodes
- Embedded playback in a system webview through a local proxy: hls.js and mpegts.js
- Program guide: XMLTV (viewer's URL or `url-tvg`) and Xtream `get_simple_data_table`
- Catch-up: resume, plus channel archives from Xtream `tv_archive` and the M3U `catchup` attributes
- Parental lock: PIN (hashed) on categories and single items, per playlist
- Local settings, with secrets in the OS credential store

## Do next (in order)

1. **Sync Hub** (`crates/openiptv-sync-hub`): holds playlists and settings for clients, edited on its admin page, in Docker or inside the desktop app. See `docs/SYNC_HUB.md`. There is no browser player.
2. **Android + Android TV**: keep `openiptv-core` as a `cdylib`/`uniffi` or Dioxus mobile app. TV needs D-pad focus, 10-foot type, overscan margins. Leanback-style rows, not a phone grid.
3. **iOS**: same core; playback via AVPlayer; no sideloading of Store binaries.
4. **macOS/Linux** desktop: same `openiptv-desktop` crate; test `cargo run -p openiptv-desktop`.

## UI language (original, not a skin of the commercial app)

- Background `#090E1C`, panels `#101A30`, cards `#162440`, accent `#38D6BA`
- Large hit targets, left category rail, poster/title grid, top catalog tabs
- Copy: “Bring your own playlist.” Never use another product's names or logos.

## Hard no

- Do not call any vendor API or licensing service
- Do not paste bundled TMDB or payment keys
- Do not decompile `app.so` into widgets and re-type them
- Do not implement piracy helpers (MAC portal brute force, cracked panels, etc.)

## Driving the app from an agent

`cargo run -p openiptv-desktop --features dev-mcp` starts the app with an MCP server at `http://127.0.0.1:8765/mcp` (`.mcp.json` registers it; set `OPENIPTV_MCP_PORT` to move it). It can read state, take screenshots, click, type, and inspect the player. Such a build uses its own settings folder and credential namespace (`openiptv-player-dev`). Never ship this feature.

## Architecture rule

All playlist/network logic stays in `openiptv-core`. Platform shells only render and play.
