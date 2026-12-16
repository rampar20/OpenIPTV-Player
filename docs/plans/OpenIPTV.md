# OpenIPTV: new Home plan

Status, 2026-12-13: Phase 0 (the Android TV prototype) is built on `next` and approved by the user. Phase 1 is next.

On TVs, desktops, and Watch at wide widths, OpenIPTV's **Home screen** gets a second layout, modelled on Wholphin (github.com/damontecres/Wholphin), an open-source Jellyfin client for Android TV. Viewers choose between it and the classic tiles. OpenIPTV stays an IPTV app only.

## Going back to 0.2.4 (the user's rule, 2026-12-12)

If this work turns out buggy or sloppy, the user must be able to pick up from OpenIPTV 0.2.4 and carry on from there.

- **The safe point is OpenIPTV 0.2.4.**
  - Gitea has the tag `v0.2.4-alpha` (commit `d7a463e`) and the branch `stable-0.2` starting there.
  - GitHub has the same tag on the public copy.
- **New work goes on the branch `next`, never straight on `main`.**
  - `main` stays on 0.2.x and takes only fixes, released as 0.2.5 and up the usual way.
- **`next` merges into `main` only when the user approves.** That happens after a phase's screenshots and runs on real devices. Its first release is then 0.3.0.
- **Until then, builds from `next` go straight to test devices.** They are installed as an APK or installer, never published as releases, because a Sync Hub offers its newest release to every TV.
- **Going back:**
  - If the work is dropped before merging, `next` is simply left.
  - If it is merged and then regretted, work continues from `stable-0.2`. The next release gets a number above anything published, since Android refuses a lower `versionCode` and a published tag is never reused.
  - On GitHub, going back is a new commit of the older tree, never a force push.
- **Saved data stays readable by 0.2.4.** New settings and `hub.json` fields are optional additions, and nothing is renamed or removed. So a device or hub that goes back keeps its playlists, pairing, profiles, favourites, and progress. `classic_home` is such an addition, and 0.2.4 ignores it.

## Decisions made

The user, 2026-12-12:

1. **The new Home works like Wholphin's:** a navigation rail, a header showing the focused item, and rows of cards.
2. **Only Home changes.** Live TV, Movies, and Series stay as they are now. So do their details pages, the player, Settings, Playlists, Sync, and the profile list.
3. **No live preview on Home.** Focusing a channel there opens no stream and takes no connection hold.

The user, after seeing the prototype, 2026-12-13:

