# Automatic checks

Every push and pull request runs `.github/workflows/ci.yml` on GitHub Actions:

- **rust**: `cargo clippy` over the workspace with warnings as errors, `cargo test --workspace`, and a release build of the desktop app that fails if it contains the `dev-mcp` testing code.
- **android**: the Android TV app's debug build, which also compiles the Rust library for the three Android CPU types and generates its Kotlin bindings.

The results show on the commit and under the repository's **Actions** tab. A first run takes about half an hour while it downloads the toolchains; later runs reuse the cache.

Formatting is not checked: the code is not kept in rustfmt's style, and adopting it would rewrite most files at once.

## Where they run

GitHub runs the jobs on its own servers, free for a public repository, so there is nothing to host or remember: every push starts them. A failed run shows a red cross beside the commit, and GitHub emails the person who pushed. Re-run a workflow from the Actions tab.

## Releases

`.github/workflows/release.yml` builds every release file on GitHub's machines and publishes them to the version's GitHub release: the Windows installer and Sync Hub on Windows, the `.deb`, AppImage, Flatpak, and Sync Hub on Ubuntu 24.04, and the signed APK. Each machine runs `scripts/package.sh` for its part, and a last job puts them together with `scripts/package.sh --no-build --publish`.

To release:

1. Raise the version in the workspace `Cargo.toml`, and write `docs/releases/<version>.md`.
2. Commit and push to `main`.
3. Push the version's tag, such as `git tag v0.2.2-alpha && git push origin v0.2.2-alpha`, or open the **Actions** tab, choose **Release**, then **Run workflow**.
4. Once it has published, put the same files on the private Gitea release too with `scripts/package.sh --from-github --publish`, run from the Gitea checkout. Every release goes to both.

It refuses to run without the release notes, or when the tag does not match `Cargo.toml`. Running it again for the same version replaces the files. A full run takes about half an hour.

### The release key

The APK is signed with the release key, kept as two encrypted repository secrets that no log shows. Set them once, from the computer that has the key, with `gh` signed in (in Git Bash on Windows):

```bash
base64 -w0 ~/OpenIPTV-keys/openiptv-release.jks | gh secret set OPENIPTV_KEYSTORE_BASE64 -R rampar20/OpenIPTV-Player
# The password, from the file on Linux:
tr -d '[:space:]' < ~/OpenIPTV-keys/keystore-pass | gh secret set OPENIPTV_KEYSTORE_PASS -R rampar20/OpenIPTV-Player
# or from Windows Credential Manager:
powershell -NoProfile -File scripts/release-key.ps1 get | tr -d '[:space:]' | gh secret set OPENIPTV_KEYSTORE_PASS -R rampar20/OpenIPTV-Player
```

Without them the Release workflow stops at the APK and publishes nothing. Keep the key's folder backed up off GitHub too: GitHub's secrets can be replaced but never read back.

## Not yet covered

- The Android TV app on an emulator. Scripted checks on the emulator need a runner with hardware virtualisation (KVM), which a container on most servers does not have. They are run by hand for now, as `CLAUDE.md` describes.
