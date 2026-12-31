#!/bin/bash
# Rebuild the checked-in app icon after editing AppIcon.svg (requires librsvg).
set -euo pipefail
cd "$(dirname "$0")/.."
icons=target/AppIcon.iconset
mkdir -p "$icons"
for size in 16 32 128 256 512; do
    rsvg-convert --width "$size" resources/AppIcon.svg -o "$icons/icon_${size}x${size}.png"
    rsvg-convert --width "$((size * 2))" resources/AppIcon.svg -o "$icons/icon_${size}x${size}@2x.png"
done
install -m 644 "$icons/icon_32x32@2x.png" tests/fixtures/clipboard.png
iconutil --convert icns --output resources/AppIcon.icns "$icons"
