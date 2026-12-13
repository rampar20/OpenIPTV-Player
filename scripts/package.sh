#!/usr/bin/env bash
# Builds the installable packages into dist/, named OpenIPTV-<version>-<stage>-<platform>.
#
#   scripts/package.sh                  everything this computer can build
#   scripts/package.sh --only apk       only these: windows, apk, hub, deb, appimage, flatpak, rpm
#   scripts/package.sh --publish        then add them to this version's Gitea and GitHub releases
#   scripts/package.sh --publish --notes notes.md
#                                       and use that file as the release's description, in
#                                       place of docs/releases/<version>.md
#   scripts/package.sh --no-build --publish
#                                       publish this version's files already in dist/, as
#                                       .github/workflows/release.yml does with what each
#                                       of GitHub's machines built
#   scripts/package.sh --from-github --publish
#                                       download this version's files from its GitHub release,
#                                       as the Release workflow built them, and publish them to
#                                       Gitea, so both releases carry the same files
#
# On Windows (run it in Git Bash) that means the installer, the APK, and the Sync Hub. On Linux
# it means the .deb, AppImage, Flatpak, APK, and Sync Hub. Publishing from each computer fills the
# same release. The hub in Docker builds from the project itself: see docs/SYNC_HUB.md.
#
# Android signing: the release key at ~/OpenIPTV-keys/openiptv-release.jks, outside the repository,
# made by scripts/release-key.ps1. Its password comes from OPENIPTV_KEYSTORE_PASS if set, else from
# Windows Credential Manager, or on Linux from ~/OpenIPTV-keys/keystore-pass (one line, chmod 600).
# OPENIPTV_KEYSTORE and OPENIPTV_KEY_ALIAS name another key. With no key at all the APK uses this
# computer's debug key, which is for testing only and cannot update an APK signed with the release key.
#
# Every release goes to Gitea and GitHub together. Gitea (origin) takes it with GITEA_TOKEN if set,
# else Git's saved login for origin; it needs a clean tree that is pushed, and will not reuse a
# version tagged on another commit, so raise the version in the workspace Cargo.toml first. The
# public repository on GitHub (OPENIPTV_GITHUB_REPO, rampar20/OpenIPTV-Player by default) has its
# own history: push the scrubbed public copy first, since its main branch must carry this version.
# GitHub goes through the gh command signed in with gh auth login. The first publish of a version
# creates its releases and tags; later ones add or replace files. Run where origin is GitHub, as in
# the Release workflow, only GitHub's release is made.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
dist="$root/dist"
work="$root/target/packaging"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
stage=$(sed -n 's/^pub const STAGE: &str = "\(.*\)";/\1/p' "$root/crates/openiptv-core/src/about.rs" | tr '[:upper:]' '[:lower:]')
label="$version${stage:+-$stage}"
tag="v$label"

# The installer tool, pinned so that a rebuild uses what was tested. Unpacked under target/,
# so nothing is installed on the computer.
nsis_url=https://sourceforge.net/projects/nsis/files/NSIS%203/3.11/nsis-3.11.zip/download
nsis_sha256=c7d27f780ddb6cffb4730138cd1591e841f4b7edb155856901cdf5f214394fa1

case "$(uname -s)" in
    MINGW* | MSYS* | CYGWIN*) windows=yes; formats=windows,apk,hub ;;
    *) windows=no; formats=deb,appimage,flatpak,apk,hub ;;
esac
publish=no
build=yes
from_github=no
notes=""
while [ $# -gt 0 ]; do
    case "$1" in
        --only) formats=$2; shift 2 ;;
        --publish) publish=yes; shift ;;
        --no-build) build=no; formats=""; shift ;;
        --from-github) build=no; from_github=yes; formats=""; shift ;;
        --notes) notes=$(cd "$(dirname "$2")" && pwd)/$(basename "$2"); shift 2 ;;
        *) sed -n '2,/^set /{/^#/s/^# \{0,1\}//p}' "$0"; exit 2 ;;
    esac
done

mkdir -p "$dist" "$work"
built=()
failed=()

