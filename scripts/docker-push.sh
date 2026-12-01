#!/usr/bin/env bash
# Builds the IPTV-Sync Hub image and pushes it to a registry, so servers can pull it instead of
# building it. See docs/DOCKER.md.
#
#   scripts/docker-push.sh yourname/iptv-sync-hub            Docker Hub
#   scripts/docker-push.sh ghcr.io/owner/iptv-sync-hub       GitHub's registry
#   scripts/docker-push.sh gitea.example.com/owner/iptv-sync-hub   Gitea's registry
#   PLATFORMS=linux/amd64 scripts/docker-push.sh yourname/iptv-sync-hub
#
# Log in to the registry first (docker login). The image is tagged with the version in the
# workspace Cargo.toml and with "latest", for 64-bit Intel and AMD and for 64-bit ARM (a
# Raspberry Pi 4 or 5, most NAS boxes) unless PLATFORMS says otherwise. Building for the other
# kind of processor runs under emulation and takes much longer.
set -euo pipefail

image=${1:-}
if [[ -z $image || $image == -* ]]; then
    sed -n '2,13p' "$0" | sed 's/^# \{0,1\}//'
    exit 1
fi
platforms=${PLATFORMS:-linux/amd64,linux/arm64}
root=$(cd "$(dirname "$0")/.." && pwd)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)
if [[ -z $version ]]; then
    echo "No version found in $root/Cargo.toml." >&2
    exit 1
fi

if ! docker buildx version >/dev/null 2>&1; then
    echo "This needs Docker's buildx plugin, which Docker Desktop and docker-ce include." >&2
    exit 1
fi
# The default builder cannot push several platforms at once, so use one of our own.
if ! docker buildx inspect openiptv >/dev/null 2>&1; then
    docker buildx create --name openiptv --driver docker-container >/dev/null
fi

# A name whose first part has no dot or colon, and is not localhost, goes to Docker Hub.
first=${image%%/*}
if [[ $image == */* && ( $first == *.* || $first == *:* || $first == localhost ) ]]; then
    registry=$first
else
    registry="Docker Hub (to push elsewhere, start the name with the registry's host)"
fi
echo "Registry: $registry"
echo "Log in there first, the same way you run this (with sudo for both, or neither)."
echo "Building $image:$version and $image:latest for $platforms"
docker buildx build \
    --builder openiptv \
    --platform "$platforms" \
    --label "org.opencontainers.image.version=$version" \
    --tag "$image:$version" \
    --tag "$image:latest" \
    --push \
    "$root"
echo "Pushed. Servers can now use: image: $image:latest"
