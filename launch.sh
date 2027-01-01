#!/usr/bin/env bash
set -euo pipefail

app_dir=$(dirname -- "$(readlink -f -- "${BASH_SOURCE[0]}")")
runtime="$app_dir/runtime"
unset PIKPAK_GST_UBUNTU26
# Select the same ABI as the package's base-files dependency clauses. Native
# builds from install.sh and single-release DEBs only have the default tree.
if [[ -d "$runtime/ubuntu-26.04" ]]; then
    base_version=$(/usr/bin/dpkg-query -W -f='${Version}' base-files)
    if /usr/bin/dpkg --compare-versions "$base_version" ge 14; then
        runtime="$runtime/ubuntu-26.04"
        export PIKPAK_GST_UBUNTU26=1
    fi
    if [[ ! -f "$runtime/gstreamer.manifest" ]]; then
        echo 'Incomplete PikPak Rust playback package.' >&2
        exit 1
    fi
fi
if [[ -f "$runtime/gstreamer.manifest" ]]; then
    export LD_LIBRARY_PATH="$runtime/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
elif [[ -d "$app_dir/gstreamer/plugins" ]]; then
    export GST_PLUGIN_PATH_1_0="$app_dir/gstreamer/plugins${GST_PLUGIN_PATH_1_0:+:$GST_PLUGIN_PATH_1_0}"
    export LD_LIBRARY_PATH="$app_dir/gstreamer/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
fi
exec "$app_dir/pikpak-rust" "$@"
