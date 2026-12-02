# IPTV-Sync Hub in Docker

The Sync Hub runs well in Docker on a server or NAS that stays on. [SYNC_HUB.md](SYNC_HUB.md) explains what it does and how devices pair with it. This page covers running the container, every setting it takes, and publishing the image so that servers can pull it instead of building it.

## Running it

There are two compose files at the top of the repository:

- **`docker-compose.yml`**: for a Linux server or NAS. It uses the server's own network (`network_mode: host`), which is how TVs find the hub by themselves. It lists every setting.
- **`docker-compose.desktop.yml`**: for Docker Desktop on Windows or Mac, whose containers have a network of their own. TVs cannot find the hub by themselves there, but can pair by typing the computer's address.

Both build the image from the repository the first time, which takes a few minutes:

```bash
docker compose up -d
docker logs iptv-sync-hub
```

The log shows a **setup token**. Open `http://THIS-SERVER:8080`, enter it, and choose a username and password.

With `OPENIPTV_WATCH=true` in the compose file, the same port serves Watch, the hub's player for browsers and phones, at `http://THIS-SERVER:8080/watch/`. To install it on an iPhone or use it away from home, put the hub behind a reverse proxy with HTTPS. See [WATCH.md](WATCH.md). Watch keeps live recordings in the data volume's `watch` folder, up to 256 MB for each viewer, emptied at each start.

To use a published image instead of building one, replace `build: .` with the image's name, as the comment in each file shows:

```yaml
    image: yourname/iptv-sync-hub:latest
```

## Settings

Every setting is an environment variable. All of them are optional. `docker-compose.yml` lists each one, commented out.

| Variable | Unset | What it does |
|---|---|---|
| `OPENIPTV_HUB_PORT` | `8080` | The admin page's port. With host networking, change this instead of adding `ports:`, which is ignored. |
| `OPENIPTV_SYNC_PORT` | `47810` | The port devices use. Devices try 47810 first, so leave it unless something else has it. |
| `OPENIPTV_HUB_NAME` | The server's name | The hub's name on its admin page and on every device, as "Managed by Sync Hub". Read at every start, so changing it renames the hub. |
| `OPENIPTV_ADMIN_USER` | `admin` | With `OPENIPTV_ADMIN_PASSWORD`, the admin login. |
| `OPENIPTV_WATCH` | `false` | `true` turns on Watch, the player for browsers and phones, at `/watch/` on the admin port. Anything else, or leaving it out, keeps it off. See [WATCH.md](WATCH.md). |
| `OPENIPTV_PUBLIC_URL` | none | The hub's address behind a reverse proxy, such as `hub.example.com` (`https://` is assumed for a name with dots). It is announced on the network beside the hub's id, so a TV or desktop that finds the hub offers it as well as the local address, and pairing by it keeps working away from home. The admin page lists it with the local addresses under Pair a device. The proxy must pass `/v1/` to the admin port. |
| `OPENIPTV_ADMIN_PASSWORD` | None | Sets the admin login instead of the setup token. It is used at every start in place of a login chosen on the page and is never saved, so it has to stay set. |
| `OPENIPTV_UPDATE_REPO` | None | The repository whose releases paired Android devices update from, by its web address, such as `https://github.com/owner/OpenIPTV`. Gitea, Forgejo (as Codeberg), GitHub, and GitLab are understood. |
| `OPENIPTV_UPDATE_TOKEN` | None | A read-only token for those releases. A private repository needs one; a public one does not. With a token and no repository, the project's own repository is read. With neither, no updates are offered. |
| `OPENIPTV_UPDATE_FORGE` | Worked out from the address | `gitea`, `github`, or `gitlab`, only for a site whose address does not say, such as a company's own GitHub or GitLab. github.com is GitHub, an address with "gitlab" in it is GitLab, and anything else is taken as Gitea. |
| `OPENIPTV_BRIDGED` | Off | Set it (to anything) when the container has a network of its own, as on Docker Desktop. The admin page then leaves out the container's own addresses, which no TV can reach. |
| `TZ` | The server's clock | The time zone, such as `Europe/London`. Without it, the hub follows the server through the `/etc/localtime` mount, and without both, UTC. The admin page shows the hub's time and zone. |

The image sets `OPENIPTV_DATA=/data`, where the hub keeps everything, and that folder is the `iptv-sync-hub-data` volume. Do not change it.

