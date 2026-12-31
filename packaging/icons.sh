#!/usr/bin/env bash
# Regenerate the checked-in desktop assets after editing assets/pikpak.svg.
set -euo pipefail
cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../assets"
tmp=$(mktemp -d)
trap 'find "$tmp" -depth -delete' EXIT

sizes=(16 20 24 32 40 48 64 96 128 256)
inputs=()
maps=()
for i in "${!sizes[@]}"; do
    size=${sizes[i]}
    rsvg-convert -w "$size" -h "$size" pikpak.svg -o "$tmp/$size.png"
    inputs+=(-i "$tmp/$size.png")
    maps+=(-map "$i:v")
done
ffmpeg -nostdin -v error "${inputs[@]}" "${maps[@]}" -c:v copy "$tmp/pikpak.ico"
rsvg-convert -w 1024 -h 1024 pikpak.svg -o "$tmp/1024.png"
install -m 644 "$tmp/256.png" pikpak.png
install -m 644 "$tmp/1024.png" pikpak-1024.png
install -m 644 "$tmp/pikpak.ico" pikpak.ico
