#!/usr/bin/env bash
set -euo pipefail

project_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
binary=${1:-"$project_dir/target/release/pikpak-rust"}
data_dir=${XDG_DATA_HOME:-"$HOME/.local/share"}
app_dir=$data_dir/pikpak-media-rust
desktop_dir=$data_dir/applications

if [[ ! -x "$binary" ]]; then
    printf '%s\n' 'Build pikpak-rust with Cargo first or pass the compiled binary path.' >&2
    exit 1
fi

install -Dm755 "$binary" "$app_dir/pikpak-rust"
install -Dm755 "$project_dir/launch.sh" "$app_dir/launch.sh"
install -Dm644 "$project_dir/LICENSE" "$app_dir/LICENSE"
install -d "$desktop_dir"

install -Dm644 "$project_dir/assets/pikpak.png" "$data_dir/icons/hicolor/256x256/apps/io.github.PikPakMedia.Rust.png"

exec_path=${app_dir//\\/\\\\\\\\}
exec_path=${exec_path//\"/\\\\\"}
exec_path=${exec_path//\$/\\\\\$}
exec_path=${exec_path//\`/\\\\\`}
exec_path=${exec_path//%/%%}
cat > "$desktop_dir/io.github.PikPakMedia.Rust.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=PikPak Rust
Comment=Manage PikPak files and cloud downloads, preview and play media
Exec="$exec_path/launch.sh" %u
MimeType=x-scheme-handler/magnet;application/x-bittorrent;
Icon=io.github.PikPakMedia.Rust
StartupWMClass=io.github.PikPakMedia.Rust
Terminal=false
Categories=AudioVideo;Player;
StartupNotify=true
EOF
desktop-file-validate "$desktop_dir/io.github.PikPakMedia.Rust.desktop"
update-desktop-database "$desktop_dir"
xdg-mime default io.github.PikPakMedia.Rust.desktop x-scheme-handler/magnet
printf '%s\n' 'Installed PikPak Rust and registered it for magnet links in this Ubuntu account.'
