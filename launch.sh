#!/usr/bin/env bash
set -euo pipefail

app_dir=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
if [[ -d "$app_dir/gstreamer/plugins" ]]; then
    export GST_PLUGIN_PATH_1_0="$app_dir/gstreamer/plugins${GST_PLUGIN_PATH_1_0:+:$GST_PLUGIN_PATH_1_0}"
    export LD_LIBRARY_PATH="$app_dir/gstreamer/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi
exec "$app_dir/pikpak-rust" "$@"
