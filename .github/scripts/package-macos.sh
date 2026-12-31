#!/usr/bin/env bash
set -euo pipefail
arch=$1
version=$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
app="$stage/disk/PikPak Rust.app"
contents="$app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources" "$stage/AppIcon.iconset" dist
install -m 755 target/release/pikpak-rust "$contents/MacOS/pikpak-rust"
install -m 644 LICENSE "$contents/Resources/LICENSE"
binary="$contents/MacOS/pikpak-rust"
lipo "$binary" -verify_arch "$arch"
if [[ -n ${RUNNER_TEMP:-} ]]; then
    install -m644 "$RUNNER_TEMP/GStreamer-license.txt" "$contents/Resources/GStreamer-license.txt"
fi
sdk=/Library/Frameworks/GStreamer.framework/Versions/1.0
framework="$contents/Frameworks/GStreamer.framework"
python3 packaging/bundle.py macos --arch "$arch" --sdk "$sdk" \
    --dest "$framework/Versions/1.0" --binary "$binary"
install_name_tool -rpath "$sdk/lib" \
    '@executable_path/../Frameworks/GStreamer.framework/Versions/1.0/lib' "$binary"
codesign --force --sign - "$framework"
python3 packaging/pikpak_cli.py macos "$arch" "$contents"
helper="$contents/Helpers/pikpak"
lipo "$helper" -verify_arch "$arch"
# Preserve existing signatures and sign unsigned nested code before the app.
if ! codesign --display "$helper" 2>/dev/null; then
    codesign --sign - "$helper"
fi
codesign --verify --strict "$helper"
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=""
        if [[ $scale == 2 ]]; then suffix="@2x"; fi
        pixels=$((size * scale))
        sips -z "$pixels" "$pixels" assets/pikpak-1024.png --out "$stage/AppIcon.iconset/icon_${size}x${size}${suffix}.png" >/dev/null
    done
done
iconutil --convert icns "$stage/AppIcon.iconset" -o "$contents/Resources/AppIcon.icns"
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>io.github.PikPakMedia.Rust</string>
  <key>CFBundleName</key><string>PikPak Rust</string>
  <key>CFBundleExecutable</key><string>pikpak-rust</string>
  <key>CFBundleIconFile</key><string>AppIcon</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
# Detect leaked SDK references even when the SDK exists on the runner.
env -u DYLD_LIBRARY_PATH -u DYLD_FALLBACK_LIBRARY_PATH -u DYLD_FRAMEWORK_PATH \
    PATH=/usr/bin:/bin XDG_CACHE_HOME="$stage/check" DYLD_PRINT_LIBRARIES=1 \
    GST_PLUGIN_SYSTEM_PATH_1_0=/nonexistent GST_PLUGIN_SCANNER_1_0=/nonexistent \
    "$binary" --check-update-bundle "$version" 2>"$stage/loaded.log" || { cat "$stage/loaded.log"; exit 1; }
if grep -F '/Library/Frameworks/GStreamer.framework/' "$stage/loaded.log"; then
    echo 'The packaged application used the system SDK' >&2
    exit 1
fi
ln -s /Applications "$stage/disk/Applications"
image="dist/pikpak-rust-$version-macos-$arch.dmg"
hdiutil create -volname "PikPak Rust" -srcfolder "$stage/disk" -format UDZO -ov "$image"
hdiutil verify "$image"
PIKPAK_TEST_DMG="$PWD/$image" cargo test --release --locked packaged_dmg_can_replace_and_restore_an_installed_bundle -- --ignored
