# Automatic checks

Every push and pull request runs `.github/workflows/ci.yml` on GitHub Actions:

- **rust**: `cargo clippy` over the workspace with warnings as errors, `cargo test --workspace`, and a release build of the desktop app that fails if it contains the `dev-mcp` testing code.
- **android**: the Android TV app's debug build, which also compiles the Rust library for the three Android CPU types and generates its Kotlin bindings.

The results show on the commit and under the repository's **Actions** tab. A first run takes about half an hour while it downloads the toolchains; later runs reuse the cache.

Formatting is not checked: the code is not kept in rustfmt's style, and adopting it would rewrite most files at once.

## Where they run

GitHub runs the jobs on its own servers, free for a public repository, so there is nothing to host or remember: every push starts them. A failed run shows a red cross beside the commit, and GitHub emails the person who pushed. Re-run a workflow from the Actions tab.

## Not yet covered

- The Android TV app on an emulator. Scripted checks on the emulator need a runner with hardware virtualisation (KVM), which a container on most servers does not have. They are run by hand for now, as `CLAUDE.md` describes.
- The Windows installer and the Linux packages. `scripts/package.sh` builds and publishes them from the developer's computers.
