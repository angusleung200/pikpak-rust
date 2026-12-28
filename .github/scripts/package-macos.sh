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
lipo "$contents/MacOS/pikpak-rust" -verify_arch "$arch"
for size in 16 32 128 256 512; do
    for scale in 1 2; do
        suffix=""
        if [[ $scale == 2 ]]; then suffix="@2x"; fi
        pixels=$((size * scale))
        sips -z "$pixels" "$pixels" assets/pikpak.png --out "$stage/AppIcon.iconset/icon_${size}x${size}${suffix}.png" >/dev/null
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
codesign --verify --strict "$app"
env -u DYLD_LIBRARY_PATH -u DYLD_FALLBACK_LIBRARY_PATH "$contents/MacOS/pikpak-rust" --check-runtime
ln -s /Applications "$stage/disk/Applications"
image="dist/pikpak-rust-$version-macos-$arch.dmg"
hdiutil create -volname "PikPak Rust" -srcfolder "$stage/disk" -format UDZO -ov "$image"
hdiutil verify "$image"