4. **The rows (#105):**
   - Continue Watching, films and episodes together, left out when empty.
   - Favourite Channels (LiveTV), left out when empty.
   - Three Movies categories and three Series categories, picked at random from each section's first ten and shown in the category list's order, the same until the app closes.
   - A **Customize Home Screen** tile last. Its page reorders the LiveTV, Movies, and Series groups and chooses up to three categories of each, in order, or Pick at Random. Kept per playlist (`Persisted::home_choices`, `HomeChoice`); for the Sync Hub's playlists it travels with the open profile (`PlaylistDoc::home`, newer wins), as favourites do, so a profile's choice reaches its other players. Without profiles it stays on the device.
5. **The header rotates** random movies and series from the rows on Home until the viewer moves, then follows the focused card for 15 seconds before rotating again (#105). Its backdrop is drawn whole at 16:9, under the first row, rather than cut to the header's height.
6. **Search is its own page,** as on Wholphin: a keyboard button, with small posters under each section's heading (voice search was removed in 0.2.9 at the user's request: it did not work properly).
7. **No OpenMediaTV.** The Jellyfin mode planned on 2026-12-12 is dropped: OpenIPTV remains an IPTV app only. Its plan was removed from `docs/plans/` (it remains in git history).
8. **Both interfaces stay**, and the viewer chooses in Settings' drop-down: **Classic Interface** (the default, #106) or **Modern Interface** (#108), kept per device (`Persisted::modern_home`), not synced.
9. **The Modern Interface keeps the rail** (#108) on LiveTV, Movies, Series, Catch Up, Favourites, Playlists, and Settings (`WithRail`), with the open one marked; the sections' top bar loses its LiveTV, Movies, and Series pills and its Settings and Playlists buttons, and names the section instead. Each rail item replaces whatever is above Home, so Back goes to Home. Left from a section's categories and Back from them go to its rail item, as they went to its pill; Right from the rail goes to the category in use, or to where the viewer was on the page. Details, the guide, archives, players, and Settings' own pages have no rail.
10. **The rail's icons** are one size, their drawings 24 dp across whatever their SVG frames, and teal on the item focused or open (#104).
11. **Scope:** Android TV, the desktop, and Watch at wide widths only. Android phones, tablets, and Watch's phone screens keep the classic Home and get no switch.

## Rules for this work

- **Wholphin is GPL v2, and OpenIPTV is MIT or Apache-2.0.** Copy nothing from it: no code, strings, icons, images, or layouts traced from its files. It is a reference for patterns only, read the way IPTVnator was (see `CLEANROOM.md`). Every part is written fresh, in this project's own style.
- **Never hammer a panel to decorate Home.**
  - Category rows fetch one at a time, only as they come into view.
  - The header never calls `get_vod_info` for each title the focus passes over. It uses what the list already holds, then the TMDB cache, then one TMDB lookup at a time with the viewer's key, after the focus has rested.
- Everything the classic Home does must keep working in the new one (see "What moves").
- Focus rules carry over: Back on Home and its 0.6-second guard, the quit question, and `RestoreFocus`.
- **Fit a 540 dp tall screen.** Most 1080p TV boxes (the Mi Box) are 960 by 540 dp, against about 810 dp tall on the emulator. The rail's middle scrolls rather than push Settings off the screen.

## The new Home

### Navigation rail

A column of icons down the left. When it takes focus it widens over the screen, which dims, and shows its labels. Back from the rows, or Left from a row's first card, opens it. Right returns to the card last focused.

Its items, top to bottom:

- the open profile's circle, shown only while the Sync Hub's profiles are on
- Search
- Home
- Live TV
- Movies
- Series
- Catch Up, with the yellow star that sits on the classic Home's Catch Up bar
- Favourites
- Playlists
- the playlist and its expiry, then the version or **Update to …**, while open
- Settings, at the bottom, with a yellow dot while closed when an update waits

Choosing Live TV, Movies, or Series opens that section exactly as now, with its top bar.

### Header

The top part of the screen describes the focused card. It changes once the focus has rested for about half a second, and rotates random movies and series every 8 seconds before the viewer moves or while on View All.

- **For a title:** the name, a line of quick facts (rating, date added, genres), and two lines of plot when already known. Behind it is the TMDB backdrop, else the poster enlarged and blurred, faded into the background from the left and the bottom.
- **For a channel:** its logo on the teal backdrop, its number and name, and what is on now and next from the guide.
- **Top right:** the clock and date in the device's format, with a shadow over bright backdrops.

### Rows

Under the header, each row has a heading and a horizontal line of cards. The focused card is ringed. A row's last card is **View All**, which opens the matching section on the matching category. A row that would be empty is left out.

| Row | Cards | View All opens |
| --- | --- | --- |
| Continue Watching | Movies and episodes part watched, with a progress bar | Catch Up |
| Favourite Channels | Channel logos | Live TV |
| Up to 10 Movies categories | Posters, the category's first 20 | Movies on that category |
| Up to 10 Series categories | Posters, the category's first 20 | Series on that category |

- **Opening a card:**
  - a channel opens Live TV
  - a movie or series opens its details page
  - an episode resumes from where it was left
- **Locked titles** follow Parental Control as in the sections.

Phase 1 moves the row list into a small `home_rows` in core, so the desktop and Watch show the same rows in the same order.

### Search page

The rail's Search opens a page of its own: the search box with a keyboard button (the microphone button went in 0.2.9 at the user's request: voice search did not work properly). Results show under LiveTV, Movies, and Series headings as small posters (up to 30 each), with View All opening the section filtered. Back closes it and ends the search.

### What moves

| On the classic Home | On the new Home |
| --- | --- |
| The LiveTV, Movies, Series, Catch Up, and other tiles | The rail |
| The search box and its per-section results | The search page |
| The playlist name and expiry (footer left) | The open rail's foot |
| The version and **Update to …** (footer middle, #73) | The open rail's foot, and a dot on Settings while closed |
| The time and date (footer right) | The header's top right |
| Catch Up's yellow star (#34) | Catch Up's rail icon |
| "Add a Playlist" for a new install (#75) | Unchanged, asked over Home |

## Phases

Each phase ends with the app run on the TV emulator and at least one real TV, and screenshots for the user. Nothing is published until the user approves merging `next`.

**Phase 0: Prototype (Android TV). Done, 2026-12-13.**
- The rail, header, rows, cards, and search page on real data, then Settings' Classic Home switch.
- Run on the emulator and the Mi Box against the user's hub.

**Phase 1: Android TV, finished.**
- `home_rows` in core.
- Every item in "What moves" checked, with Favourite Channels, a category's View All, and the keyboard button tried.
- Focus, Back, and quitting checked on the emulator, the Mi Box, the Shield, and a Chromecast HD (the slowest).

**Phase 2: Desktop.**
- The same Home in egui, with the same Classic Home setting.
- `nav.rs` learns the rail and the rows: Left into the rail, Up and Down between rows, and rings on cards.
- Tested with real OS keys (SendKeys).

**Phase 3: Watch, at wide widths only.**
- The same Home on the hub's page, with the Classic Home choice kept per login in the browser.
- Under 700 pixels the phone screens stay as they are.
- Tested in headless Edge and Firefox.
