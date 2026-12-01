#!/usr/bin/env bash
# Builds the Linux packages into dist/: .deb, .rpm, AppImage, and Flatpak.
#
#   build-packages.sh                   compile, then build all four
#   build-packages.sh --only deb,rpm    build only these
#   build-packages.sh --no-build        reuse target/release/openiptv
#
# Needs: dpkg-dev and fakeroot (deb), rpm (rpm), curl (AppImage), flatpak-builder (Flatpak).
# A format whose tool is missing is skipped with the command to install it, and the
# script then exits non-zero.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../../../.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
stage=$(sed -n 's/^pub const STAGE: &str = "\(.*\)";/\1/p' "$root/crates/openiptv-core/src/about.rs" | tr '[:upper:]' '[:lower:]')
label="$version${stage:+-$stage}"
binary="$root/target/release/openiptv"
dist="$root/dist"
work="$root/target/packaging"
icon="$root/assets/home_icons/OpenIPTV_shortcut_icon.svg"
summary="Open-source IPTV player for your own playlists"
flatpak_id=org.openiptv.Player
multiarch=/usr/lib/x86_64-linux-gnu

# The AppImage tools, pinned so that a rebuild uses what was tested.
linuxdeploy_url=https://github.com/linuxdeploy/linuxdeploy/releases/download/1-alpha-20251107-1/linuxdeploy-x86_64.AppImage
linuxdeploy_sha256=c20cd71e3a4e3b80c3483cef793cda3f4e990aca14014d23c544ca3ce1270b4d
appimagetool_url=https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
appimagetool_sha256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0

# What video playback needs, all under the LGPL. gst-libav is left out on purpose: distro
# FFmpeg builds are often GPL and include patented codecs, which this package should not
# redistribute. The AppImage uses the system's copy if there is one (see AppRun below).
gst_plugins="app audioconvert audioparsers audioresample autodetect coreelements gio isomp4
 matroska mpegpsdemux mpegtsdemux ogg opengl opus playback pulseaudio rawparse theora
 typefindfunctions videoconvertscale videofilter videoparsersbad vorbis volume wavparse"

formats=deb,rpm,appimage,flatpak
compile=yes
while [ $# -gt 0 ]; do
    case "$1" in
        --only) formats=$2; shift 2 ;;
        --no-build) compile=no; shift ;;
        *) sed -n '2,11s/^# \{0,1\}//p' "$0"; exit 2 ;;
    esac
done

failed=()
missing() { # format, tool, install hint
    echo "Skipping $1: $2 is not installed. Install it with: $3" >&2
    failed+=("$1")
}

have() { command -v "$1" >/dev/null; }

prepare_binary() {
    if [ "$compile" = yes ]; then
        (cd "$root" && cargo build --release -p openiptv-desktop)
    fi
    [ -x "$binary" ] || { echo "No $binary. Run without --no-build." >&2; exit 1; }
    # CLAUDE.md: the dev-mcp feature must never ship.
    if grep -aqE 'dev MCP server|OPENIPTV_MCP_PORT' "$binary"; then
        echo "$binary contains dev-mcp code. Build it without that feature." >&2
        exit 1
    fi
    rm -rf "$work/stage"
    mkdir -p "$work/stage" "$dist"
    cp "$binary" "$work/stage/openiptv"
    strip "$work/stage/openiptv"
    cp "$icon" "$work/stage/openiptv.svg"
    cp "$here/openiptv.desktop" "$here/$flatpak_id.metainfo.xml" "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$work/stage/"
}

# The same files a system package puts under /usr.
install_tree() { # destination root
    local stage="$work/stage"
    install -Dm755 "$stage/openiptv" "$1/usr/bin/openiptv"
    install -Dm644 "$stage/openiptv.desktop" "$1/usr/share/applications/openiptv.desktop"
    install -Dm644 "$stage/openiptv.svg" "$1/usr/share/icons/hicolor/scalable/apps/openiptv.svg"
}

build_deb() {
    have dpkg-shlibdeps || { missing deb dpkg-shlibdeps "sudo apt install dpkg-dev"; return; }
    have fakeroot || { missing deb fakeroot "sudo apt install fakeroot"; return; }
    local tree="$work/deb/tree" depends
    rm -rf "$work/deb"
    mkdir -p "$tree/DEBIAN" "$work/deb/debian"
    install_tree "$tree"
    install -Dm644 "$work/stage/LICENSE-MIT" "$tree/usr/share/doc/openiptv/LICENSE-MIT"
    install -Dm644 "$work/stage/LICENSE-APACHE" "$tree/usr/share/doc/openiptv/LICENSE-APACHE"
    # dpkg-shlibdeps insists on a control file in the folder it runs from.
    echo "Source: openiptv" > "$work/deb/debian/control"
    depends=$(cd "$work/deb" && dpkg-shlibdeps -O "$tree/usr/bin/openiptv" 2>/dev/null | sed -n 's/^shlibs:Depends=//p')
    cat > "$tree/DEBIAN/control" <<CONTROL
Package: openiptv
Version: $version
Architecture: amd64
Maintainer: OpenIPTV contributors <noreply@openiptv.invalid>
Section: video
Priority: optional
Depends: $depends, gstreamer1.0-plugins-base, gstreamer1.0-plugins-good, gstreamer1.0-plugins-bad
Recommends: gstreamer1.0-libav
Description: $summary
 Plays Xtream and M3U playlists you are allowed to use. It has no paywall,
 trial, or license key, and it comes with no channels.
CONTROL
    chmod 755 "$tree"
    fakeroot dpkg-deb --build "$tree" "$dist/OpenIPTV-$label-amd64.deb" >/dev/null
    echo "Built $dist/OpenIPTV-$label-amd64.deb"
}

