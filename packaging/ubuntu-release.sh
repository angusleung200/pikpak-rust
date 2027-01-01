#!/usr/bin/env bash
# Build on Ubuntu 24.04 for the older glibc ABI. Use native containers on
# both architectures, without exposing the host filesystem to the containers.
set -euo pipefail
cd "$(dirname -- "${BASH_SOURCE[0]}")/.."

noble=ubuntu:24.04@sha256:541f4bc68ba6724c7bbf055e3f8e9fd1be134f690a5521a22e7904249ed82f09
resolute=ubuntu:26.04@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd
if [[ $(. /etc/os-release; echo "$ID:$VERSION_ID") != ubuntu:24.04 ]]; then
    echo 'Build the dual-release DEB on Ubuntu 24.04.' >&2
    exit 1
fi
arch=$(dpkg --print-architecture)
version=$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)
deb="target/pikpak-rust_${version}_${arch}.deb"
extra=$(mktemp -d)
trap 'find "$extra" -depth -delete' EXIT

# Run the same plug-in discovery and dpkg-shlibdeps on the newer release.
# Only the media tree is different. The executable and CLI are shared.
tar cf - packaging target/release/pikpak-rust |
    docker run --rm -i -w /build -e DEBIAN_FRONTEND=noninteractive "$resolute" bash -euc '
        tar xf -
        apt-get -o Acquire::Retries=3 update -qq >&2
        apt-get -o Acquire::Retries=3 install --no-install-recommends -y -qq \
            python3 dpkg-dev binutils gstreamer1.0-plugins-base gstreamer1.0-plugins-good \
            gstreamer1.0-plugins-bad gstreamer1.0-alsa gstreamer1.0-libav \
            libfontconfig1 glib-networking libsoup-3.0-0 libxkbcommon-x11-0 >&2
        dpkg --print-architecture > architecture
        python3 packaging/bundle.py linux --binary target/release/pikpak-rust \
            --dest runtime --depends depends >&2
        tar cf - runtime depends architecture
    ' | tar -C "$extra" -xf -
PIKPAK_UBUNTU26_DIR="$extra" bash package.sh

# Installing into clean images catches missing dependencies that are already
# present on the build runner. Exercise both the loader and the plug-in scanner.
for image in "$noble" "$resolute"; do
    docker run --rm -i -w /tmp -e DEBIAN_FRONTEND=noninteractive "$image" bash -euc '
        cat > pikpak-rust.deb
        apt-get -o Acquire::Retries=3 update -qq
        apt-get -o Acquire::Retries=3 install --no-install-recommends -y -qq ./pikpak-rust.deb
        pikpak-rust --check-update-bundle "$1"
        runtime=/usr/lib/pikpak-rust/runtime
        . /etc/os-release
        if [[ "$VERSION_ID" == 26.04 ]]; then runtime+=/ubuntu-26.04; fi
        # Verify decoding separately from discovery, using the same private tree.
        apt-get -o Acquire::Retries=3 install --no-install-recommends -y -qq gstreamer1.0-tools
        ffmpeg -nostdin -v error -f lavfi -i testsrc2=size=256x144:rate=18:d=1 -c:v libx264 -threads 2 clip.mp4
        LD_LIBRARY_PATH="$runtime/lib" GST_REGISTRY_1_0=/tmp/playback.bin GST_PLUGIN_PATH_1_0="" \
            GST_PLUGIN_SYSTEM_PATH_1_0="$runtime/lib/gstreamer-1.0" \
            GST_PLUGIN_SCANNER_1_0="$runtime/libexec/gstreamer-1.0/gst-plugin-scanner" \
            gst-launch-1.0 -q filesrc location=clip.mp4 ! qtdemux ! h264parse ! avdec_h264 ! videoconvert ! fakesink
        mv "$runtime/lib/gstreamer-1.0/libgstlibav.so" /tmp/omitted.so
        if XDG_CACHE_HOME=/tmp/negative pikpak-rust --check-bundle > /tmp/negative.log 2>&1; then
            echo "Wrong playback bundle selected on Ubuntu $VERSION_ID" >&2
            exit 1
        fi
        grep -q "Missing bundled element avdec_h264" /tmp/negative.log
        echo "DEB installation and decoder checks passed on Ubuntu $VERSION_ID"
    ' bash "$version" < "$deb"
done
