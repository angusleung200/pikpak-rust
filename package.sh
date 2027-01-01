#!/usr/bin/env bash
set -euo pipefail

project_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
binary=${1:-"$project_dir/target/release/pikpak-rust"}
version=$(awk -F'"' '/^version = / { print $2; exit }' "$project_dir/Cargo.toml")
architecture=$(dpkg --print-architecture)
destination=${2:-"$project_dir/target/pikpak-rust_${version}_${architecture}.deb"}
case "$architecture" in
    amd64) machine="Advanced Micro Devices X86-64" ;;
    arm64) machine="AArch64" ;;
    *) printf 'Unsupported Debian architecture: %s\n' "$architecture" >&2; exit 1 ;;
esac
if [[ ! -x "$binary" ]] || ! LC_ALL=C readelf -h "$binary" | grep -F "$machine" >/dev/null; then
    printf '%s\n' 'Build the native Rust binary for this Ubuntu host before packaging.' >&2
    exit 1
fi

stage=$(mktemp -d)
trap 'find "$stage" -depth -delete' EXIT
install -d "$stage/DEBIAN"
app="$stage/usr/lib/pikpak-rust"
install -Dm755 "$binary" "$app/pikpak-rust"
install -m755 "$project_dir/launch.sh" "$app/launch.sh"
install -d "$stage/usr/bin"
ln -s ../lib/pikpak-rust/launch.sh "$stage/usr/bin/pikpak-rust"
args=(linux --binary "$app/pikpak-rust" --dest "$app/runtime" --depends "$stage/depends")
if [[ -n ${PIKPAK_GST_PREFIX:-} ]]; then args+=(--sdk "$PIKPAK_GST_PREFIX"); fi
if [[ -n ${PIKPAK_UBUNTU26_DIR:-} ]]; then
    args+=(--ubuntu26 "$PIKPAK_UBUNTU26_DIR")
fi
LC_ALL=C python3 "$project_dir/packaging/bundle.py" "${args[@]}"
python3 "$project_dir/packaging/pikpak_cli.py" linux "$architecture" "$app"
depends=$(<"$stage/depends")
unlink "$stage/depends"
# Check the installed layout with an empty cache and no developer library paths.
mkdir -p "$stage/check"
env -u LD_LIBRARY_PATH XDG_CACHE_HOME="$stage/check" GST_PLUGIN_PATH_1_0=/nonexistent \
    GST_PLUGIN_SYSTEM_PATH_1_0=/nonexistent "$stage/usr/bin/pikpak-rust" --check-update-bundle "$version"
find "$stage/check" -depth -delete
install -Dm644 "$project_dir/LICENSE" "$stage/usr/share/doc/pikpak-rust/copyright"
install -Dm644 "$project_dir/assets/pikpak.png" "$stage/usr/share/icons/hicolor/256x256/apps/io.github.PikPakMedia.Rust.png"
install -Dm644 "$project_dir/assets/pikpak.svg" "$stage/usr/share/icons/hicolor/scalable/apps/io.github.PikPakMedia.Rust.svg"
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
Architecture: $architecture
Maintainer: PikPak Rust for Ubuntu contributors
Depends: $depends, libwayland-client0, libxkbcommon0, libxkbcommon-x11-0, libsoup-3.0-0, glib-networking, ca-certificates, ffmpeg, libnotify-bin, pkexec
Recommends: xdg-desktop-portal | zenity
Description: Unofficial native PikPak client for Ubuntu
 Manage files, cloud downloads, shares and the recycle bin. Preview and play
 media in the desktop window. Includes the official PikPak CLI for account access.
EOF
desktop-file-validate "$stage/usr/share/applications/io.github.PikPakMedia.Rust.desktop"
dpkg-deb --root-owner-group --build "$stage" "$destination"