no_dev_code() { # CLAUDE.md: the dev-mcp feature must never ship.
    [ -f "$1" ] || { echo "No $1: the build did not make it." >&2; exit 1; }
    if grep -aqE 'dev MCP server|OPENIPTV_MCP_PORT' "$1"; then
        echo "$1 contains dev-mcp code. Build it without that feature." >&2
        exit 1
    fi
}

build_windows() {
    if [ "$windows" = no ]; then
        echo "Skipping windows: it builds only on Windows." >&2
        failed+=(windows)
        return
    fi
    local target="$root/target/windows-package" exe tools="$work/tools/nsis-3.11" icon
    local out="$dist/OpenIPTV-$label-windows-x64-setup.exe"
    # A static C runtime, because a clean PC may not have the Visual C++ one. In its own
    # folder, because these flags would otherwise rebuild everything each time they change.
    # cargo is a Windows program, so it is given the folder as Windows writes it.
    (cd "$root" && RUSTFLAGS="-C target-feature=+crt-static" CARGO_TARGET_DIR="$(cygpath -w "$target")" cargo build --release -p openiptv-desktop)
    exe="$target/release/openiptv.exe"
    no_dev_code "$exe"
    if [ ! -x "$tools/makensis.exe" ]; then
        mkdir -p "$work/tools"
        curl -fsSL -o "$work/tools/nsis.zip" "$nsis_url"
        echo "$nsis_sha256 *$work/tools/nsis.zip" | sha256sum -c --status \
            || { echo "Checksum mismatch for $nsis_url" >&2; rm -f "$work/tools/nsis.zip"; failed+=(windows); return; }
        # GitHub's Windows runners dropped unzip from Git Bash, so Python's zipfile stands in.
        if command -v unzip >/dev/null; then
            unzip -q -o "$work/tools/nsis.zip" -d "$work/tools"
        else
            python -m zipfile -e "$(cygpath -w "$work/tools/nsis.zip")" "$(cygpath -w "$work/tools")"
        fi
    fi
    # The newest icon build.rs wrote: build/openiptv-desktop-<hash>/out before Rust 1.100,
    # build/openiptv-desktop/<hash>/out after.
    icon=$(find "$target/release/build" -path '*openiptv-desktop*' -name openiptv.ico -printf '%T@ %p\n' | sort -n | tail -1 | cut -d' ' -f2-)
    [ -n "$icon" ] || { echo "No icon from build.rs under $target/release/build." >&2; failed+=(windows); return; }
    MSYS_NO_PATHCONV=1 MSYS2_ARG_CONV_EXCL='*' "$tools/makensis.exe" -V2 \
        "-DLABEL=$label" "-DNUMBER=$version" \
        "-DEXE=$(cygpath -w "$exe")" "-DICON=$(cygpath -w "$icon")" \
        "-DROOT=$(cygpath -w "$root")" "-DOUT=$(cygpath -w "$out")" \
        "$(cygpath -w "$root/crates/openiptv-desktop/packaging/windows/openiptv.nsi")"
    built+=("$out")
}

android_sdk() {
    local sdk="${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}"
    if [ -z "$sdk" ] && [ -f "$root/android/local.properties" ]; then
        sdk=$(sed -n 's/^sdk\.dir=//p' "$root/android/local.properties" | tr -d '\r')
    fi
    echo "$sdk"
}

