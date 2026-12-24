#!/bin/sh
# Baut dist/PixelFlop-<Version>-macos-universal.dmg.
#
# Ohne Angaben entsteht eine Ad-hoc-Signatur. Für die Verteilung ohne Gatekeeper-Hinweis:
#   MACOS_SIGN_IDENTITY  "Developer ID Application: …" (im Schlüsselbund vorhanden)
#   APPLE_ID, APPLE_TEAM_ID, APPLE_APP_PASSWORD  für die Notarisierung
set -eu
cd "$(dirname "$0")/../.."
v=$(packaging/version.sh)
export MACOSX_DEPLOYMENT_TARGET=11.0
targets=${TARGETS:-"aarch64-apple-darwin x86_64-apple-darwin"}
bins=
for t in $targets; do
  cargo build --release --locked -p pixelflop --target "$t"
  bins="$bins target/$t/release/pixelflop"
done

mkdir -p dist
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
app="$work/dmg/PixelFlop.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
# shellcheck disable=SC2086
lipo -create $bins -output "$app/Contents/MacOS/pixelflop"
sed "s/@VERSION@/$v/g" packaging/macos/Info.plist > "$app/Contents/Info.plist"
iconutil -c icns packaging/icons/PixelFlop.iconset -o "$app/Contents/Resources/PixelFlop.icns"
python3 packaging/licenses.py "$app/Contents/Resources/THIRD-PARTY-LICENSES.txt"

if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
  codesign --force --options runtime --timestamp --sign "$MACOS_SIGN_IDENTITY" "$app"
else
  codesign --force --sign - "$app"
fi
codesign --verify --deep --strict "$app"

ln -s /Applications "$work/dmg/Applications"
dmg="dist/PixelFlop-$v-macos-universal.dmg"
# Ein vorgelagertes Schreibimage braucht es nicht; einzelne Fehlversuche von hdiutil auf CI schon.
for try in 1 2 3; do
  hdiutil create -volname PixelFlop -srcfolder "$work/dmg" -fs HFS+ -format UDZO -ov "$dmg" && break
  [ "$try" = 3 ] && exit 1
  sleep 5
done
if [ -n "${MACOS_SIGN_IDENTITY:-}" ]; then
  codesign --force --timestamp --sign "$MACOS_SIGN_IDENTITY" "$dmg"
  if [ -n "${APPLE_ID:-}" ]; then
    xcrun notarytool submit "$dmg" --apple-id "$APPLE_ID" --team-id "$APPLE_TEAM_ID" --password "$APPLE_APP_PASSWORD" --wait
    xcrun stapler staple "$dmg"
  fi
fi
echo "$dmg"
