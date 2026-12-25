#!/bin/sh
# Builds "target/Sample Space.app". It's signed for this Mac only: to give it to others, sign it with
# a Developer ID and have Apple notarise it. With --universal it runs on Apple Silicon and Intel; that
# needs both of rustup's targets, aarch64-apple-darwin and x86_64-apple-darwin.
set -eu
cd "$(dirname "$0")/.."
built=target/release/sample-space
if [ "${1:-}" = --universal ]; then
    cargo build --release --locked --target aarch64-apple-darwin --target x86_64-apple-darwin
    mkdir -p target/universal
    built=target/universal/sample-space
    lipo -create target/aarch64-apple-darwin/release/sample-space target/x86_64-apple-darwin/release/sample-space -output "$built"
else
    cargo build --release
fi
app="target/Sample Space.app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$built" "$app/Contents/MacOS/"

icons=$(mktemp -d)/icon.iconset
mkdir -p "$icons"
for size in 16 32 128 256 512; do
    sips -z $size $size assets/icon.png --out "$icons/icon_${size}x${size}.png" >/dev/null
    sips -z $((size * 2)) $((size * 2)) assets/icon.png --out "$icons/icon_${size}x${size}@2x.png" >/dev/null
done
iconutil -c icns "$icons" -o "$app/Contents/Resources/icon.icns"
rm -r "$(dirname "$icons")"

cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Sample Space</string>
    <key>CFBundleDisplayName</key><string>Sample Space</string>
    <key>CFBundleIdentifier</key><string>com.danmarkowal.sample-space</string>
    <key>CFBundleExecutable</key><string>sample-space</string>
    <key>CFBundleIconFile</key><string>icon</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>11.0</string>
    <key>LSApplicationCategoryType</key><string>public.app-category.music</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
codesign --force --sign - "$app"
echo "Built $app"
