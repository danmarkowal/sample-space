#!/bin/sh
# Builds the app and puts it in the Applications folder, in place of the version that's there.
# A copy that's open keeps running; it's the new version once it's quit and opened again.
# Another folder can be given: scripts/install-macos.sh ~/Applications
set -eu
cd "$(dirname "$0")/.."
folder=${1:-/Applications}
built="target/Sample Space.app"
installed="$folder/Sample Space.app"
name=com.danmarkowal.sample-space

if [ -e "$installed" ]; then
    there=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$installed/Contents/Info.plist" 2>/dev/null || true)
    if [ "$there" != "$name" ]; then
        echo "\"$installed\" is another app, so it was left alone" >&2
        exit 1
    fi
fi
scripts/bundle-macos.sh

# Copied next to it first, so there's never half an app.
new=$(mktemp -d "$folder/.sample-space.XXXXXX")
trap 'rm -rf "$new"' EXIT
ditto "$built" "$new/Sample Space.app"
codesign --verify --strict "$new/Sample Space.app"
if [ -e "$installed" ]; then
    mv "$installed" "$new/old.app"
fi
if ! mv "$new/Sample Space.app" "$installed"; then
    [ ! -e "$new/old.app" ] || mv "$new/old.app" "$installed"
    exit 1
fi

# Spotlight and the Dock should find this one, not the one in the build folder.
register=/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister
"$register" -u "$PWD/$built" >/dev/null 2>&1 || true
"$register" -f "$installed" >/dev/null 2>&1 || true

echo "Installed $installed"
if pgrep -x sample-space >/dev/null; then
    echo "Sample Space is open. Quit it and open it again for the new version"
fi
