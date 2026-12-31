#!/bin/bash
# Exercise real AppKit controls against synthetic history and a named pasteboard.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --locked --target-dir target
stage=$(mktemp -d "target/debug/.ui.XXXXXX")
trap 'rm -rf "$stage"' EXIT
contents="$stage/Clipboard Keeper Check.app/Contents"
mkdir -p "$contents/MacOS" "$contents/Resources"
install -m 755 target/debug/clipboard-keeper "$contents/MacOS/clipboard-keeper"
install -m 644 resources/Info.plist "$contents/Info.plist"
plutil -replace CFBundleIdentifier -string "io.github.ivan-mezentsev.clipboard-keeper.check" "$contents/Info.plist"
plutil -lint resources/*.lproj/Localizable.strings
cp -R resources/*.lproj "$contents/Resources/"
codesign --force --sign - "$contents/.."
"$contents/MacOS/clipboard-keeper" --check-ui -AppleLanguages "(\"${1:-en}\")" "${@:2}"
