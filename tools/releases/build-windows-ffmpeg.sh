#!/usr/bin/env bash
set -euo pipefail

if [[ $# != 1 ]]; then
  echo "Usage: bash $0 OUTPUT_DIRECTORY" >&2
  exit 2
fi

origin=https://ffmpeg.org/releases
version=9.0.3
archive="ffmpeg-${version}.tar.xz"
source_hash=ca9648b3add91f598ae8fecdddc18d8e58adc210efff22fd14a3ed39664aa7da
script="$(realpath "${BASH_SOURCE[0]}")"
output="$(mkdir -p "$1" && cd "$1" && pwd)"
work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT

cd "$work"
curl --fail --location --retry 2 --silent --show-error --output "$archive" "$origin/$archive"
printf '%s  %s\n' "$source_hash" "$archive" | sha256sum --check
tar -xf "$archive"
cd "ffmpeg-$version"

# Resonance decodes local audio to floating-point PCM. Build the required audio
# readers without linking to third-party codecs or system multimedia libraries.
configure=(
  --arch=x86_64 --target-os=mingw32 --cross-prefix=x86_64-w64-mingw32-
  --enable-cross-compile --enable-static --disable-shared --enable-gpl
  --disable-autodetect --disable-doc --disable-ffplay --disable-avdevice
  --disable-debug --disable-network --disable-everything --extra-ldflags=-static
  --enable-protocol=file,pipe
  --enable-demuxer=aac,flac,matroska,mov,mp3,ogg,wav
  --enable-decoder=aac,aac_fixed,alac,flac,mp3,mp3float,opus,vorbis,pcm_f32le,pcm_f64le,pcm_s16le,pcm_s24le,pcm_s32le,pcm_u8
  --enable-encoder=pcm_f32le --enable-muxer=pcm_f32le
  --enable-filter=aformat,anull,aresample,atrim
)
./configure "${configure[@]}"
make -j "${FFMPEG_BUILD_JOBS:-2}" ffmpeg.exe ffprobe.exe

mkdir -p "$output/bin"
cp ffmpeg.exe ffprobe.exe "$output/bin/"
cp COPYING.GPLv2 COPYING.LGPLv2.1 "$output/"
cp "../$archive" "$output/"
cp "$script" "$output/build-windows-ffmpeg.sh"
{
  printf '%s\n' "Built from $origin/$archive (SHA-256: $source_hash)."
  printf './configure'
  printf ' %q' "${configure[@]}"
  printf '\n'
  x86_64-w64-mingw32-gcc --version | sed -n '1p'
  nasm -v
} > "$output/BUILD.txt"