build_rpm() {
    have rpmbuild || { missing rpm rpmbuild "sudo apt install rpm"; return; }
    local top="$work/rpm"
    rm -rf "$top"
    mkdir -p "$top/SPECS"
    # rpmbuild works out the library requirements by soname, which holds across distros,
    # whose package names differ.
    cat > "$top/SPECS/openiptv.spec" <<SPEC
%global debug_package %{nil}
%global __strip /bin/true
Name: openiptv
Version: $version
Release: 1
Summary: $summary
License: MIT OR Apache-2.0
BuildArch: x86_64
Recommends: gstreamer1-plugins-good
Recommends: gstreamer1-plugins-bad-free
Recommends: gstreamer1-libav

%description
Plays Xtream and M3U playlists you are allowed to use. It has no paywall, trial,
or license key, and it comes with no channels.

%install
install -Dm755 "$work/stage/openiptv" %{buildroot}/usr/bin/openiptv
install -Dm644 "$work/stage/openiptv.desktop" %{buildroot}/usr/share/applications/openiptv.desktop
install -Dm644 "$work/stage/openiptv.svg" %{buildroot}/usr/share/icons/hicolor/scalable/apps/openiptv.svg
install -Dm644 "$work/stage/LICENSE-MIT" %{buildroot}/usr/share/licenses/openiptv/LICENSE-MIT
install -Dm644 "$work/stage/LICENSE-APACHE" %{buildroot}/usr/share/licenses/openiptv/LICENSE-APACHE

%files
/usr/bin/openiptv
/usr/share/applications/openiptv.desktop
/usr/share/icons/hicolor/scalable/apps/openiptv.svg
/usr/share/licenses/openiptv
SPEC
    rpmbuild -bb --quiet --define "_topdir $top" --define "_rpmdir $top/out" --define "_build_id_links none" "$top/SPECS/openiptv.spec"
    cp "$top/out/x86_64/openiptv-$version-1.x86_64.rpm" "$dist/OpenIPTV-$label-x86_64.rpm"
    echo "Built $dist/OpenIPTV-$label-x86_64.rpm"
}

fetch_tool() { # url, sha256, destination
    if [ ! -x "$3" ] || ! echo "$2  $3" | sha256sum -c --status; then
        curl -fsSL -o "$3" "$1"
        echo "$2  $3" | sha256sum -c --status || { echo "Checksum mismatch for $1" >&2; rm -f "$3"; return 1; }
        chmod +x "$3"
    fi
}

