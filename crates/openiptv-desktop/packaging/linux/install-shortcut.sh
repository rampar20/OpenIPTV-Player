#!/bin/sh
# Adds OpenIPTV to the desktop's application menu for this user, with the shortcut icon.
# Run it after `cargo build --release -p openiptv-desktop`, from anywhere in the repository.
set -eu

root=$(cd "$(dirname "$0")/../../../.." && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}

mkdir -p "$data/applications" "$data/icons/hicolor/scalable/apps"
cp "$root/assets/home_icons/OpenIPTV_shortcut_icon.svg" "$data/icons/hicolor/scalable/apps/openiptv.svg"
cat > "$data/applications/openiptv.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=OpenIPTV
Comment=Bring your own playlist
Exec=$root/target/release/openiptv
Icon=openiptv
Categories=AudioVideo;Video;Player;TV;
Terminal=false
StartupWMClass=openiptv
EOF