build_apk() {
    local sdk tools out="$dist/OpenIPTV-$label-android.apk" unsigned="$root/android/app/build/outputs/apk/release/app-release-unsigned.apk"
    sdk=$(android_sdk)
    if [ -z "$sdk" ] || [ ! -d "$sdk/build-tools" ]; then
        echo "Skipping apk: no Android SDK. Set sdk.dir in android/local.properties." >&2
        failed+=(apk)
        return
    fi
    tools="$sdk/build-tools/$(ls "$sdk/build-tools" | sort -V | tail -1)"
    if [ -z "${JAVA_HOME:-}" ] && [ "$windows" = yes ]; then
        export JAVA_HOME="C:/Program Files/Android/Android Studio/jbr"
    fi
    [ -n "${JAVA_HOME:-}" ] && export PATH="$JAVA_HOME/bin:$PATH"
    (cd "$root/android" && ./gradlew :app:assembleRelease -q)

    local release="$HOME/OpenIPTV-keys/openiptv-release.jks"
    local keystore alias pass
    if [ -n "${OPENIPTV_KEYSTORE:-}" ]; then
        keystore=$OPENIPTV_KEYSTORE
        alias=${OPENIPTV_KEY_ALIAS:-openiptv}
        pass=${OPENIPTV_KEYSTORE_PASS:-}
    elif [ -f "$release" ]; then
        keystore=$release
        alias=openiptv
        pass=${OPENIPTV_KEYSTORE_PASS:-}
        if [ -z "$pass" ] && [ "$windows" = yes ]; then
            pass=$(powershell -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$root/scripts/release-key.ps1")" get) || pass=""
        elif [ -z "$pass" ] && [ -r "$HOME/OpenIPTV-keys/keystore-pass" ]; then
            pass=$(tr -d '[:space:]' < "$HOME/OpenIPTV-keys/keystore-pass")
        fi
    else
        keystore="$HOME/.android/debug.keystore"
        alias=androiddebugkey
        pass=android
        echo "Signing the APK with the debug key, which is for testing only."
    fi
    if [ ! -f "$keystore" ] || [ -z "$pass" ]; then
        echo "Skipping apk: no key at $keystore, or no password for it." >&2
        failed+=(apk)
        return
    fi
    local suffix="" aligned="$work/aligned.apk"
    [ "$windows" = yes ] && suffix=.bat
    rm -f "$aligned" "$out"
    "$tools/zipalign"* -p 4 "$unsigned" "$aligned"
    # The password goes through the environment, so that it is not on a command line.
    KEY_PASS="$pass" "$tools/apksigner$suffix" sign --ks "$keystore" --ks-key-alias "$alias" \
        --ks-pass env:KEY_PASS --key-pass env:KEY_PASS --out "$out" "$aligned" 2>/dev/null
    "$tools/apksigner$suffix" verify "$out" 2>/dev/null
    rm -f "$out.idsig"
    built+=("$out")
}

# One program with the admin page inside it, for a computer that does not run Docker.
build_hub() {
    local platform=linux exe="" python="" candidate
    [ "$windows" = yes ] && { platform=windows; exe=.exe; }
    [ "$platform" = linux ] && platform="linux-$(uname -m)"
    local out="$dist/OpenIPTV-$label-sync-hub-$platform.zip" folder="$work/iptv-sync-hub"
    # Windows has a python3 that only offers to install Python, so each one has to prove itself.
    for candidate in python3 python; do
        if "$candidate" -c "" >/dev/null 2>&1; then
            python=$candidate
            break
        fi
    done
    if [ -z "$python" ]; then
        echo "Skipping hub: zipping it needs Python." >&2
        failed+=(hub)
        return
    fi
    (cd "$root" && cargo build --release --locked -p openiptv-sync-hub)
    rm -rf "$folder"
    mkdir -p "$folder"
    cp "${CARGO_TARGET_DIR:-$root/target}/release/iptv-sync-hub$exe" "$root/docs/SYNC_HUB.md" "$folder/"
    rm -f "$out"
    (cd "$work" && "$python" - "$(basename "$folder")" "$(cd "$dist" && pwd -W 2>/dev/null || pwd)/$(basename "$out")" <<'EOF'
import os, stat, sys, zipfile
folder, out = sys.argv[1:3]
with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as archive:
    for name in os.listdir(folder):
        entry = zipfile.ZipInfo.from_file(os.path.join(folder, name), os.path.join(folder, name))
        # A zip from Windows would otherwise lose the mark that lets it run elsewhere.
        if not name.endswith(".md"):
            entry.external_attr = (stat.S_IFREG | 0o755) << 16
        entry.compress_type = zipfile.ZIP_DEFLATED
        with open(os.path.join(folder, name), "rb") as data:
            archive.writestr(entry, data.read())
EOF
    )
    built+=("$out")
}

linux_formats=()
if [ "$from_github" = yes ]; then
    mkdir -p "$dist"
    gh release download "$tag" -R "${OPENIPTV_GITHUB_REPO:-rampar20/OpenIPTV-Player}" -D "$dist" --clobber -p "OpenIPTV-$label-*"
