#!/usr/bin/env bash
# Host-only interoperability tests. No FFmpeg dependency in the OS or SDK.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
tmp=$(mktemp -d)
trap 'rm -rf -- "$tmp"' EXIT
cd "$tmp"
python3 - <<'PY'
import struct
n = 32 * 32
def u16(p): return struct.pack("<" + "H" * len(p), *p)
with open("422.yuv", "wb") as file:
    file.write(u16([502] * n + [512] * n))
with open("4444.yuv", "wb") as file:
    file.write(u16([502] * n + [512] * 2*n + ([0]*16 + [1023]*16)*32))
with open("420.yuv", "wb") as file:
    file.write(bytes([126] * n + [128] * (n//2)))
with open("float.gbr", "wb") as file:
    file.write(struct.pack("<" + "f" * 4*n, *([-0.5]*n + [0.125]*n + [8.125]*n + [0.3125]*n)))
PY
ff=( "${FFMPEG:-ffmpeg}" -hide_banner -loglevel error -nostdin -filter_threads 1 -filter_complex_threads 1 )
"${ff[@]}" -f rawvideo -pix_fmt yuv422p10le -s 32x32 -i 422.yuv -threads 1 -c:v libx264 -qp 0 avc.mp4
"${ff[@]}" -f rawvideo -pix_fmt yuv422p10le -s 32x32 -i 422.yuv -threads 1 -c:v libx265 \
    -x265-params 'lossless=1:pools=none:frame-threads=1:log-level=error' hevc.mp4
"${ff[@]}" -f rawvideo -pix_fmt yuva444p10le -s 32x32 -i 4444.yuv -threads 1 -c:v prores_ks \
    -profile:v 4 -alpha_bits 16 4444.mov
"${ff[@]}" -f rawvideo -pix_fmt yuv420p -s 32x32 -i 420.yuv -threads 1 -c:v ffv1 lossless.mkv
"${ff[@]}" -f rawvideo -pix_fmt yuv420p -s 32x32 -i 420.yuv -threads 1 -c:v mpeg2video legacy.mpg
"${ff[@]}" -f rawvideo -pix_fmt gbrapf32le -s 32x32 -i float.gbr -threads 1 -c:v exr -format float rgba.exr
probe() {
    local file=$1 pix=$2 mode=$3
    # Ensure no color/resolution/bit-depth conversion hides a missing decoder profile.
    [[ "$("${FFPROBE:-ffprobe}" -v error -select_streams v:0 -show_entries stream=pix_fmt -of csv=p=0 "$file" | head -1 | tr -d ',')" == "$pix" ]]
    "${ff[@]}" -threads 1 -i "$file" -frames:v 1 -an -threads 1 -pix_fmt "+$pix" -f rawvideo - \
        | cargo run --quiet --locked --release --manifest-path "$root/Cargo.toml" --example reference_frames -- "$mode"
    printf 'Verified %s -> %s\n' "$file" "$pix"
}
probe avc.mp4 yuv422p10le 422
probe hevc.mp4 yuv422p10le 422
probe 4444.mov yuva444p12le 4444
probe lossless.mkv yuv420p 420
probe legacy.mpg yuv420p 420
probe rgba.exr gbrapf32le exr
"${ff[@]}" -f rawvideo -pix_fmt gbrapf32le -s 32x32 -i float.gbr -threads 1 -c:v exr -compression none -format half half.exr
for mode in zip1 zip16; do
    "${ff[@]}" -f rawvideo -pix_fmt gbrapf32le -s 32x32 -i float.gbr -threads 1 -c:v exr -compression "$mode" -format float "$mode.exr"
done
cargo run --quiet --locked --release --manifest-path "$root/Cargo.toml" --example reference_frames -- write-exr haiku.exr
probe haiku.exr gbrapf32le exr
for file in rgba.exr half.exr zip1.exr zip16.exr haiku.exr; do
    cargo run --quiet --locked --release --manifest-path "$root/Cargo.toml" --example reference_frames -- exr-file "$file"
done
