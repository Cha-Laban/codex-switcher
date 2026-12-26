#!/usr/bin/env bash
# Usage: package-macos.sh <binary> <arm64|x86_64|universal> <version> <output-dir>
set -euo pipefail
bin="$1"; arch="$2"; version="$3"; out="$4"
[[ "$arch" =~ ^(arm64|x86_64|universal)$ && "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ -f "$bin" ]]
mkdir -p "$out"
out="$(cd "$out" && pwd)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
app="$stage/Codex Switcher.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$stage/icon.iconset"
install -m 755 "$bin" "$app/Contents/MacOS/codex-switcher"
for size in 16 32 128 256 512; do
  sips -z "$size" "$size" assets/icon.png --out "$stage/icon.iconset/icon_${size}x${size}.png" >/dev/null
  twice=$((size * 2))
  sips -z "$twice" "$twice" assets/icon.png --out "$stage/icon.iconset/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$stage/icon.iconset" -o "$app/Contents/Resources/AppIcon.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>codex-switcher</string>
<key>CFBundleIdentifier</key><string>com.cha-laban.codex-switcher</string>
<key>CFBundleName</key><string>Codex Switcher</string>
<key>CFBundleDisplayName</key><string>Codex Switcher</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>$version</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleIconFile</key><string>AppIcon</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>LSUIElement</key><true/>
<key>NSHighResolutionCapable</key><true/>
<key>NSAppleEventsUsageDescription</key><string>Quit your selected Codex desktop app before switching local accounts.</string>
</dict></plist>
PLIST
plutil -lint "$app/Contents/Info.plist"
codesign --force --sign - "$app"
codesign --verify --strict "$app"
if [[ "$arch" == universal ]]; then
  lipo "$app/Contents/MacOS/codex-switcher" -verify_arch arm64 x86_64
else
  lipo "$app/Contents/MacOS/codex-switcher" -verify_arch "$arch"
fi
prefix="Codex-Switcher-v$version-macos-$arch"
ditto -c -k --sequesterRsrc --keepParent "$app" "$out/$prefix.zip"
mkdir "$stage/disk"
mv "$app" "$stage/disk/"
ln -s /Applications "$stage/disk/Applications"
hdiutil create -volname "Codex Switcher" -srcfolder "$stage/disk" -format UDZO -ov "$out/$prefix.dmg"
hdiutil verify "$out/$prefix.dmg"
unzip -tq "$out/$prefix.zip"
