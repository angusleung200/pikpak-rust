#!/usr/bin/env bash
set -euo pipefail
version=1.28.10
sdk=/Library/Frameworks/GStreamer.framework/Versions/1.0
cd "$RUNNER_TEMP"
for kind in runtime devel; do
    if [[ $kind == runtime ]]; then
        file=gstreamer-1.0-$version-universal.pkg
        sha=aefcfc170d13fdefc88823bfd0705da5e6cf7d9e99fd4c6f97145777aa3a67b9
    else
        file=gstreamer-1.0-devel-$version-universal.pkg
        sha=1ba986f922cf2c939b4cf43492f683cb787c4aa8ef52b43b6239c6f6dc5c6a40
    fi
    curl --fail --location --retry 4 --silent --show-error --output "$file" \
        "https://gstreamer.freedesktop.org/data/pkg/osx/$version/$file"
    printf '%s  %s\n' "$sha" "$file" | shasum -a 256 -c -
    if [[ $kind == runtime ]]; then
        /usr/bin/tar -xOf "$file" Resources/license.txt > "$RUNNER_TEMP/GStreamer-license.txt"
        test -s "$RUNNER_TEMP/GStreamer-license.txt"
    fi
    sudo installer -pkg "$file" -target /
    rm "$file"
done
echo "$sdk/bin" >> "$GITHUB_PATH"
echo "PKG_CONFIG_PATH=$sdk/lib/pkgconfig" >> "$GITHUB_ENV"
export PATH="$sdk/bin:$PATH" PKG_CONFIG_PATH="$sdk/lib/pkgconfig"
pkg-config --modversion gio-2.0 gstreamer-app-1.0 gstreamer-video-1.0
