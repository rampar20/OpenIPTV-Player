# OpenMediaTV: Jellyfin media player plan

Status: planned, 2026-12-12. Nothing built yet.

OpenMediaTV is a second mode in the same app, for playing a home Jellyfin server's films, series, and other videos. At every launch the viewer chooses **IPTV Player** (OpenIPTV) or **Media Player** (OpenMediaTV). Its screens closely follow Wholphin's layout in every section (github.com/damontecres/Wholphin), and its Home uses the same parts as OpenIPTV's new Home ([OpenIPTV.md](OpenIPTV.md)).

## Going back to 0.2.4 (the user's rule, 2026-12-12)

If this work turns out buggy or sloppy, the user must be able to pick up from OpenIPTV 0.2.4 and carry on from there.

- **The safe point is OpenIPTV 0.2.4.**
  - Gitea has the tag `v0.2.4-alpha` (commit `d7a463e`) and the branch `stable-0.2` starting there.
  - GitHub has the same tag on the public copy.
- **New work goes on the branch `next`, never straight on `main`.** This covers the new Home and OpenMediaTV.
  - `main` stays on 0.2.x and takes only fixes, released as 0.2.5 and up the usual way.
- **`next` merges into `main` only when the user approves.** That happens after a phase's screenshots and runs on real devices. Its first release is then 0.3.0.
- **Until then, builds from `next` go straight to test devices.** They are installed as an APK or installer, never published as releases, because a Sync Hub offers its newest release to every TV.
- **Going back:**
  - If the work is dropped before merging, `next` is simply left.
  - If it is merged and then regretted, work continues from `stable-0.2`. The next release gets a number above anything published, since Android refuses a lower `versionCode` and a published tag is never reused.
  - On GitHub, going back is a new commit of the older tree, never a force push.
- **Saved data stays readable by 0.2.4.** New settings and `hub.json` fields are optional additions, and nothing is renamed or removed. So a device or hub that goes back keeps its playlists, pairing, profiles, favourites, and progress.

## Decisions made (the user, 2026-12-12)

1. **The choice is asked at every launch.** There is no "remember my choice". Each mode's rail also has "Switch to …".
2. **Jellyfin users are kept separate** from Sync Hub profiles.
3. **The Sync Hub is for OpenIPTV only, and Jellyfin for OpenMediaTV only.** Nothing about Jellyfin goes through the hub's sync: no servers, users, tokens, favourites, or progress. Jellyfin keeps its own favourites and progress, shared with its other apps.
4. **One app, two modes,** with one launcher icon and name.
5. **Device backups never carry Jellyfin sign-ins.** A restored device signs in again.
6. **Every section follows Wholphin's layout:** Home, libraries, details, search, the player, and Settings.
7. **Watch's Media Player is off unless turned on** in the Docker hub's `.env` settings.
8. **Platform order:** Android TV, then the desktop, then Android phones, then Watch.

## Rules for this work

- **Wholphin (GPL v2) and Jellyfin's official Android TV app (GPL v2) are references only.**
  - Copy no code, strings, icons, images, or layouts traced from their files. "Closely follow Wholphin's layout" means the same arrangement on screen, drawn by our own code in our own style.
  - Write our own device profile. Do not adapt Wholphin's `DeviceProfileUtils.kt` or the official app's version.
  - The Jellyfin Kotlin SDK is LGPL v3 and could be linked, but it helps Android alone, so it is not used.
- **The Jellyfin client goes in Rust core** (`crates/openiptv-core/src/jellyfin/`), so every platform shares it, as playlists do. Screens and the OS stay in the apps.
- Build against Jellyfin's published OpenAPI description (api.jellyfin.org) and a real server.
- Support Jellyfin 10.10 and later, as Wholphin does. The user's servers run 12.3 and 12.4 (2026-12-12), so build against those first. Each publishes its own API description at `/api-docs/openapi.json`, and that is the reference, as paths can differ between versions. Read the version from `/System/Info/Public` and refuse older servers with a clear message.
- **Tokens are secrets.**
  - They go to the `SecretStore` (the keystore on Android, the OS store on the desktop), never into `settings.json` while a store exists.
  - They are never logged, never in a backup, and never in a stream address that leaves the device.

## The launch

1. **The splash shows as now.** OpenIPTV's playlist starts loading behind it as it does today, so choosing IPTV costs no extra wait. If the viewer chooses Media Player, the load is dropped.
2. **The chooser.** Two large cards, IPTV Player and Media Player, each with its own mark, with focus on the one used last.
   - It is only an order: both are always offered.
   - Back here asks to quit, as Back on Home does now.
3. **After IPTV Player:** everything continues as today, including the Sync Hub's profile list.
4. **After Media Player, the server.**
   - With no server saved, the server screen opens. It lists servers found on the network and has Add Server.
   - With one or more saved, the last one used is chosen, and its user list opens.
5. **The user list, as Wholphin shows it.**
   - The users this device has signed in before come first, then the server's public users (`GET /Users/Public`), each with its picture. A user signed in before opens at once with its saved token.
   - A new user asks for a password, or offers **Quick Connect**: a six-character code the viewer approves from Jellyfin on a phone, so nothing is typed with the remote.
   - "Other User" covers users hidden from the login screen.
