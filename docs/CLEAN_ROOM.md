# Clean-room notes

OpenIPTV Player is written from public IPTV conventions and independently designed UI.

## Observations (not copied implementation)

A locally installed commercial Windows package was inspected with REA as a **Flutter + libmpv** desktop app (Store full-trust package, `flutter_windows.dll`, `data/app.so`, `libmpv-2.dll`). Evidence: `inspect_desktop_application` parent `ev_0248b0c860f8ffe50b35e9cc6da4ec06d63023f17f45ab2fde040d68254d7a42`.

Ghidra 12.1.4 analyzed the package's executable (SHA-256 `5da46a70aa84f6c27c9dee4b6c54d5115d35af31ff47292944a415b2651d17b5`, 121,856 bytes). Overview evidence `ev_91102c2949ae0a2af69341aa84062f691156291a10861a232f5f78ca426c0fe9` reports image base `0x140000000`, 520 procedures, and 328 defined strings. Those strings are the Flutter Windows runner (`FlutterDesktopEngineCreate`, `FLUTTERVIEW`, `\flutter_assets`), not playlist or settings UI. Searches for `Hide` and `player_api` in that defined-string inventory returned no rows. The UI lives in `data/app.so` (10,486,704 bytes). `inspect_dart_aot` only accepts an APK, and Windows Ghidra P0 does not load that ELF snapshot, so Dart was not decompiled.

From **file names and asset names** (not decompiled Dart), the product’s information architecture includes:

- Playlist add/edit (Xtream-style `player_api.php` and M3U `get.php`)
- Home, live channels, movies/VOD, series, catch-up (`timeshift.php`), search, settings
- Playback via media_kit / libmpv (play, pause, seek, fullscreen, PiP, audio track, subtitles, wakelock)
- Settings: parental lock, language, live format/sort, automatic refresh, hide categories, time format, clear history/cache, subtitles
- OpenIPTV adds **reorder** on the same hide dialog. Saved order is local and is not taken from their binary
- Optional vendor billing (Google Pay assets) and a device-key footer — **not implemented here on purpose**

Those facts describe *what a typical IPTV client does*. This repo does not contain that vendor’s source, assets, fonts, `.env`, or payment config.

## Independent implementation

- Original Rust crates, MIT OR Apache-2.0
- Xtream URL layout documented publicly for years (`player_api.php` actions, `/live/`, `/movie/`, `/series/`)
- Standard `#EXTM3U` / `#EXTINF`
- Original dark UI (egui), not their widgets or logos
- No subscription, DRM circumvention, or bundled paid catalogs

## Reconstruct later, still clean-room

If you reverse more of a competitor: keep a **spec of behavior** (screens, fields, HTTP shapes). Write new code from that spec in a separate session. Do not paste decompiled Dart/C++ into this tree.

## Open-source reference

Before the first commit, the video player in the open-source IPTVnator project (MIT, github.com/4gray/iptvnator) was reviewed. The desktop player uses the same libraries, ArtPlayer, hls.js, and mpegts.js, each from its own release and under its own licence.

No IPTVnator name or artwork is used. A line-by-line comparison of the desktop player and stream proxy with its playback libraries, against its checkout of 2026-11-01, found only 7 matching lines, all generic CSS such as `display: none !important`. That compares text only, so it would not show logic rewritten in another language.