build_appimage() {
    have curl || { missing appimage curl "sudo apt install curl"; return; }
    [ -e "$multiarch/webkit2gtk-4.1/WebKitWebProcess" ] || { missing appimage WebKitGTK "sudo apt install libwebkit2gtk-4.1-dev"; return; }
    [ -e "$multiarch/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner" ] || { missing appimage gst-plugin-scanner "sudo apt install gstreamer1.0-plugins-base"; return; }
    local tools="$work/tools" app="$work/AppDir" out="$dist/OpenIPTV-$label-x86_64.AppImage"
    mkdir -p "$tools"
    fetch_tool "$linuxdeploy_url" "$linuxdeploy_sha256" "$tools/linuxdeploy"
    fetch_tool "$appimagetool_url" "$appimagetool_sha256" "$tools/appimagetool"
    # Neither tool should need FUSE on the build machine.
    export APPIMAGE_EXTRACT_AND_RUN=1
    rm -rf "$app"
    install_tree "$app"

    local webkit="$app/usr/lib/x86_64-linux-gnu/webkit2gtk-4.1" deploy=() plugin
    mkdir -p "$webkit/injected-bundle" "$app/usr/lib/gstreamer-1.0" "$app/usr/libexec"
    cp "$multiarch/webkit2gtk-4.1/"WebKit*Process "$webkit/"
    cp "$multiarch/webkit2gtk-4.1/injected-bundle/"*.so "$webkit/injected-bundle/"
    cp "$multiarch/gstreamer1.0/gstreamer-1.0/gst-plugin-scanner" "$app/usr/libexec/"
    for plugin in $gst_plugins; do
        cp "$multiarch/gstreamer-1.0/libgst$plugin.so" "$app/usr/lib/gstreamer-1.0/"
    done
    for plugin in "$webkit"/WebKit*Process "$app/usr/libexec/gst-plugin-scanner"; do deploy+=(--executable "$plugin"); done
    for plugin in "$webkit"/injected-bundle/*.so "$app"/usr/lib/gstreamer-1.0/*.so; do deploy+=(--library "$plugin"); done
    # NO_STRIP: linuxdeploy's strip fails on newer ELF sections, and these are distro builds.
    NO_STRIP=1 "$tools/linuxdeploy" --appdir "$app" --executable "$app/usr/bin/openiptv" "${deploy[@]}" \
        --desktop-file "$app/usr/share/applications/openiptv.desktop" --icon-file "$app/usr/share/icons/hicolor/scalable/apps/openiptv.svg" >"$work/linuxdeploy.log" 2>&1 \
        || { tail -20 "$work/linuxdeploy.log" >&2; failed+=(appimage); return; }

    # WebKit finds its helper processes through a path compiled into the library, and
    # Ubuntu's build has no setting for it. Relative, because AppRun starts in usr/, and padded
    # with slashes to the same length, since a shorter string shifts the library and breaks it.
    local original="$multiarch/webkit2gtk-4.1" relative="lib/x86_64-linux-gnu/webkit2gtk-4.1"
    while [ ${#relative} -lt $((${#original} - 1)) ]; do relative="/$relative"; done
    relative=".$relative"
    [ ${#relative} -eq ${#original} ] \
        || { echo "Could not make WebKit's helper path the same length." >&2; failed+=(appimage); return; }
    sed -i "s|$multiarch/webkit2gtk-4.1|$relative|g" "$app"/usr/lib/libwebkit2gtk-4.1.so.0
    grep -aq "$relative" "$app"/usr/lib/libwebkit2gtk-4.1.so.0 \
        || { echo "Could not repoint WebKit's helper path, so the AppImage would not play video." >&2; failed+=(appimage); return; }

    rm -f "$app/AppRun"
    cat > "$app/AppRun" <<'APPRUN'
#!/bin/sh
here=$(dirname "$(readlink -f "$0")")
export LD_LIBRARY_PATH="$here/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export GST_PLUGIN_SCANNER_1_0="$here/usr/libexec/gst-plugin-scanner"
# The bundled plugins, then the system's, which is where H.264 and others come from.
export GST_PLUGIN_SYSTEM_PATH_1_0="$here/usr/lib/gstreamer-1.0:/usr/lib/x86_64-linux-gnu/gstreamer-1.0:/usr/lib64/gstreamer-1.0:/usr/lib/gstreamer-1.0"
export GST_REGISTRY_1_0="${XDG_CACHE_HOME:-$HOME/.cache}/openiptv/gstreamer-registry.bin"
mkdir -p "$(dirname "$GST_REGISTRY_1_0")"
cd "$here/usr" || exit 1
exec ./bin/openiptv "$@"
APPRUN
    chmod +x "$app/AppRun"
    ARCH=x86_64 "$tools/appimagetool" --no-appstream "$app" "$out" >"$work/appimagetool.log" 2>&1 \
        || { tail -20 "$work/appimagetool.log" >&2; failed+=(appimage); return; }
    echo "Built $out"
}

build_flatpak() {
    have flatpak-builder || { missing flatpak flatpak-builder "sudo apt install flatpak-builder"; return; }
    local dir="$work/flatpak" out="$dist/OpenIPTV-$label-x86_64.flatpak"
    rm -rf "$dir/stage" "$dir/repo"
    mkdir -p "$dir"
    cp -r "$work/stage" "$dir/stage"
    cp "$here/$flatpak_id.yml" "$dir/"
    flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    # Downloads the GNOME runtime and SDK for this user the first time, a few GB.
    (cd "$dir" && flatpak-builder --user --force-clean --install-deps-from=flathub --repo=repo build "$flatpak_id.yml") >"$work/flatpak.log" 2>&1 \
        || { tail -20 "$work/flatpak.log" >&2; failed+=(flatpak); return; }
    flatpak build-bundle "$dir/repo" "$out" "$flatpak_id" --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo
    echo "Built $out"
}

prepare_binary
for format in ${formats//,/ }; do
    case "$format" in
        deb) build_deb ;;
        rpm) build_rpm ;;
        appimage) build_appimage ;;
        flatpak) build_flatpak ;;
        *) echo "Unknown format: $format" >&2; failed+=("$format") ;;
    esac
done

if [ ${#failed[@]} -gt 0 ]; then
    echo "Not built: ${failed[*]}" >&2
    exit 1
fi