Hubs before 0.1.45 read `OPENIPTV_UPDATE_URL`, as Gitea's API address. It still works, but `OPENIPTV_UPDATE_REPO` replaces it.

### Updates for Android devices

The hub checks the releases at start, every six hours, and when a device asks (at most every ten minutes). It keeps the newest release's Android APK in the volume's `updates` folder, and paired devices offer it as an update. Android installs an update only when it is signed with the same key as the installed app, so a build from someone else's repository cannot replace yours.

To make a read-only token:

- **Gitea or Forgejo:** your avatar, **Settings**, **Applications**, **Generate New Token**, with **repository: Read**.
- **GitHub:** **Settings**, **Developer settings**, **Fine-grained tokens**, with access to the one repository and **Contents: Read-only**.
- **GitLab:** the project's **Settings**, **Access tokens**, with the **read_api** scope and the **Reporter** role.

Computers do not update through the hub. Settings has an **Update to ...** button when a newer release exists, which opens that release's page. It asks the paired hub, and otherwise reads the project's repository directly, which works once the repository is public. A copy built from a fork names its own repository at build time: `OPENIPTV_REPOSITORY=https://github.com/you/OpenIPTV cargo build --release`.

## Publishing the image

A published image lets any server run the hub without a copy of the repository or a long build. Docker Hub is the usual place; GitHub's registry (`ghcr.io`) suits a project hosted on GitHub. Either can be public, so anyone can pull without logging in.

### On Docker Hub

1. Make an account at [hub.docker.com](https://hub.docker.com).
2. Choose **Create a repository**. Name it `iptv-sync-hub`, set it to **Public**, and create it. Its full name is then `yourname/iptv-sync-hub`.
3. Make an access token for pushing: your avatar, **Account settings**, **Personal access tokens**, **Generate new token**, with **Read & Write**. Keep it somewhere safe; it is shown once.
4. On the computer that builds the image, log in, giving the token as the password:

   ```bash
   docker login -u yourname
   ```

5. From the repository, build and push:

   ```bash
   scripts/docker-push.sh yourname/iptv-sync-hub
   ```

   It tags the image with the version in `Cargo.toml` (such as `0.1.45`) and with `latest`, and builds it for 64-bit Intel and AMD and for 64-bit ARM, such as a Raspberry Pi 4 or 5 and most NAS boxes. Run it again for each release.

### On GitHub's registry

1. Make a GitHub token: **Settings**, **Developer settings**, **Personal access tokens (classic)**, with **write:packages**.
2. Log in with it as the password, then push:

   ```bash
   docker login ghcr.io -u your-github-name
   scripts/docker-push.sh ghcr.io/your-github-name/iptv-sync-hub
   ```

3. A new package starts private. On GitHub, open your profile's **Packages**, then the package, **Package settings**, and **Change visibility** to **Public**.

### On Gitea or Forgejo

Gitea has a registry built in, at the same address as the site. The image's name must start with that host, or Docker sends it to Docker Hub instead.

1. Make a token: your avatar, **Settings**, **Applications**, **Generate New Token**, with **package** set to **Read and Write**.
2. Log in with it as the password, then push:

   ```bash
   docker login gitea.example.com -u yourname
   scripts/docker-push.sh gitea.example.com/yourname/iptv-sync-hub
   ```

3. The image appears under your profile's **Packages**. It follows your account's visibility. To let servers pull without logging in, the owner must be public; otherwise run `docker login gitea.example.com` on each server too.

### Logging in with sudo

Docker keeps each user's logins apart: `docker login` saves to `~/.docker/config.json`, and `sudo docker login` to root's. Log in the same way you run the script. If your user is not in the `docker` group and needs `sudo`, use `sudo` for both.

### Building for the other processor

Building for a processor other than the computer's own runs under emulation. Docker Desktop has this built in. On Linux, install it once:

```bash
docker run --privileged --rm tonistiigi/binfmt --install arm64,amd64
```

Compiling under emulation is slow, often half an hour or more for the hub. To build only for this computer's kind, which takes minutes:

```bash
PLATFORMS=linux/amd64 scripts/docker-push.sh yourname/iptv-sync-hub
```

### Updating a server to a new image

With compose:

```bash
docker compose pull
docker compose up -d
```

In Portainer, open the container and press **Recreate** with **Re-pull image** on. Everything the hub keeps stays in the volume. Before updating, the admin page's **Back Up and Download** saves a copy of it, which **Restore from a Backup** puts back.