6. **OpenMediaTV's Home.**

Leaving works as on a TV now (`Leaving.kt`): the next launch starts new and asks again.

## Core: `jellyfin/`

| Part | What | Jellyfin API |
| --- | --- | --- |
| `client` | Requests with the `Authorization: MediaBrowser Client=…, Device=…, DeviceId=…, Version=…, Token=…` header; errors without addresses or tokens | — |
| `discover` | Finds servers on the network: a UDP broadcast of `who is JellyfinServer?` to port 7359, answered with address, id, and name. In `openiptv-lan`, beside mDNS | UDP 7359 |
| `server` | Checks an address and reads its name, id, and version | `GET /System/Info/Public` |
| `users` | Public users and their pictures, signing in, Quick Connect, and signing out | `GET /Users/Public`, `POST /Users/AuthenticateByName`, `/QuickConnect/Enabled`, `/QuickConnect/Initiate`, `/QuickConnect/Connect`, `POST /Users/AuthenticateWithQuickConnect`, `POST /Sessions/Logout` |
| `library` | Libraries, items with paging, sorting, and filters, series' seasons and episodes, search, genres, people | `/UserViews`, `/Items`, `/Shows/{id}/Seasons`, `/Shows/{id}/Episodes`, `/Genres`, `/Persons` |
| `rows` | Home's rows, in the same shape as OpenIPTV's `home_rows` | `/UserItems/Resume`, `/Shows/NextUp`, `/Items/Latest` |
| `details` | One item in full, with cast, chapters, and similar items | `/Items/{id}`, `/Items/{id}/Similar` |
| `images` | Sized image addresses for primary, backdrop, logo, and thumb, with their tags so caches work | `/Items/{id}/Images/{type}` |
| `state` | Favourite and watched | `/UserFavoriteItems/{id}`, `/UserPlayedItems/{id}` |
| `playback` | Asks how to play, with this device's profile; builds the stream address; lists audio and subtitle tracks | `POST /Items/{id}/PlaybackInfo`, `/Videos/{id}/stream`, the `TranscodingUrl` it returns, `/Videos/{id}/{source}/Subtitles/{index}/Stream.vtt` |
| `profile` | Our own device profile per platform: what containers, codecs, and subtitle formats this device plays | — |
| `report` | Start, progress every 10 seconds, and stop, so resume and watched follow the viewer to Jellyfin's other apps | `POST /Sessions/Playing`, `/Sessions/Playing/Progress`, `/Sessions/Playing/Stopped` |

**Saved state.**
- A new `media` part of the settings holds servers (id, name, address) and the users this device signed in (id, name, server). Tokens go in the secret store under new `secret_slots` entries.
- It is not part of `SyncPayload`, so it never syncs.
- The device backup (`backup.rs`) carries servers and user names, never tokens, so a restored device lists its servers and users and asks each to sign in again.

**Tests.** Core tests answer for Jellyfin through a local mock server, as `TmdbBus` tests do for TMDB. A real server is used for checks by hand.

## Screens, following Wholphin's layout

