# IPTV-Sync Hub

A small service that holds a list of playlists and settings, so your TVs and other desktops can get them without anyone typing a playlist with a remote. It plays nothing. Its only web page is for an admin, who adds the playlists, arranges their categories, and chooses the settings every device takes.

It runs in one of two places:

- **On its own**, in Docker or as one program, on a computer that stays on. Devices get their settings with no desktop switched on.
- **Inside the desktop app**, for anyone without a server. In Settings, Sync, choose **Sync Hub: run one on this PC for other devices**. It works only while that app is open.

```
 Admin page  ──►  IPTV-Sync Hub  ◄── fetches ──  Sync Clients
 the one source   holds the list                  TVs, other desktops
```

The hub also has a player of its own for browsers and phones, called Watch, at `/watch/` on the admin port. See [WATCH.md](WATCH.md).

## Each device's choice

A desktop chooses one of three, in Settings, Sync:

| Choice | What it means |
| --- | --- |
| **Standalone** | Keeps its own playlists and settings. |
| **Use Sync Hub** | Takes playlists and settings from a hub. |
| **Sync Hub** | Runs a hub for other devices. This desktop's own playlists and settings stay separate from the hub's list, as when Standalone. |

A TV chooses Standalone or Use Sync Hub.

Leaving Use Sync Hub for Standalone, or for running a hub, keeps the pairing aside, and the hub keeps the device (0.1.56, #77). Choosing Use Sync Hub again connects at once, with no access token or password, unless the device was removed on the admin page meanwhile. Then it says so and asks to pair again. Only Decline & Keep Local, on a new list, leaves the hub for good.

A desktop could once be a hub's **Primary**, sending its own settings for the hub to pass on. That is gone, because the admin page does everything a Primary did. A hub that had a Primary drops it, and everything it sent, when it starts, and begins with an empty list. Its clients stay paired and keep their copies until the admin adds playlists. A desktop that was a Primary opens as Standalone with its settings intact.

## Install

### In the desktop app

Open Settings, Sync, and choose **Sync Hub**. The Sync screen shows:

- whether it is running, under its name, with how many playlists and paired devices it has,
- the admin page, at `http://localhost:47811`, with **Open Admin Page** and **Hub Settings**,
- with Watch on, Watch's address and **Open Watch**,
- until a login is chosen, the **setup token** the admin page asks for, with **Copy**,
- the address devices use, which is this computer's network address and port 47810.

**Hub Settings** has what the Docker image takes from its environment (0.1.56, #77): the name devices see, the admin page's port and the devices' port, Watch, app updates for paired Android devices (a repository's address, empty for OpenIPTV's own, and a read-only token for a private one, kept in the credential store), and **Keep running after OpenIPTV closes, and start when I sign in**. Apply restarts the hub with them. Profiles are offered as on any other hub.

Kept running, the hub is the app itself started with `--sync-hub` and no window. It writes how it is to `sync-hub/background.json` every few seconds, which the Sync screen reads, and stops when the app writes `sync-hub/background.stop`, as it does when this option is turned off or this computer stops being a hub. It starts again at sign-in from the registry's `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` on Windows, or `~/.config/autostart` on Linux. It is not a Windows service, which would need an administrator, so it runs from when you sign in to Windows rather than from start-up.

The hub keeps its data in a `sync-hub` folder beside the app's settings, so turning it off and on again keeps its list, its paired devices, and its login. If Windows asks whether to allow the app on the network, allow it on private networks, or devices cannot reach the hub.

### With Docker

[DOCKER.md](DOCKER.md) lists every setting the container takes and says how to publish the image so servers can pull it. You need Docker and a copy of this project, or a published image. The first build compiles everything and takes a few minutes.

On a Linux server or NAS:

```bash
docker compose up -d
docker logs iptv-sync-hub
```

On Docker Desktop for Windows or Mac:

```bash
docker compose -f docker-compose.desktop.yml up -d
docker logs iptv-sync-hub
```

The log shows a **setup token**. Open `http://THIS-COMPUTER:8080`, enter it, and choose a username and password. A restart before you finish makes a new token.

To update, get the new version of the project and run the same command with `--build` added. Everything stays in the `iptv-sync-hub-data` volume.

### With Portainer

Portainer's web editor has no project folder to build from, so build the image on the server first:

```bash
git clone https://github.com/rampar20/OpenIPTV-Player.git
cd OpenIPTV
docker build -t iptv-sync-hub:local .
```

Then in Portainer, choose **Stacks**, **Add stack**, name it `iptv-sync-hub`, and paste this into the web editor:

```yaml
services:
  iptv-sync-hub:
    image: iptv-sync-hub:local
    container_name: iptv-sync-hub
    restart: unless-stopped
    network_mode: host
    environment:
      - OPENIPTV_HUB_PORT=8080
      # Optional: the name on the admin page and on every device. Leave it out for the server's name.
      # - OPENIPTV_HUB_NAME=Sync Hub
      # Optional: a read-only Gitea token, so paired TVs can update from the hub.
      # - OPENIPTV_UPDATE_TOKEN=paste-the-token-here
      # Optional: the time zone. Leave it out to follow the server's own.
      # - TZ=Europe/London
    volumes:
      - iptv-sync-hub-data:/data
      - /etc/localtime:/etc/localtime:ro

volumes:
  iptv-sync-hub-data:
```

The setup token is in the container's logs. To change the admin page's port, change `OPENIPTV_HUB_PORT`, and do not add `ports:`, which host networking ignores.

To update, run `git pull` and the same `docker build`, then open the container in Portainer and press **Recreate**, with **Re-pull image** off, because this image exists only on this server. Everything stays in the volume, which Portainer names `iptv-sync-hub_iptv-sync-hub-data`.

### Without Docker

`scripts/package.sh --only hub` builds `OpenIPTV-<version>-<stage>-sync-hub-<platform>.zip`, which holds one program with the admin page inside it. Run it on any computer that stays on:

```bash
./iptv-sync-hub
```

It prints the setup token and keeps its data in a `sync-hub-data` folder beside where you ran it. To start it at boot, use whatever the computer provides, such as a systemd service. A static web host cannot run this, because the hub has to keep state and answer devices.

### Settings

For the hub on its own. The desktop's hub uses ports 47811 and 47810, and the computer's name.

| Name | Default | What it does |
| --- | --- | --- |
| `OPENIPTV_HUB_PORT` | `8080` | The admin page's port |
| `OPENIPTV_SYNC_PORT` | `47810` | The port devices use |
| `OPENIPTV_DATA` | `./sync-hub-data` (`/data` in Docker) | Where the hub keeps its state |
| `OPENIPTV_UPDATE_REPO` | None | The repository whose releases paired Android devices update from, by its web address, such as `https://github.com/owner/OpenIPTV`. Gitea, Forgejo, GitHub, and GitLab are understood (0.1.45). The hub checks the releases at start, every six hours, and when a device asks for an update (at most every ten minutes), keeps the newest Android build in the data folder's `updates`, and paired devices offer it. See "App updates" below. `OPENIPTV_UPDATE_URL`, which hubs before 0.1.45 took, still works |
| `OPENIPTV_UPDATE_TOKEN` | None | A read-only token for those releases, which a private repository needs. With a token and no repository, the project's own repository is read. With neither, no updates are offered |
| `OPENIPTV_UPDATE_FORGE` | From the address | `gitea`, `github`, or `gitlab`, for a site whose address does not say, as a company's own GitHub or GitLab |
| `OPENIPTV_BRIDGED` | Off | Set in a container with a network of its own, so the admin page leaves out addresses no TV can reach |
| `OPENIPTV_HUB_NAME` | The computer's name | The hub's name on its admin page and on every device, as "Managed by Sync Hub". Read at each start, so changing it renames the hub |
| `OPENIPTV_ADMIN_USER`, `OPENIPTV_ADMIN_PASSWORD` | None | Set the login, instead of the setup page, at every start, without saving it. The username defaults to `admin` |
| `TZ` | The computer's own | The hub's time zone, such as `Europe/London`. In Docker, with `TZ` unset, the hub follows the server's clock through the `/etc/localtime` mount in `docker-compose.yml`, and with neither it uses UTC. The admin page shows the hub's time and zone beside its version |

If a firewall is running, allow TCP to the admin port and 47810, and UDP 5353 for finding the hub.

**Forgotten password:** delete `admin.txt` from the data folder (`docker exec iptv-sync-hub rm /data/admin.txt`, or from the desktop's `sync-hub` folder) and restart the hub. A new setup token appears. Nothing else is lost.

## Use it

1. **On the admin page, add the playlists.** Press Add Playlist, and choose an M3U address, an M3U file, or an Xtream login. The hub reads the playlist's categories, so it has to be able to reach that address. Then press Categories to hide, reorder, or lock them, and Device Settings for what every device takes.
2. **On each TV or other desktop,** generate an access token on the admin page, open Settings, Sync, choose Use Sync Hub, and pair. A token is eight digits, works for one device, then changes. It expires after 15 minutes.
3. **On a phone,** open Settings, Sync, choose Use Sync Hub, and sign in with a profile's name and password (0.1.39). No access token is needed. See [Phones](#phones).

A paired device gets playlists with their logins, category order and hiding, locks, and most settings. Favourites, watch history, and the open playlist stay on each device, unless profiles are on. Until the hub has something to send, a paired device says so and keeps what it has.

### Profiles

With profiles on, each person picks their profile when the app starts, and their favourites, watch progress, Recently Viewed, and category order follow them to every device paired with the hub.

Every hub has profiles, the one in the desktop app too since 0.1.56.

- **Turning them on** asks for a first profile, such as your own, because profiles need at least one. Each profile has a name, a password for this page, and, if you want, a PIN that devices ask for before opening it, and a picture.
- **Pictures.** The profile editor, and each person's own page, take any picture. The page crops it to a square from its middle and shrinks it to 160 pixels, a JPEG of at most 12 KB, which travels with the profile list to every device. Devices show it in place of the initial, in the profile list and the top bar.
- **On a device,** the profile list shows after the splash each time the app opens, starting on the one used last there. The profile's circle, its picture or initial, sits at the far right of every screen's top bar, and pressing it shows the list again. The list shows up to six profiles a row, centred. Without the hub, a device opens its own copy of a profile and sends the changes once the hub answers.
- **What a profile holds** is for the hub's playlists only. A playlist added on one device stays that device's own. While a profile is open, the device's own favourites and history for the hub's playlists are kept aside, and come back if profiles are turned off or the device leaves the hub.
- **When it moves:** a device sends its profile's changes and takes the hub's at each check, when playback stops, and when switching profile. Where two devices changed the same thing, the later change wins: the favourites list and the category order as a whole, and progress title by title.
- **Each person's own page.** Logging in here with a profile's name and password shows only that profile: its favourites to reorder or remove, its watch progress to clear, its category order to change or hand back to the hub, and its password and PIN.
- **Admins and other profiles (0.1.51).** A profile with "Is Admin" ticked in its editor can do everything on this page that the admin's login can. Any other profile also sees the whole page, but cannot change it, except to generate an access token, add a playlist, and edit, remove, or reorder the categories of the playlists it added. It is not shown the Xtream usernames of other playlists. "My Profile" opens its own page, and "Sync Hub" comes back.
- **Turning them off** leaves the profiles saved on the hub, and turning them on again brings them back. Removing a profile deletes what it held.
- **Hide locked content** (0.1.32), ticked in a profile's Edit, suits a child's profile: while it is open, locked categories and titles do not show anywhere on a device, not in the lists, search, Favourites, Recently Viewed, Continue Watching, or the guide, instead of asking for the parental PIN. The PIN does not bring them back; opening another profile does. It needs Parental Control on with a PIN, and only hides what is locked. Only the admin can change it.
- A forgotten PIN is cleared by the admin, on the profile's Edit. The parental lock's forgotten-PIN code does not open a profile.

### Phones

A phone signs in instead of pairing with an access token (0.1.39): Settings, Sync, Use Sync Hub, then the hub's address, a username, and a password.

- **The address** is the hub's name behind a reverse proxy, such as `hub.example.com` (HTTPS unless `http://` is typed), or its address at home, such as `192.168.1.20:8080`. A home address with no port uses the sync port, 47810. A web address needs no port (0.2.4, #99), since the reverse proxy decides it, and TVs and desktops pairing with a token hide the Port box once one is typed. Both of the hub's ports answer phones, so a reverse proxy needs to forward only the admin port. A hub found on the network fills in its address.
- **With profiles on,** the username and password are a profile's, as for its own page here. The phone is then always that profile: it never shows the profile list, its PIN is not asked, and it gets that profile's playlists, favourites, watch progress, and category order. Its profile button does nothing.
- **The admin's login** also signs a phone in, as a plain device, like a TV paired with a token: with profiles on, it shows the profile list.
- **The password never crosses the network.** The phone asks for the setting of the login's Argon2 hash, works the hash out itself, and both sides run the same SPAKE2 exchange as a token on it. A wrong password and an unknown name fail alike, and a name stops working for 15 minutes after 10 wrong tries.
- **One profile only (0.2.4, #101):** a phone signed in as a profile stays that profile. Its profile circle does nothing, and its menu has no Profile Menu.
- **Signing out:** choosing Standalone signs the phone out. Removing the profile, or the phone under Sync clients, signs it out too, and it says so at its next check. The admin page shows who each phone signed in as.

### Device names

A TV or phone tells the hub its device name (0.2.4, #100), as set in Android's settings (Settings, Device Preferences, About, Device name on a TV), and the model only when it has none. It says so when pairing and again at each check, so renaming the device renames it on the admin page. A desktop uses the computer's name.

### Backing up and restoring

The admin page's Backup card (0.2.4, #102, the admin and admin profiles only) has **Back Up and Download**, which downloads `openiptv-sync-hub-backup-<date>_<time>.tar.gz` straight away, and **Restore from a Backup**, which takes such a file and, after asking, replaces everything the hub holds with it. Nothing is kept on the hub, and there is no schedule. A backup holds `hub.json` (the list, devices, profiles with their favourites and progress), `admin.txt`, Watch's `watch-admin.json`, and uploaded M3U files. App updates, recordings, and caches are left out, since the hub fetches them again. Restoring logs everyone out of the page, and devices paired to the backed-up hub carry on, since the hub's id and their keys come back with it. A backup from a newer hub is refused.

### App updates

Android devices update through the hub, which reads the releases for them, with a token only the hub holds when the repository is private. The releases can be on Gitea, Forgejo, GitHub, or GitLab (0.1.45), so a copy of the project kept elsewhere can offer its own.

1. Set `OPENIPTV_UPDATE_REPO` to the repository's web address, such as `https://github.com/owner/OpenIPTV`. For a private one, also make a read-only token and set it as `OPENIPTV_UPDATE_TOKEN`. [DOCKER.md](DOCKER.md) says how to make one on each site.
2. Restart the hub. Its admin page then says which build paired devices can update to, where it reads the releases, or why the last check failed.
3. A paired device that is older shows "Update ... in Settings" in Home's footer, and an **Update to ...** button in Settings. Its page shows what changed. **Install** downloads the build from the hub and hands it to Android, which asks to confirm.

The first time, Android asks whether OpenIPTV may install apps. Allow it, come back, and press Install again. Android installs only a build signed with the same key as the one installed, so a download over the network cannot be replaced with another app. Installing closes the app, and the next launch opens the new version.

### Connections

An Xtream account allows only so many streams at once, its `max_connections`. With devices paired to the hub, they share that limit instead of the provider cutting off whichever stream was oldest. A stream that is playing is never stopped for another user, but a user may take their own (0.1.40). With profiles on, each profile is a user; without them, each device is its own.

- **Before anything plays** from such an account, a device asks the hub for one of its connections: a channel, its preview in Live TV, a film, an episode, or a past programme. While it plays it says so every 10 seconds, and when it stops it lets the connection go.
- **When every connection is in use,** the device refuses to play that playlist. It shows who is watching what, such as "Office PC, Mock News", and suggests another playlist, with a Change Playlist button. A preview that Live TV starts by itself says so in the preview instead. Once a device stops, the playlist can be watched again.
- **One device, one connection.** Changing channel, or going from the preview to full screen, keeps the same one.
- **Taking your own (0.1.40).** When every connection is in use and one of them is yours on another device, choosing to play here takes it: the other device stops within about 10 seconds and says "You started watching this playlist on Living Room TV, so it stopped here." A preview that Live TV starts by itself never takes one.
- **At launch (0.1.40),** a device whose open playlist has no connection free for its user opens the next playlist that has one, or that has no limit, and says why. If none does, it says every playlist is in use and opens the Demo playlist.
- **Playlists (0.1.40)** says who uses each playlist on other devices, such as "In use by Kid on Living Room TV". A playlist with no connection left for you cannot be chosen there (0.1.51).
- **Two minutes after stopping (0.1.51).** A connection stays with whoever played it for two minutes after they stop, so nobody else takes it in between. It still shows as in use. The same person has it back on any of their devices straight away.
- **A device that goes quiet,** such as a TV switched off at the wall, stops holding its connection 35 seconds after it last said so, and it is free two minutes after that last word. A hub that restarts forgets every connection, and devices take theirs again at their next word.
- **One account, wherever it is listed.** Devices name an account by a hash of its address and username, so the hub never learns the username, and two playlists with the same login share one limit.
- **Admin page.** Sync clients shows what each device is playing.
- **What it cannot count:** devices not paired to this hub, other apps, and the desktop that runs the hub inside itself. A device that cannot reach the hub, or a hub older than 0.1.22, plays without asking. The provider's own count of open streams (`active_cons`) is not used yet.

### The hub's list

- **Device Settings replace each device's own,** including Parental Control and its PIN. A new list starts with the settings a new device has, so set the PIN here if your devices use one.
- **A change reaches a device at its next check.** See [When clients check](#when-clients-check).
- **Read Again** on the Categories page asks the playlist what it lists now. Your order and hiding stay, and a new category goes last. The hub asks only when a playlist is added, its address or login changes, or you press this, because an M3U downloads whole and a panel may object to being asked often.
- **A playlist the hub cannot reach is still saved,** with a warning, because a device may be able to reach it. Its categories appear after Read Again.
- **Removing a playlist** removes it from every device at its next check.
- **A profile's playlists.** Each profile's line shows how many playlists it can use, "Accessible Playlists (2)", and its Edit lists the hub's playlists with ticks, the same choice as each playlist's own editor makes from the other side. A new profile gets them all.
- **Choosing profiles, or devices.** While profiles are on, a playlist's edit window lists the profiles, all ticked, and a device has the playlists of the profile open on it, so a person gets the same playlists on every device they use. A device with no profile chosen yet has only the playlists every profile gets. A profile added later gets every playlist, until it is unticked. With profiles off, the window lists the paired devices instead, in the same way, and each device's choice comes back if profiles go off again. A device or profile left unticked loses the playlist at its next check, however long it was offline.
- **An uploaded M3U file** is kept in the data folder's `files`, under a random name, up to 100 MB. Devices download it from the hub on the sync port, at the address they paired with. Editing the playlist can replace the file, and removing the playlist or the whole list deletes it. Anyone who learns a file's long random address can download it, as with a provider's own M3U address, so keep the hub on your own network.
- **Remove Hub List** wipes the list. Clients keep their copies, which become their own.
- **A device's own playlists stay** beside the hub's, so a playlist added on both shows twice until you delete the device's copy.

## How a client behaves

| State | What it means | Can you edit here? |
| --- | --- | --- |
| **Standalone** | Not paired with a hub | Yes |
| **Paired** | Following the hub's list | Not what came from it, except category order and hiding. A playlist you added here stays editable |
| **Disconnected** | The hub cannot be reached, or has nothing to send | Yes |

```
                  pair                          hub answers with its list
  Standalone ─────────────► Disconnected ─────────────────────────────► Paired
     ▲                         ▲   ▲        first list, or Accept & Sync   │
     │                         │   └─── hub unreachable ───────────────────┤
     │                         └─────── list removed ──────────────────────┘
     └──── Decline & Keep Local, or choosing Standalone (which keeps the pairing for Use Sync Hub)
```

### Category order on a client

A client can reorder and hide the categories of a playlist that came from the hub. Until it does, it follows the hub's order, and each change on the admin page reaches it. Once the viewer reorders or hides one, that playlist keeps the viewer's order and hiding, and the hub's later changes to them no longer replace it. Everything else still comes from the hub, including category locks, which the client cannot change. The playlist's address and login cannot be seen or changed on a client.

**Use the Sync Hub's Order**, on that playlist's Hide & Reorder page, goes back to following the hub.

### A new list

When a client that followed the hub's list finds a new one, after the old list was removed, it asks, and nothing changes until you answer. A client that followed a desktop Primary asks the same about the hub's list. The question waits until nothing is playing, and comes back after a restart if it was not answered.

- **Accept & Sync** replaces this device's playlists and settings with the hub's, including any playlist added on this device, and makes them read-only. Favourites and watch history stay.
- **Decline & Keep Local** keeps everything, leaves the hub, and makes the device Standalone.

A device that has never followed a list is not asked about its first one. Pairing was the decision, and it loses nothing, because its own playlists stay.

### When clients check

A desktop client checks when the app starts and when you press Refresh Settings, and retries by itself only after the hub could not be reached: after 30 seconds, 2 minutes, then every 10 minutes. A TV also checks when you return to the app and when you open Settings or Playlists, because a TV app can stay open for days. A client applies changes only away from playback and browsing, so a list does not change while someone is using it.

While the hub cannot be reached, a client's copy can be edited, and those edits last until the hub answers. Then the hub's copy replaces them, as it always wins, apart from category order the viewer chose to keep.

## Keeping it safe

- **The hub's list passes through your browser.** A login you type on the admin page crosses the network to the hub as plain HTTP. The page is never sent a password, PIN, TMDB key, or M3U or guide address back, only the host, so you retype one to change it.
- **The hub can read what it holds.** That includes every playlist's login, in `hub.json`. The file and its folder are readable only by the hub's own user on Linux, but they are not encrypted, because the key would have to sit beside them. Back the volume up with that in mind. Only a hub you trust should hold your logins.
- **The admin page is plain HTTP**, which suits a home network. To reach it from outside, put it behind a reverse proxy with HTTPS. Anyone who gets in can pair a device, and a paired device receives every login. The desktop's hub answers on the network too, so that a phone can reach its admin page, and the same login protects it.
- **The sync port's traffic is encrypted**, per device, whatever the network. The token pairs through SPAKE2, so it is never sent. Each try is a one in 100,000,000 guess, and a token stops working after 15 tries, so a guess is about one in seven million likely.
- **Phones sign in with a password** through the same exchange, run on the password's Argon2 hash, so the password is never sent, even over plain HTTP. Anyone can try names and passwords, so 10 wrong tries hold a name for 15 minutes; use a long password for a profile that can sign in from outside. The hash the hub keeps is enough to sign in with, as the access tokens are, so `hub.json` and `admin.txt` need the same care.
- This has not had an outside security review, so prefer a VPN over opening the ports to the internet.

## Design

### Storage

One JSON file, `hub.json`, replaced whole on each change so that a crash leaves the previous one. A hub holds one small list and a few devices, so a database would add a dependency without solving a problem. A damaged file stops the hub instead of starting it empty, because starting empty would make every device pair again.

```jsonc
{
  "hub_id": "uuid",                // Announced on the network. Never changes.
  "name": "Living Room NAS",
  "clients": [{
    "id": "uuid",
    "name": "Bedroom TV",
    "key": "base64",               // This device's own key.
    "paired_at": 1793724000,
    "last_seen": 1793724100,
    "profile": "uuid"              // Only for a phone signed in as a profile.
  }],
  "config": {                      // Null until the first edit on the admin page.
    "payload": { /* SyncPayload: the hub's list */ },
    "pushed_at": 1793724050        // When it last changed.
  }
}
```

A file from a hub that had a Primary also has `primary`. The hub reads it only to drop it, with `config`, and never writes it again. Devices are told the list comes from a source with the hub's id and name. The payload stays as plain JSON, so an older hub can hold what a newer app writes. `admin.txt` holds the admin's username and Argon2 hash. Sessions and tokens live only in memory, so a restart logs the admin out and ends any open token.

### Device API

On the sync port, and on the admin port under `/v1/` (0.1.39), so that one address behind a reverse proxy serves phones too. Plain HTTP, with everything that matters sealed with ChaCha20-Poly1305 under the device's own key. Some names are from when a Primary existed, and stay so that older apps keep working.

| Call | Who | What |
| --- | --- | --- |
| `GET /v1/info` | Anyone | Hub id and name, protocol version, whether a token is open, whether it has a list. `has_primary` is always false |
| `POST /v1/pair` | Anyone with a token | `{device_name, role, message}`. SPAKE2's first step. 409 if `role` is `primary`, which only older desktops send |
| `POST /v1/sign-in` | Anyone | `{login}`: `{setting}`, the login's Argon2 hash without the hash, so the device can work it out from the password. A name the hub does not have gets a made-up setting that looks the same |
| `POST /v1/pair` with `login` | Anyone with a password | The same first step, run on the login's hash instead of a token, with no token open. 429 after 10 tries for a name in 15 minutes |
| `POST /v1/pair/confirm` | The same | `{pair_id, proof}`, showing the device got its key. Answers `{ok, profile}`: the profile a device signed in as, or empty |
| `GET /v1/config` | Paired | Sealed `{primary_id, primary_name, payload, profiles}`: the hub's own id and name, its list, or all empty with nothing to send, and while profiles are on, each profile's id, name, PIN hash, picture, and `hide_locked` when set. `If-None-Match` gives 304. 401 for a removed device. `X-OpenIPTV-Profile` names the profile open on the device, which decides its playlists while profiles are on. A device signed in as a profile is always that profile, whatever it names, and is sent only that profile, without its PIN |
| `GET /v1/nonce` | Paired | `{nonce}`, for the next command. Works once, for 30 seconds |
| `GET /v1/update` | Paired | `{version, notes, size}`: the newest TV build the hub holds, whatever the device's version. 404 when it holds none |
| `GET /v1/update.apk` | Paired | That build's file |
| `GET /v1/files/<token>.m3u` | Anyone with the token | An M3U file uploaded on the admin page. A playlist names it `hubfile://<token>/<name>`, which a device turns into this address |
| `POST /v1/command` | Paired | Sealed `{nonce, action, payload}`. `leave` removes the device. `profile`, with `{profile, doc}`, merges a profile's changes and answers with the merged profile, sealed for that device. `stream`, with `{op, hold, account, max, title, profile, mine}`, holds (`op: hold`) or releases (`op: release`) one of an account's connections, and answers, sealed, `{answer: granted}`, `{answer: full, max, holders: [{hold, device, title, user}]}`, or, to a hold another of the same user's devices took, `{answer: taken, device}`. A full account gives way only to the same user, and only with `mine` (the viewer chose to play). The user is the profile a device signed in as, else the one it names in `profile` while profiles are on, else the device itself. `op: status`, with `accounts: [{account, max}]`, answers `{answer: status, accounts: [{account, max, holders, own}]}` without the asking device's own hold, and `max` from the last hold when the device gave 0. The `take` that 0.1.22 sent is ignored. Holds are in memory only. `push` always gets 403, which an older Primary takes as being unlinked |

The nonce is there because this runs over plain HTTP. Without it, someone who captured a `leave` could send it again later.

Polling, not a socket, is deliberate. A client only needs settings at launch and on request, and a TV should not hold a connection open for days to learn that a category moved.

`PROTOCOL_VERSION` in core is raised when an older client could no longer talk to a newer hub, and the app then says to update both.

### Admin API

On the admin port. A session cookie, `HttpOnly` and `SameSite=Strict`, protects everything but the first four. After 5 wrong tries, each try waits 30 seconds. Pages may load only their own files and cannot be framed, so nothing can trick an admin into pressing a button they cannot see.

| Call | What |
| --- | --- |
| `GET /api/info` | Version, whether setup is needed, whether logged in |
| `POST /api/setup` | `{setup_token, username, password}`, once only |
| `POST /api/login` | `{username, password}` |
| `POST /api/logout` | Ends the session |
| `GET /api/status` | The hub, its list, the clients, and the open token. Never a key or a login |
| `POST /api/token` | `{open}`: generates a token, or stops pairing |
| `POST /api/clients/remove` | `{id}` |
| `POST /api/own/playlist/save` | `{id?, name, xtream, host, username, password, m3u_url, epg_url, clear_epg, left_out?}`. `left_out` lists the device ids that may not have it, and `profile_left_out` the profile ids, used while profiles are on. Either left out keeps what was saved. A blank secret keeps the saved one. Reads the categories if the source changed |
| `POST /api/own/playlist/remove` | `{id}`. Deletes its uploaded file, if it has one |
| `POST /api/own/playlist/upload` | The M3U file as the body, with `x-playlist-name`, `x-file-name`, `x-epg-url`, `x-playlist-id` (to replace a playlist's file), and `x-left-out` (device ids, comma-separated) as URL-encoded headers. Only this call may send a large body, and only once logged in |
| `POST /api/own/settings` | The settings every device takes, with `new_pin`, `tmdb_api_key`, and `clear_tmdb` |
| `POST /api/own/remove` | `{confirm: true}`. Wipes the list |
| `POST /api/own/categories` | `{id}`: one playlist's categories |
| `POST /api/own/categories/read` | `{id}`: asks the playlist again |
| `POST /api/own/category/move` | `{id, kind, name, to}` |
| `POST /api/own/category/hide` | `{id, kind, name, hidden}` |
| `POST /api/own/category/lock` | `{id, kind, name, locked}` |
| `POST /api/own/categories/selected` | `{id, kind, names, action}`, saved once. `names` in the order they were ticked. `action` is `up` or `down` (each one step, keeping the gaps), `top` (first, in the order ticked), `hide`, `show`, `lock`, or `unlock` |
| `POST /api/own/section/hide` | `{id, kind, hidden}`. `kind` is `live`, `movie`, or `series` |
| `POST /api/profiles/enable` | Turns profiles on. With none saved, `{name, password, pin?}` makes the first |
| `POST /api/profiles/disable` | Turns them off. They stay saved |
| `POST /api/profiles/save` | `{id?, name, password?, pin?, clear_pin?, picture?, clear_picture?, hide_locked?}`. `hide_locked` true hides locked content while the profile is open. A new profile needs a password. A blank one keeps the saved one. `picture` is a JPEG or PNG in base64, at most 12 KB decoded. `playlists`, the ids this profile may have; the rest leave it out |
| `GET /api/picture/<id>` | A profile's picture, for anyone logged in. The page adds the picture's version from the status, so it is cached |
| `POST /api/profiles/remove` | `{id}`. Not the last one while profiles are on |
| `GET /api/backup` | The backup, as `application/gzip`, named with the date and time. Admin only |
| `POST /api/backup/restore` | The backup as the body (up to 512 MB unpacked). Replaces everything and ends every session. Admin only |

A profile's session reaches only these, each answering with the profile's page:

| Call | What |
| --- | --- |
| `GET /api/me` | Its favourites, progress, and categories for each of the hub's playlists |
| `POST /api/me/favourite/move` | `{playlist, id, step}`. `step` is `up`, `down`, or `top` |
| `POST /api/me/favourite/remove` | `{playlist, id}` |
| `POST /api/me/progress/clear` | `{playlist, id?}`. Without `id`, the whole playlist's |
| `POST /api/me/category/move` | `{playlist, kind, name, step}` |
| `POST /api/me/category/hide` | `{playlist, kind, name, hidden}` |
| `POST /api/me/categories/hub` | `{playlist}`. Back to the hub's order |
| `POST /api/me/password` | `{current, password}` |
| `POST /api/me/pin` | `{pin, clear_pin}` |
| `POST /api/me/picture` | `{picture, clear_picture}` |

### Where the code is

- `openiptv-core/src/sync/server.rs`: the device API and its rules. It knows nothing about files.
- `openiptv-core/src/sync/hub_list.rs`: the rules of the hub's list.
- `openiptv-core/src/sync/client.rs`: the device's calls.
- `openiptv-core/src/sync/streams.rs`: sharing an account's connections: the hub's count (`Holds`) and the device's one connection (`StreamSlot`), which keeps its hold from a thread.
- `openiptv-core/src/sync/mod.rs`: what a fetch means, in `understand_fetch`, accepting a new list, and keeping a client's own category order. Desktop and Android share all of it.
- `openiptv-sync-hub`: a library, `RunningHub`, with the storage, the login, and the admin page in `www/`, built in. `main.rs` is the program on its own, and `own.rs` connects the page to the hub's list.
- `openiptv-desktop/src/sync_host.rs`: fetching for a desktop client, and running the hub inside the desktop.
