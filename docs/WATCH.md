# Watch: OpenIPTV in a browser

The IPTV-Sync Hub has a player of its own, called Watch, at `/watch/` on its admin port: `http://your-hub:8080/watch/` in Docker.

**Watch is off unless turned on.** In the compose file's `environment`, set `OPENIPTV_WATCH=true` (or pass `-e OPENIPTV_WATCH=true` to `docker run`), then start the hub again. Leaving it out, or any other value, keeps it off: `/watch/` then says so, and the admin page shows no Watch button. In the desktop app, tick Watch in Settings, Sync, Hub Settings (0.1.56). It works in any modern browser, on a computer, tablet, or phone, and installs on a phone's home screen like an app (a PWA). There is nothing else to install or run.

Sign in with the hub's admin login, or with a profile's name and password while profiles are on. The admin sees every playlist on the hub; a profile sees the playlists shared with it, as its devices do. The admin page and each profile's page have a **Watch** button at the top.

## What it does

Its screens follow the TV and phone apps': the same Home (LiveTV, Movies, Series, then Playlists, Catch Up, and Favourites, with the playlist, version, and clock along the bottom), the same top bars, columns, details pages, and colours. Under 700 pixels wide it switches to the phone app's screens.

- Live TV, Movies, and Series from the hub's playlists, in the hub's category order, without the categories it hides. Each section starts with Favourites and Recently Viewed, and has a Search Category box.
- Search: Home's Search box lists the sections holding the text, with counts, and opens one on an All row of matches. Live TV's top bar searches the whole section too. As on a TV, a panel's first search downloads its whole lists once.
- Live TV previews a channel beside the list (above it on a phone), with numbered channels and the guide under the preview, the programme on now highlighted. It opens full screen without restarting. Full screen has previous and next channel buttons; Page Up and Page Down work too.
- Favourites, Recently Viewed, and resuming: a profile's are the same ones its TVs and phones use, kept on the hub, so a favourite added in Watch shows on the TV at its next check, and a film stopped on the TV resumes in Watch. The admin's are Watch's own. Movie and series pages offer Resume and Start Over, mark Continue Watching, open a series on the next episode to watch, and show which episodes are watched. Catch Up lists what to carry on watching. Home's Favourites opens one page with each section's favourites under its own heading (0.1.54).
- A category's first channel previews by itself once the viewer stays on the category for 2.5 seconds, as on a TV.
- Live MPEG-TS channels can be paused and rewound up to 30 minutes, because the hub records them as they play.
- Movies and series have their posters or rows, a sort order (Latest, Popular, A-Z, Z-A), and a Find box. A movie's page has its plot and cast from the panel; a series page lists each season's episodes, and an episode's own plot shows while it is pointed at.
- Parental Control: locked categories and titles show a padlock and ask for the hub's PIN, once per login. A profile set to hide locked content does not see it at all.
- Connections: an Xtream account's connection limit counts Watch viewers like any device. When it is full, Watch says who is using it, and Change Playlist shows who uses each playlist in a red pill, as the apps do. A profile that starts watching on another device takes its own connection, and Watch stops and says so. The playlist open is listed first, and one with no connection left for this login cannot be chosen (0.1.51).
- At every sign-in Watch warns that browsers cannot play every stream, until "I understand, don't show again." is ticked, which that browser keeps for that login (0.1.51, #63).
- Movie and series pages have the apps' round buttons (0.1.52, #66): Play or Resume, Restart beside it part way, the Season drop-down, and Favourite. The word slides out on the button the keyboard or the pointer is on, and stays out until the pointer reaches another button or leaves the row (0.1.53). A part-watched episode's tile asks Resume from, Restart from Beginning, or Mark as Watched.

Not yet: TV archives (catch-up of past programmes), reordering favourites, marking episodes watched by hand, switching profile without signing out, and subtitles beyond what the browser's own controls offer. Settings stay on the hub's admin page.

## Installing on an iPhone or iPad

1. Open `https://your-hub-address/watch/` in Safari.
2. Sign in.
3. Tap **Share**, then **Add to Home Screen**.

It then opens full screen from its own icon. An installed app keeps its own login, apart from Safari's, so sign in once more inside it. On Android, Chrome offers **Install app** or **Add to Home screen** from its menu.

### HTTPS

Over plain `http://`, Watch plays in the browser, and an iPhone can still add it to the home screen. Some parts of a PWA need HTTPS, though: the offline start screen, and Android's install prompt. HTTPS also keeps the login private on the way. To use Watch away from home, put the hub behind a reverse proxy with HTTPS (see [DOCKER.md](DOCKER.md)), and keep the sync port, 47810, off the internet. Watch's addresses are relative, so it works under any path the proxy gives it.

## What plays

The browser decides what it can play. Watch sends it:

| Stream | How it reaches the browser |
| --- | --- |
| Live MPEG-TS (the usual Xtream live format) | The hub records it and serves HLS, played through hls.js wherever it runs, iPhones from iOS 17.1 included (through ManagedMediaSource). Only older iPhones use their own player, given a playlist without the recorder's `HOLD-BACK`, which Apple requires to be at least three target durations. |
| HLS (`.m3u8`) | Passed on, with each playlist rewritten so its pieces come through the hub. |
| MP4 and other files | Passed on as they come, with seeking. |

Browsers play H.264 or H.265 (on most Apple devices) with AAC or MP3. They do not play MKV or AVI, which many panel films use, nor AC-3, E-AC-3, or DTS sound in most browsers. A title in one of those shows a message; the TV app plays them.

## How it works

Core runs on the hub, as it does on a TV, so playlists, guides, locks, and connection counts follow the same rules everywhere. The page asks the hub for lists and gets titles, posters, and guide entries, never a playlist's login, panel address, or stream address.

Streams come through the hub too, because a browser refuses a panel's plain-HTTP address on an HTTPS page and cannot read another site's answer that does not allow it, which panels never do. Each playing stream has a random address that ends when playing stops; posters' addresses are signed by the hub. Neither needs the login cookie, which an iPhone's video player does not always send.

- `crates/openiptv-sync-hub/src/watch.rs`: the API under `/api/watch/`, the files under `/watch/`, and the relay.
- `crates/openiptv-sync-hub/www/watch/`: the page (`watch.js`, `watch.css`), its manifest and service worker, and the icons.
- Every title the page lists carries a reference the hub signs: the title's saved form (`SavedItem`, which holds no stream address), so search results, favourites, and history all play the same way, and the page cannot name a title it was not given, as one in a locked category.
- A profile's favourites and history are its `ProfileDoc` on the hub. Watch reads and changes one playlist of it as a device's settings (`profiles::as_settings` and `from_settings` in core), so the apps' own rules decide what counts as watched or resumable, and changes carry the stamps devices merge by. The admin's are in the data folder's `watch-admin.json`.
- The page says it is still playing every 10 seconds, with where it has got to; the hub keeps that place every minute and when playing stops. A stream not heard from for 45 seconds ends, which frees its connection when a tab closes or a phone puts the app away. Coming back starts it again, and a film carries on from where it was.
- Recordings live in the data folder's `watch` folder, up to 256 MB and 30 minutes per viewer, and are emptied when the hub starts.
- Logins last seven days and end when the hub restarts.
- The icons come from `cargo test -p openiptv-desktop export_web_app_icons -- --ignored`.

Why it is not WebAssembly: the first browser player (commit `4d1abf0`) compiled core to WebAssembly in a Web Worker. It still needed a server to reach panels and pass streams on, for the reasons above, and core had to carry a second HTTP layer and a fake file system for it. The hub is now that server, so core runs there natively and the page stays small, which suits a phone.

## Testing

Run a scratch hub (`OPENIPTV_DATA`, `OPENIPTV_HUB_PORT`, `OPENIPTV_SYNC_PORT`, and `OPENIPTV_ADMIN_PASSWORD`), add playlists through `/api/own/playlist/save`, and drive `/watch/` in headless Edge through the DevTools protocol, with `Emulation.setDeviceMetricsOverride` for a phone. The mock panel's looped live segments stop Chromium's decoder after a second and a half, as on the desktop. A continuous live TS stream does not, so test live channels against one, such as a public HLS channel's pieces relayed as a single stream.

The TV Guide (0.1.55, #72, `guideView`) is a button atop Live TV's channels, and beside the category button on a phone, where it replaces the guide list under the preview. It lists the category's channels with two hours across (one on a phone) from the current half hour, since Watch has no archives, up to a day ahead. Rows ask `guide` with `from` and `until` as they come into view. A channel or what is on now goes back to Live TV and previews it.
