#!/usr/bin/env bash
set -euo pipefail

project_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
binary=${1:-"$project_dir/target/release/pikpak-rust"}
version=$(awk -F'"' '/^version = / { print $2; exit }' "$project_dir/Cargo.toml")
destination=${2:-"$project_dir/target/pikpak-rust_${version}_amd64.deb"}
if [[ ! -x "$binary" ]] || [[ $(dpkg --print-architecture) != amd64 ]]; then
    printf '%s\n' 'Build the Rust binary on Ubuntu amd64 before packaging.' >&2
    exit 1
fi

stage=$(mktemp -d)
trap 'find "$stage" -depth -delete' EXIT
install -Dm755 "$binary" "$stage/usr/bin/pikpak-rust"
install -Dm644 "$project_dir/assets/pikpak.png" "$stage/usr/share/icons/hicolor/256x256/apps/io.github.PikPakMedia.Rust.png"
install -d "$stage/usr/share/applications" "$stage/DEBIAN" "$(dirname -- "$destination")"
cat > "$stage/usr/share/applications/io.github.PikPakMedia.Rust.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=PikPak Rust
Comment=Manage PikPak files and cloud downloads, preview and play media
Exec=pikpak-rust %u
MimeType=x-scheme-handler/magnet;application/x-bittorrent;
Icon=io.github.PikPakMedia.Rust
StartupWMClass=io.github.PikPakMedia.Rust
Terminal=false
Categories=AudioVideo;Player;
StartupNotify=true
EOF
cat > "$stage/DEBIAN/control" <<EOF
Package: pikpak-rust
Replaces: pikpak-media-rust
Conflicts: pikpak-media-rust
Version: $version
Section: video
Priority: optional
Architecture: amd64
Maintainer: PikPak Rust for Ubuntu contributors
Depends: libc6, libgcc-s1, libfontconfig1, libglib2.0-0t64, libwayland-client0, libxkbcommon0, libgstreamer1.0-0, libgstreamer-plugins-base1.0-0, gstreamer1.0-plugins-good, gstreamer1.0-plugins-bad, gstreamer1.0-libav, glib-networking, ca-certificates, ffmpeg, libnotify-bin
Recommends: xdg-desktop-portal | zenity
Description: Unofficial native PikPak client for Ubuntu
 Manage files, cloud downloads, shares and the recycle bin. Preview and play
 media in the desktop window. Requires the official PikPak CLI for account access.
EOF
desktop-file-validate "$stage/usr/share/applications/io.github.PikPakMedia.Rust.desktop"
dpkg-deb --root-owner-group --build "$stage" "$destination"
