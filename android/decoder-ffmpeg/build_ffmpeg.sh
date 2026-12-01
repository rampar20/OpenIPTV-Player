#!/bin/bash
# Rebuilds the FFmpeg audio decoders in src/main/jniLibs. The result is committed, so
# building the app does not need this. Run it only to change FFmpeg or its decoders.
#
#   ./build_ffmpeg.sh <path to Android NDK>
#
# FFmpeg is configured without --enable-gpl or --enable-nonfree, which keeps it under the
# LGPL. It is linked into libffmpegJNI.so, a separate library that can be replaced. Works
# in Git Bash on Windows, and on Linux or macOS once HOST_TAG is set to match.
set -eu

NDK=$1
FFMPEG_VERSION=6.0
API=24
# Formats the Android decoders on many devices do not cover.
DECODERS="ac3 eac3 dca truehd mlp mp2 alac"
HOST_TAG=${HOST_TAG:-windows-x86_64}

HERE=$(cd "$(dirname "$0")" && pwd)
WORK=${WORK:-$HERE/build-ffmpeg}
TOOLS=$NDK/toolchains/llvm/prebuilt/$HOST_TAG/bin
export PATH="$TOOLS:$NDK/prebuilt/$HOST_TAG/bin:$PATH"

mkdir -p "$WORK/tmp"
cd "$WORK"
# FFmpeg's configure cannot use a Windows-style temp path.
export TMPDIR="$(pwd)/tmp"
if [ ! -d "ffmpeg-$FFMPEG_VERSION" ]; then
    curl -fsSL -o ffmpeg.tar.xz "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VERSION.tar.xz"
    tar xf ffmpeg.tar.xz
fi

enabled=""
for decoder in $DECODERS; do
    enabled="$enabled --enable-decoder=$decoder"
done

build() {
    abi=$1 arch=$2 cpu=$3 triple=$4
    # Built inside a copy of the source, because the NDK's make on Windows cannot read
    # the absolute paths an out-of-tree build writes into its makefiles.
    rm -rf "obj-$abi"
    cp -r "ffmpeg-$FFMPEG_VERSION" "obj-$abi"
    cd "obj-$abi"
    # shellcheck disable=SC2086
    ./configure \
        --enable-cross-compile \
        --target-os=android \
        --arch="$arch" \
        --cpu="$cpu" \
        --cc=clang \
        --cxx=clang++ \
        --ar=llvm-ar \
        --ranlib=llvm-ranlib \
        --nm=llvm-nm \
        --strip=llvm-strip \
        --extra-cflags="--target=$triple$API -fPIC -O2" \
        --extra-ldflags="--target=$triple$API" \
        --disable-asm \
        --enable-static \
        --disable-shared \
        --disable-doc \
        --disable-programs \
        --disable-everything \
        --disable-avdevice \
        --disable-avformat \
        --disable-swscale \
        --disable-postproc \
        --disable-avfilter \
        --disable-symver \
        --disable-autodetect \
        --disable-vulkan \
        --enable-swresample \
        $enabled
    make -j8

    dest=$HERE/src/main/jniLibs/$abi
    mkdir -p "$dest"
    clang++ --target="$triple$API" -std=c++17 -O2 -fPIC -shared -Wl,-Bsymbolic -Wl,-z,max-page-size=16384 \
        -idirafter . "$HERE/src/main/jni/ffmpeg_jni.cc" \
        -o "$dest/libffmpegJNI.so" \
        -Llibavcodec -Llibswresample -Llibavutil -lavcodec -lswresample -lavutil -lm -llog -static-libstdc++
    llvm-strip --strip-unneeded "$dest/libffmpegJNI.so"
    cd "$WORK"
}

build arm64-v8a aarch64 armv8-a aarch64-linux-android
build armeabi-v7a arm armv7-a armv7a-linux-androideabi
build x86_64 x86_64 x86-64 x86_64-linux-android
