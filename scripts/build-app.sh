#!/bin/bash
# Build a movable, native macOS menu bar agent. No installation or launch.
set -euo pipefail
cd "$(dirname "$0")/.."
identity=${CODE_SIGN_IDENTITY:-}
if [[ -z "$identity" && -f .signing-identity ]]; then
    identity=$(<.signing-identity)
fi
if [[ -z "$identity" || "$identity" == "-" ]]; then
    echo 'Set CODE_SIGN_IDENTITY or save a signing certificate fingerprint in .signing-identity.' >&2
    exit 1
fi

cargo build --locked --release --target-dir target
app="target/release/Clipboard Keeper.app"
stage=$(mktemp -d "target/release/.package.XXXXXX")
cleanup_package() {
    if [[ -d "$stage/backup" && ! -e "$app" ]]; then
        mv "$stage/backup" "$app"
    fi
    rm -rf "$stage"
}
trap cleanup_package EXIT
contents="$stage/Clipboard Keeper.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 755 target/release/clipboard-keeper "$contents/MacOS/clipboard-keeper"
install -m 644 resources/Info.plist "$contents/Info.plist"
install -m 644 resources/AppIcon.icns "$contents/Resources/AppIcon.icns"
install -m 644 LICENSE "$contents/Resources/LICENSE"
plutil -lint resources/*.lproj/Localizable.strings
cp -R resources/*.lproj "$contents/Resources/"
plutil -lint "$contents/Info.plist"
codesign --force --sign "$identity" --options runtime --timestamp=none "$stage/Clipboard Keeper.app"
codesign --verify --strict --verbose=2 "$stage/Clipboard Keeper.app"
arch=$(lipo -archs "$contents/MacOS/clipboard-keeper")
archive="target/release/Clipboard-Keeper-$arch.zip"
ditto -c -k --norsrc --keepParent "$stage/Clipboard Keeper.app" "$stage/archive.zip"
if [[ -d "$app" ]]; then
    mv "$app" "$stage/backup"
fi
mv "$stage/Clipboard Keeper.app" "$app"
mv "$stage/archive.zip" "$archive"
printf '%s\n' "$PWD/$app" "$PWD/$archive"
