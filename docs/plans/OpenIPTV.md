# OpenIPTV: new Home plan

Status: planned, 2026-12-12. Nothing built yet.

OpenIPTV's **Home screen** is to be replaced by one laid out like Wholphin's, an open-source Jellyfin client for Android TV (github.com/damontecres/Wholphin). OpenMediaTV's Home, planned in [OpenMediaTV.md](OpenMediaTV.md), uses the same layout and parts, so both modes open on the same kind of screen.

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

1. **Home loses its tiles** and works like Wholphin's: a navigation rail, a header showing the focused item, and rows of cards.
2. **Only Home changes.** Live TV, Movies, and Series stay as they are now. So do their details pages, the player, Settings, Playlists, Sync, and the profile list. OpenMediaTV, unlike this mode, follows Wholphin's layout in every section.
3. **No live preview on Home.** Focusing a channel there opens no stream and takes no connection hold.
4. **One app, two modes.** OpenIPTV and OpenMediaTV share the APK, the desktop app, and the launcher icon.
5. **The Sync Hub is for OpenIPTV only.** Jellyfin is for OpenMediaTV only, and neither reaches into the other.
6. **Platform order:** Android TV, then the desktop, then Android phones, then Watch.

## Rules for this work

- **Wholphin is GPL v2, and OpenIPTV is MIT or Apache-2.0.** Copy nothing from it: no code, strings, icons, images, or layouts traced from its files. It is a reference for patterns only, read the way IPTVnator was (see `CLEANROOM.md`). Every part below is written fresh, in this project's own style.
- **Never hammer a panel to decorate Home.** The header must not call `get_vod_info` for each title the focus passes over. It uses, in that order:
  - what the list already holds (name, poster, rating, `added`, genres)
  - the TMDB cache
  - a TMDB lookup with the viewer's key, at most one at a time, after the focus has rested
- Everything Home does now must keep working, in its new place (see "What moves").
- Focus rules carry over: Back on Home and its 0.6-second guard, the quit question, Home focusing the tile of the section last visited (now the rail item), and `RestoreFocus`.

## The new Home

### Navigation rail

A column of icons down the left. When it takes focus it widens over the screen, which dims, and shows its labels. Left from a row's first card opens it.

Its items, top to bottom:

- the open profile's circle, shown only while the Sync Hub's profiles are on
- Search
- Home
- Live TV
- Movies
- Series
- Catch Up, with the yellow star that now sits on Home's Catch Up bar
- Favourites
- Playlists
- Settings, at the bottom
- **Switch to Media Player**, once OpenMediaTV exists

Choosing Live TV, Movies, or Series opens that section exactly as now, with its top bar. Back from a section returns to Home with that section's rail item focused.

### Header

The top part of the screen describes the focused card. It changes once the focus has rested for about half a second.

- **For a title:** the name; a line of quick facts (year, rating, genres, and running time when known); and two lines of plot when already known. Behind it is the TMDB backdrop, else the poster enlarged and blurred, faded into the background from the left and the bottom.
- **For a channel:** its logo on the teal backdrop, its number and name, and what is on now and next from the guide.
- **Top right:** the clock and date in the device's format, moved from Home's footer.

### Rows

Under the header, each row has a heading and a horizontal line of cards. The focused card is larger and ringed. A row's last card is **View All**, which opens the matching section on the matching category. A row that would be empty is left out.

| Row | Cards | Source | View All opens |
| --- | --- | --- | --- |
| Continue Watching | Movies and episodes part watched, with a progress bar | watch history (`in_catchup`) | Catch Up |
| Favourite Channels | Channel logos, with what is on now under them | favourites, guide | Live TV on Favourites |
| Recently Viewed Channels | The same | watch history | Live TV on Recently Viewed |
| Favourite Movies | Posters | favourites | Movies on Favourites |
| Favourite Series | Posters | favourites | Series on Favourites |
| Latest Movies | Posters, newest first | the panel's `added` (an M3U has none, so the row is left out) | Movies, sorted Latest |
| Latest Series | Posters | as above | Series, sorted Latest |

- **Cards** carry the marks the sections already draw: Continue Watching's label or bar, watched, favourite, and locks.
- **Locked titles** follow Parental Control as in the sections. Hidden while a profile hides locked content; otherwise shown, asking for the PIN when opened.
- **Opening a card:**
  - a channel opens Live TV on it, previewing
  - a movie or series opens its details page
  - an episode resumes from where it was left, asking with the usual three choices

A small `home_rows` in core builds the rows from what the open playlist holds. The TV, desktop, phone, and Watch then show the same rows in the same order. OpenMediaTV's Jellyfin rows come from its own core module in the same shape.

### What moves

| Now on Home | Moves to |
| --- | --- |
| The LiveTV, Movies, Series, Catch Up, and other tiles | The rail |
| The search box and its per-section results | The rail's Search, opening a search screen with the same results and the same behaviour (#82's clear button, filtering into sections) |
| The playlist name and expiry (footer left) | The open rail's foot, above the version |
| The version and **Update to …** (footer middle, #73) | The open rail's foot. Update to … also shows as a small badge on the rail's Settings icon while closed |
| The time and date (footer right) | The header's top right |
| Catch Up's yellow star (#34) | Catch Up's rail icon |
| "Add a Playlist" for a new install (#75) | Unchanged, asked over Home |
| "All playlists are in use" and load errors | A line in the header where the title would be |

## Shared parts

Built once per platform, used by both modes' Home screens:

| Part | Android | Desktop | Watch |
| --- | --- | --- | --- |
| NavRail | Compose | egui side panel | HTML and CSS |
| Header | Compose | egui | HTML and CSS |
| CardRow | `LazyRow` with View All | egui `ScrollArea` | CSS row |
| MediaCard | Poster, wide, and channel cards with progress and marks | | |
| Theme tokens for these parts | `Theme.kt` | `theme.rs` | CSS variables |

OpenMediaTV builds its own Wholphin-style library, details, and player screens on top of these. OpenIPTV's sections do not change.

## Phases

Each phase ends with the app run on the TV emulator and at least one real TV, screenshots for the user, and a release to Gitea and GitHub. Sizes are rough, in working days.

**Phase 0: Prototype and approval (Android TV, 3–4 days).**
- The rail, header, rows, and cards with mock data in a debug-only screen.
- Screenshots to the user before the real Home changes.

**Phase 1: Android TV Home (about 1 week).**
- `home_rows` in core.
- The new Home replacing the tiles, with everything in "What moves".
- Focus, Back, and quitting checked on the emulator, the Shield, and a Chromecast HD (the slowest).

**Phase 2: Desktop Home (about 1 week).**
- The same Home in egui.
- `nav.rs` learns the rail and the rows: Left into the rail, Up and Down between rows, and rings on cards.
- Tested with real OS keys (SendKeys).

**Phase 3: Android phone Home (3–4 days).**
- The rail becomes the burger menu's drawer.
- A shorter header, with smaller cards in the rows.
- Tablets take the TV layout with touch, as now.

**Phase 4: Watch Home (about 1 week).**
- The same Home on the hub's page, at TV and phone widths, in headless Edge and Firefox.

OpenMediaTV's work starts after Phase 1 here, since by then the shared parts exist on Android TV (see its plan).