- **Rail:**
  - the Jellyfin user's picture, which opens Switch User
  - Search
  - Home
  - one item per library the server lists (Movies, Shows, and the user's own)
  - Favourites
  - Settings, at the bottom
  - **Switch to IPTV Player**
  - Switch Server, in the open rail's foot
- **Home:** the shared header and rows: Continue Watching, Next Up, then Latest for each library.
- **A library:**
  - the header for the focused item
  - tabs where the library has them: for films Library, Collections, and Genres; for shows Library and Genres
  - the grid with a toolbar: sort, filter (genre, played or unplayed, favourites), and poster or wide layout
- **A film's details:** a large backdrop with the logo or title, quick facts, genres, and plot. Then Play or Resume, Restart, Watched, Favourite, and audio and subtitle choice, then rows of cast, chapters, and More Like This.
- **A series' details:** the same, with the season tabs and a row of episode cards with progress, then cast and More Like This.
- **An episode's details:** its own page, with Play and the next episodes.
- **Search:** one box, with results in rows by type.
- **Player:**
  - `PlayerActivity` on Android, the webview on the desktop, restyled to Wholphin's arrangement: slim controls along the bottom, chapters and the queue reachable from them, and Left and Right seeking with the controls hidden
  - resume, Up Next, Auto Play Next, track choice, and "Still watching" reused from OpenIPTV
- **Settings:** OpenMediaTV's own list.
  - Servers: add, remove, rename
  - Users on this device: sign out, forget
  - Playback: maximum streaming bitrate, prefer direct play, skip back on resume
  - Subtitle style, shared with OpenIPTV
- **Not planned:** music, photos, Live TV from Jellyfin, Seerr, trickplay, the screensaver, and custom home rows. Each can become an issue later.

## Playback, per platform

The server decides, from the device profile, between:

- **direct play:** the file as it is
- **direct stream:** remuxed
- **transcode:** to HLS

A good profile means direct play nearly always on a TV.

- **Android TV and phones:** ExoPlayer with our FFmpeg audio decoder plays most files directly: MKV, MP4, H.264, H.265, AAC, AC-3, E-AC-3, DTS.
  - The profile is built from the device's own `MediaCodecList`, so a Chromecast HD that cannot do 4K asks for a transcode instead of failing.
  - Image subtitles (PGS, VobSub) ask the server to burn them in.
- **Desktop:** the webview plays MP4 with H.264 and AAC, and HLS through hls.js. Its profile says so, and the server transcodes anything else.
  - The stream goes through `stream_proxy.rs`, which adds the token as a header, so it never sits in the page.
- **Watch:** see below.

Jellyfin streams are not Xtream accounts, so the Sync Hub's connection holds do not apply to them.

## Watch's Media Player

Watch is the hub's browser player, and it stays the hub's. With the setting on, it also offers OpenMediaTV, still with no Jellyfin data kept on the hub.

- **Off unless turned on.** It needs a new setting, `OPENIPTV_WATCH_MEDIA`:
  - In both compose files, written `OPENIPTV_WATCH_MEDIA=${OPENIPTV_WATCH_MEDIA:-false}`, so `.env` sets it.
  - Its Jellyfin server is `OPENIPTV_JELLYFIN_URL` in `.env` too, since a browser cannot search the network.
  - A `.env.example` lists both, with `TZ`. `docs/DOCKER.md`'s table lists them.
  - The desktop's own hub gets the same choice in Hub Settings, beside Watch.
- **The two settings are separate.**
  - `OPENIPTV_WATCH` turns on Watch's IPTV Player. `OPENIPTV_WATCH_MEDIA` turns on its Media Player.
  - With both on, `/watch/` opens on the same chooser as the apps. With one, it opens straight into that one.
  - Off, the Media Player's pages and API answer that it is off, and Watch shows no chooser.
- **Signing in follows each mode's own users.**
  - The IPTV Player signs in to the hub as now.
  - The Media Player signs in to Jellyfin with a Jellyfin user, by password or Quick Connect, and never needs a hub login. Only Jellyfin's own users and passwords decide who gets in.
- **The hub relays and keeps nothing.**
  - The browser talks only to the hub, so one reverse-proxied address works away from home, and Jellyfin needs no CORS changes or exposure.
  - The hub passes requests and streams to `OPENIPTV_JELLYFIN_URL` with the browser's Jellyfin token, as it relays panel streams now.
  - It stores no Jellyfin user, token, favourite, or progress. The token lives only in the browser's session, in an `HttpOnly` cookie set by the hub.
- **The device profile** is the browser's: MP4 with H.264 and AAC, and HLS, plus what the browser itself reports it plays.

## Phases

OpenMediaTV starts once OpenIPTV's new Home is done on Android TV ([OpenIPTV.md](OpenIPTV.md), Phase 1), since that builds the shared rail, header, rows, and cards. Each phase ends with real use against a real Jellyfin server on the emulator and at least one real TV, screenshots, and a release to Gitea and GitHub. Sizes are rough, in working days.

**Phase A: core client (about 1 week).**
- `client`, `discover`, `server`, `users` with Quick Connect, `library`, `rows`, `details`, `images`, and `state`, all with mock-server tests.
- The Android bindings for them.

**Phase B: Android TV launch, servers, and users (about 1 week).**
- The chooser at every launch, the server screen with discovery and Add Server, and the user list with password and Quick Connect.
- Saved users open at once. Backups carry servers and names without tokens.

**Phase C: Android TV screens (about 2 weeks).**
- Home, libraries with their tabs and toolbar, film, series, and episode details, search, favourites, and watched, in Wholphin's arrangement.

**Phase D: Android TV playback (1–2 weeks).**
- The device profile from `MediaCodecList`, `PlaybackInfo`, direct play and transcoding, audio and subtitle tracks, burned-in image subtitles, progress reporting, resume, Up Next, and the restyled player.
- Tested on the Shield (most capable), a Chromecast HD (least), and the emulator.

**Phase E: desktop (about 2 weeks).**
- The chooser, servers, users, screens, and playback through the webview and proxy with its own profile.

**Phase F: Android phones (about 1 week).**
- Phone layouts of the same screens.

**Phase G: Watch (about 2 weeks).**
- `OPENIPTV_WATCH_MEDIA` and `OPENIPTV_JELLYFIN_URL`, the chooser, Jellyfin sign-in through the hub, the relay, and the same screens at TV and phone widths.
- Tested in headless Edge and Firefox against a scratch hub and the test Jellyfin server.

## Needed from the user

- **A Jellyfin server to test against.** The user has two on the home network, with thousands of files in many formats (2026-12-12). Their addresses stay out of the repository and the public copy. One has Quick Connect on and one off, so both paths can be tested.
- **A test user made for this work**, not an admin, with its password passed outside chat, the repository, and the public copy.
- **Be gentle with a large library.** Always page (`StartIndex`, `Limit`), ask only the `Fields` a screen needs, and never walk a whole library in tests.
- **A mark for Media Player on the chooser and in its rail.** Until there is one, the chooser shows its words with a generic film icon. The launcher icon stays OpenIPTV's.
