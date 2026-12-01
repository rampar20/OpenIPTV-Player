#!/usr/bin/env bash
# Builds openiptv-mobile for iPhone, iPad, and Apple TV, devices and simulators, into
# apple/Frameworks/OpenIPTVCore.xcframework, writes the Swift bindings and the version into
# apple/Generated, and makes the Xcode project. Runs on a Mac with Xcode. See docs/APPLE.md.
#
#   apple/build-rust.sh             release build, iOS and tvOS
#   PROFILE=debug apple/build-rust.sh
#   TVOS=0 apple/build-rust.sh      iOS only, without the nightly toolchain tvOS needs
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/.." && pwd)
profile=${PROFILE:-release}
tvos=${TVOS:-1}
if [[ $profile == release ]]; then flag=--release; dir=release; else flag=; dir=debug; fi

# The C parts of dependencies (ring) must target the same systems as the app.
export IPHONEOS_DEPLOYMENT_TARGET=17.0
export TVOS_DEPLOYMENT_TARGET=17.0

ios_targets=(aarch64-apple-ios aarch64-apple-ios-sim)
tvos_targets=(aarch64-apple-tvos aarch64-apple-tvos-sim)

cd "$root"
for target in "${ios_targets[@]}"; do
    echo "Building for $target"
    cargo rustc -p openiptv-mobile --lib --crate-type staticlib --target "$target" $flag
done
if [[ $tvos == 1 ]]; then
    # tvOS is a tier 3 target: Rust ships no standard library for it, so nightly builds one.
    for target in "${tvos_targets[@]}"; do
        echo "Building for $target"
        cargo +nightly rustc -Z build-std=std,panic_abort -p openiptv-mobile --lib --crate-type staticlib --target "$target" $flag
    done
fi

# The bindings come from a library built for this Mac, which carries the same interface.
echo "Writing the Swift bindings"
cargo build -q -p openiptv-mobile --lib
generated="$here/Generated"
rm -rf "$generated"
mkdir -p "$generated/swift" "$generated/include"
cargo run -q -p openiptv-mobile --features bindgen --bin uniffi-bindgen -- \
    generate --library "$root/target/debug/libopeniptv_mobile.dylib" \
    --language swift --no-format --out-dir "$generated/swift"
mv "$generated/swift/openiptv_mobileFFI.h" "$generated/include/"
mv "$generated/swift/openiptv_mobileFFI.modulemap" "$generated/include/module.modulemap"

# The same number as the desktop and Android, and Android's versionCode rule.
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)
IFS=. read -r major minor patch <<<"$version"
cat >"$generated/Version.xcconfig" <<EOF
MARKETING_VERSION = $version
CURRENT_PROJECT_VERSION = $((major * 1000000 + minor * 1000 + patch))
EOF

echo "Making OpenIPTVCore.xcframework"
framework="$here/Frameworks/OpenIPTVCore.xcframework"
rm -rf "$framework"
args=()
targets=("${ios_targets[@]}")
[[ $tvos == 1 ]] && targets+=("${tvos_targets[@]}")
for target in "${targets[@]}"; do
    args+=(-library "$root/target/$target/$dir/libopeniptv_mobile.a" -headers "$generated/include")
done
xcodebuild -create-xcframework "${args[@]}" -output "$framework"

if command -v xcodegen >/dev/null; then
    (cd "$here" && xcodegen generate)
    echo "Done. Open apple/OpenIPTV.xcodeproj in Xcode."
else
    echo "Done. Install XcodeGen (brew install xcodegen), then run: cd apple && xcodegen generate"
fi
