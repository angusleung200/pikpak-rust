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

install -d "$app_dir"
stage=$(mktemp -d "$app_dir/.install.XXXXXXXX")
trap 'find "$stage" -depth -delete' EXIT
install -m755 "$binary" "$stage/pikpak-rust"
install -m755 "$project_dir/launch.sh" "$stage/launch.sh"
args=(linux --binary "$stage/pikpak-rust" --dest "$stage/runtime")
if [[ -n ${PIKPAK_GST_PREFIX:-} ]]; then args+=(--sdk "$PIKPAK_GST_PREFIX"); fi
LC_ALL=C python3 "$project_dir/packaging/bundle.py" "${args[@]}"
python3 "$project_dir/packaging/pikpak_cli.py" linux "$(uname -m)" "$stage"
XDG_CACHE_HOME="$stage/check" "$stage/launch.sh" --check-bundle
if [[ -e "$app_dir/runtime" ]]; then
    if [[ ! -f "$app_dir/runtime/gstreamer.manifest" || -L "$app_dir/runtime" ]]; then
        echo "Refusing to replace an unmanaged runtime directory." >&2
        exit 1
    fi
    mv -T "$app_dir/runtime" "$stage/previous"
fi
if ! mv -T "$stage/runtime" "$app_dir/runtime"; then
    if [[ -d "$stage/previous" ]]; then mv -T "$stage/previous" "$app_dir/runtime"; fi
    exit 1
fi
mv -fT "$stage/pikpak-rust" "$app_dir/pikpak-rust"
mv -fT "$stage/launch.sh" "$app_dir/launch.sh"
install -Dm644 "$project_dir/LICENSE" "$app_dir/LICENSE"
install -d "$desktop_dir"

install -Dm644 "$project_dir/assets/pikpak.png" "$data_dir/icons/hicolor/256x256/apps/io.github.PikPakMedia.Rust.png"
install -Dm644 "$project_dir/assets/pikpak.svg" "$data_dir/icons/hicolor/scalable/apps/io.github.PikPakMedia.Rust.svg"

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
