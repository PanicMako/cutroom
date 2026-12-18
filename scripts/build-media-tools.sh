#!/usr/bin/env bash
# Build the two standalone media utilities. Include the matching source archives
# and this recipe in the package. No Homebrew libraries or network protocols.
set -euo pipefail
export LC_ALL=C
if [[ $(uname -s) == Darwin ]]; then
    # Match the minimum version of the Apple silicon shell, even when
    # configure and the linker run on a newer macOS SDK.
    export MACOSX_DEPLOYMENT_TARGET="${MACOSX_DEPLOYMENT_TARGET:-11.0}"
fi
root="$(cd "$(dirname "$0")/.." && pwd)"
cache="$root/third_party/media-tools"
output="$root/dist/media-tools"
ffmpeg=9.0.3
x264=b35605ace3ddf7c1a5d67a2eb553f034aef41d55
jobs="${CUTROOM_JOBS:-$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)}"
mkdir -p "$cache" "$output/bin" "$output/sources"
build="$(mktemp -d)"
trap 'rm -rf "$build"' EXIT
cd "$build"
fetch_source() {
    local file="$cache/$1" hash="$2" url="$3"
    if [[ ! -e "$file" ]]; then
        curl --fail --silent --show-error --location --retry 3 --proto '=https' "$url" -o "$file.tmp"
        mv "$file.tmp" "$file"
    fi
    if command -v sha256sum >/dev/null; then
        printf '%s  %s\n' "$hash" "$file" | sha256sum -c -
    else
        printf '%s  %s\n' "$hash" "$file" | shasum -a 256 -c -
    fi
    tar -xf "$file"
    cp "$file" "$output/sources/"
}
fetch_source "ffmpeg-$ffmpeg.tar.xz" ca9648b3add91f598ae8fecdddc18d8e58adc210efff22fd14a3ed39664aa7da \
    "https://ffmpeg.org/releases/ffmpeg-$ffmpeg.tar.xz"
fetch_source "x264-$x264.tar.gz" cd71a7515b0e9a012e1ac9b1f8415bebcaf6fc97d4db32286642ac4c0fbe24f9 \
    "https://codeload.github.com/mirror/x264/tar.gz/$x264"
prefix="$build/install"
extra=()
suffix=
if [[ -n ${MSYSTEM:-} ]]; then
    suffix=.exe
    # The compiler targets Windows even though configure runs in an MSYS shell.
    export CC=clang CXX=clang++ AR=llvm-ar RANLIB=llvm-ranlib STRIP=llvm-strip
    extra+=(--target-os=mingw32 --cc=clang --cxx=clang++ --ld=clang --ar=llvm-ar
            --ranlib=llvm-ranlib --strip=llvm-strip --extra-ldflags=-static)
    if [[ $MSYSTEM == CLANGARM64 ]]; then
        extra+=(--arch=aarch64)
    else
        extra+=(--arch=x86_64)
    fi
fi
(
    cd "x264-$x264"
    ./configure --prefix="$prefix" --enable-static --disable-cli --enable-pic --disable-opencl
    make -j"$jobs" install
    cp COPYING "$output/sources/COPYING-x264"
)
(
    cd "ffmpeg-$ffmpeg"
    export PKG_CONFIG_PATH="$prefix/lib/pkgconfig"
    ./configure --prefix="$prefix" --disable-doc --disable-debug --disable-autodetect \
        --disable-ffplay --disable-network --disable-shared --enable-static --pkg-config-flags=--static \
        --enable-zlib --enable-gpl --enable-libx264 ${extra[@]+"${extra[@]}"}
    # On MinGW the makefile declares the executable targets with EXESUF.
    make -j"$jobs" "ffmpeg$suffix" "ffprobe$suffix"
    cp COPYING.GPLv2 "$output/sources/COPYING-FFmpeg"
    for tool in ffmpeg ffprobe; do
        ./"$tool$suffix" -version | sed -n '1p'
        cp "$tool$suffix" "$output/bin/"
    done
)
cp "$root/scripts/build-media-tools.sh" "$output/sources/"
