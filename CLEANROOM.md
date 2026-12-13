# Clean-room notes

OpenIPTV Player is an **independent implementation**. It is not a port of
any commercial IPTV app's source, assets, or cloud services.

## What was observed (shipped install, not executed)

A commercial IPTV app, installed from the Windows Store.

REA `inspect_desktop_application` parent evidence:
`ev_0248b0c860f8ffe50b35e9cc6da4ec06d63023f17f45ab2fde040d68254d7a42`

Facts taken from filenames, `AppxManifest.xml`, and Flutter asset names:

- Host is a **Flutter Windows** app (`flutter_windows.dll`, `data/app.so`, `data/flutter_assets`).
- Playback is delegated to **libmpv** (`libmpv-2.dll`, media_kit plugins).
- UI surface names implied by original (unused) artwork filenames: Live TV, Movies, Series, playlists, favorites, catch-up, search, settings, subtitles, audio tracks, PiP, sleep timer, parental lock.
- A vendor HTTPS API host and a third-party metadata key were present in a bundled env file. **Neither is used here.**

Ghidra 12.1.4 opened the app's executable (SHA-256 `5da46a70aa84f6c27c9dee4b6c54d5115d35af31ff47292944a415b2651d17b5`, 121,856 bytes). Overview `ev_91102c2949ae0a2af69341aa84062f691156291a10861a232f5f78ca426c0fe9`: image base `0x140000000`, 520 procedures, 328 defined strings. Sampled strings are the Flutter runner (`FlutterDesktopEngineCreate`, `\flutter_assets`). `Hide` and `player_api` had no defined-string hits in that executable. The screens live in `data/app.so` (10,486,704 bytes). `inspect_dart_aot` rejected that file because it is not an APK, and this Windows Ghidra build does not load the ELF snapshot. Dart was not decompiled into this tree.

## What this project implements instead

- Public **Xtream Codes `player_api.php`** and **M3U/M3U Plus** playlist formats.
- Original Rust UI (egui) with a dark 10-foot-friendly layout.
- User-supplied credentials only. Settings are JSON under the OS config directory; passwords, M3U URLs, the parental PIN, and any TMDB key go to the OS credential store, and stay in the JSON only where no store is available.
- No Google Pay, no store login, no vendor branding, no copied images/fonts.

## Open-source reference

Before the first commit, the video player in the open-source IPTVnator project (MIT, github.com/4gray/iptvnator) was reviewed. The desktop player uses the same libraries, ArtPlayer, hls.js, and mpegts.js, each from its own release and under its own licence.

No IPTVnator name or artwork is used. A line-by-line comparison of the desktop player and stream proxy with its playback libraries, against its checkout of 2026-11-01, found only 7 matching lines, all generic CSS such as `display: none !important`. That compares text only, so it would not show logic rewritten in another language.

On 2026-12-12 the source of Wholphin (github.com/damontecres/Wholphin, GPL-2.0, commit `3a51d22`), a Jellyfin client for Android TV, was read to plan the interface rework and the Jellyfin media player (`docs/plans/`). It is a reference for patterns only. Being GPL, none of its code, strings, icons, or images may be copied here, nor its device profile, which it adapted from Jellyfin's official Android TV app (also GPL-2.0). The Jellyfin client is to be written from Jellyfin's published API description.

## Legal boundary

You may only use this player with services you are licensed to access.
OpenIPTV does not provide streams and does not bypass DRM.