fi
if [ "$build" = no ]; then
    for file in "$dist"/OpenIPTV-"$label"-*; do
        [ -f "$file" ] && built+=("$file")
    done
fi
for format in ${formats//,/ }; do
    case "$format" in
        windows) build_windows ;;
        apk) build_apk ;;
        hub) build_hub ;;
        deb | appimage | flatpak | rpm) linux_formats+=("$format") ;;
        *) echo "Unknown format: $format" >&2; failed+=("$format") ;;
    esac
done
if [ ${#linux_formats[@]} -gt 0 ]; then
    if [ "$windows" = yes ]; then
        echo "Skipping ${linux_formats[*]}: these build only on Linux." >&2
        failed+=("${linux_formats[@]}")
    else
        joined=$(IFS=,; echo "${linux_formats[*]}")
        "$root/crates/openiptv-desktop/packaging/linux/build-packages.sh" --only "$joined" || failed+=("some of: $joined")
        for file in "$dist"/OpenIPTV-"$label"-*; do
            case "$file" in
                *.deb | *.AppImage | *.flatpak | *.rpm) built+=("$file") ;;
            esac
        done
    fi
fi

api_call() { # curl arguments. The login goes through a config on stdin, off the command line.
    printf '%s\n' "$login" | curl -fsS -K - "$@"
}

json_body() { # key value pairs. "true" and "false" stay JSON booleans.
    local python=python3
    python3 -c "" >/dev/null 2>&1 || python=python # Windows' python3 may only offer to install it.
    "$python" -c '
import json, sys
pairs = sys.argv[1:]
print(json.dumps({k: {"true": True, "false": False}.get(v, v) for k, v in zip(pairs[::2], pairs[1::2])}))' "$@"
}

gitea_login() {
    local host=$1 token="${GITEA_TOKEN:-}" user pass filled
    if [ -n "$token" ]; then
        login="header = \"Authorization: token $token\""
        return
    fi
    filled=$(printf 'protocol=https\nhost=%s\n\n' "$host" | git credential fill)
    user=$(printf '%s\n' "$filled" | sed -n 's/^username=//p')
    pass=$(printf '%s\n' "$filled" | sed -n 's/^password=//p')
    [ -n "$pass" ] || { echo "No login for $host. Set GITEA_TOKEN." >&2; exit 1; }
    pass=${pass//\\/\\\\}
    pass=${pass//\"/\\\"}
    login="user = \"$user:$pass\""
}

publish_release() {
    cd "$root"
    local repo=${OPENIPTV_GITHUB_REPO:-rampar20/OpenIPTV-Player} theirs gitea=yes
    # Every published build says what changed. Without --notes, the version's own notes file.
    given=$notes
    [ -n "$notes" ] || notes="$root/docs/releases/$version.md"
    if [ ! -s "$notes" ]; then
        echo "Not publishing: write what was added, changed, or removed in docs/releases/$version.md first." >&2
        exit 1
    fi
    if [ -n "$(git status --porcelain)" ]; then
        echo "Not publishing: the working tree has changes. Commit them first." >&2
        exit 1
    fi
    # The public repository's own checkout, as on GitHub's machines, has no Gitea.
    case "$(git remote get-url origin)" in *github.com*) gitea=no ;; esac
    if ! command -v gh >/dev/null 2>&1 || ! gh auth status >/dev/null 2>&1; then
        echo "Not publishing: install gh and run gh auth login first, since GitHub gets every release too." >&2
        exit 1
    fi
    theirs=$(gh api "repos/$repo/contents/Cargo.toml" -H 'Accept: application/vnd.github.raw' 2>/dev/null | sed -n 's/^version = "\(.*\)"/\1/p' | head -1 || true)
    if [ "$theirs" != "$version" ]; then
        echo "Not publishing: $repo's main is at ${theirs:-nothing}, not $version. Push the public copy first." >&2
        exit 1
    fi

    prerelease=true
    [ -n "$stage" ] || prerelease=false
    title="OpenIPTV Player $version${stage:+ $(printf '%s' "$stage" | sed 's/./\U&/')}"
    body="$(cat "$notes")

For testing. The Windows installer and the APK are not signed for public release, so Windows and Android may warn before installing."
    [ "$gitea" = no ] || publish_gitea
    # Files that came from GitHub's release are there already.
    [ "$from_github" = yes ] || publish_github "$repo"
}

publish_gitea() {
    git fetch -q origin --tags
    if [ "$(git rev-parse HEAD)" != "$(git rev-parse '@{upstream}')" ]; then
        echo "Not publishing: this commit is not the same as origin's. Pull or push first." >&2
        exit 1
    fi
    if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
        if [ "$(git rev-parse "$tag^{commit}")" != "$(git rev-parse HEAD)" ]; then
            echo "Not publishing: $tag is already on another commit. Raise the version in Cargo.toml." >&2
            exit 1
        fi
    else
        git tag -a "$tag" -m "OpenIPTV Player $label"
        git push -q origin "$tag"
    fi

    local remote host path base release assets name old id
    remote=$(git remote get-url origin)
    host=$(printf '%s' "$remote" | sed -E 's#^https?://([^/@]*@)?([^/]+)/.*#\2#')
    path=$(printf '%s' "$remote" | sed -E 's#^https?://[^/]+/##; s#\.git$##')
    base="https://$host/api/v1/repos/$path"
    gitea_login "$host"

    if ! release=$(api_call "$base/releases/tags/$tag" 2>/dev/null); then
        release=$(api_call -X POST -H 'Content-Type: application/json' "$base/releases" \
            -d "$(json_body tag_name "$tag" name "$title" prerelease "$prerelease" body "$body")")
        id=$(printf '%s' "$release" | grep -o '"id":[0-9]*' | head -1 | cut -d: -f2)
    else
        id=$(printf '%s' "$release" | grep -o '"id":[0-9]*' | head -1 | cut -d: -f2)
        # An existing release keeps its description unless new notes are given.
        [ -z "$given" ] || api_call -X PATCH -H 'Content-Type: application/json' "$base/releases/$id" \
            -d "$(json_body body "$body")" >/dev/null
    fi
    assets=$(api_call "$base/releases/$id/assets")
    for file in "${built[@]}"; do
        name=$(basename "$file")
        # Publishing the same version again replaces its file.
        old=$(printf '%s' "$assets" | tr '{' '\n' | grep "\"name\":\"$name\"" | grep -o '"id":[0-9]*' | head -1 | cut -d: -f2 || true)
        [ -z "$old" ] || api_call -X DELETE "$base/releases/$id/assets/$old" >/dev/null
        api_call -X POST -F "attachment=@$file" "$base/releases/$id/assets?name=$name" >/dev/null
        echo "Published $name"
    done
    echo "Gitea release: https://$host/$path/releases/tag/$tag"
}

publish_github() {
    local repo=$1
    if ! gh release view "$tag" -R "$repo" >/dev/null 2>&1; then
        local flags=(--target main --title "$title" --notes-file -)
        [ "$prerelease" = true ] && flags+=(--prerelease)
        printf '%s' "$body" | gh release create "$tag" -R "$repo" "${flags[@]}" >/dev/null
    elif [ -n "$given" ]; then
        # An existing release keeps its description unless new notes are given.
        printf '%s' "$body" | gh release edit "$tag" -R "$repo" --notes-file - >/dev/null
    fi
    # Publishing the same version again replaces its files.
    gh release upload "$tag" -R "$repo" --clobber "${built[@]}"
    echo "GitHub release: https://github.com/$repo/releases/tag/$tag"
}

for file in "${built[@]+"${built[@]}"}"; do
    echo "Built $file ($(du -h "$file" | cut -f1))"
done
if [ ${#failed[@]} -gt 0 ]; then
    echo "Not built: ${failed[*]}" >&2
fi
if [ "$publish" = yes ]; then
    if [ ${#built[@]} -eq 0 ]; then
        echo "Nothing to publish." >&2
        exit 1
    fi
    publish_release
fi
[ ${#failed[@]} -eq 0 ]
