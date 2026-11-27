# Automatic checks

Every push and pull request runs `.gitea/workflows/ci.yml` on Gitea Actions:

- **rust**: `cargo clippy` over the workspace with warnings as errors, `cargo test --workspace`, and a release build of the desktop app that fails if it contains the `dev-mcp` testing code.
- **android**: the Android TV app's debug build, which also compiles the Rust library for the three Android CPU types and generates its Kotlin bindings.

The results show on the commit and under the repository's **Actions** tab. A first run takes about half an hour while it downloads the toolchains; later runs reuse the cache.

Formatting is not checked: the code is not kept in rustfmt's style, and adopting it would rewrite most files at once.

## A runner

Gitea runs the jobs on a runner you host. Without one, the jobs wait. The runner needs Docker and about 15 GB of disk for the toolchains and caches. The Linux server that runs the Sync Hub is a good place.

1. In Gitea, open the repository's **Settings**, **Actions**, **Runners**, and choose **Create new runner**. Copy the registration token.
2. On the server, copy `ci/runner/docker-compose.yml` into a folder of its own and start it with the token:

   ```bash
   GITEA_RUNNER_REGISTRATION_TOKEN=paste-it-here docker compose up -d
   ```

   In Portainer, add a stack with that file and set `GITEA_RUNNER_REGISTRATION_TOKEN` under its environment variables.
3. The runner appears in the same Runners list as idle. Push anything, or re-run the last workflow from the Actions tab, to start the checks.

The token registers the runner once. It then keeps its own credentials in its `data` folder, so the token can be removed from the stack afterwards.

## Not yet covered

- The Android TV app on an emulator. Scripted checks on the emulator need a runner with hardware virtualisation (KVM), which a container on most servers does not have. They are run by hand for now, as `CLAUDE.md` describes.
- The Windows installer and the Linux packages. `scripts/package.sh` builds and publishes them from the developer's computers.
