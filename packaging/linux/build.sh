#!/bin/sh
# Baut dist/PixelFlop-<Version>-linux-x86_64.AppImage und dist/pixelflop_<Version>_amd64.deb.
set -eu
cd "$(dirname "$0")/../.."
v=$(packaging/version.sh)
cargo build --release --locked -p pixelflop
mkdir -p dist
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Den amtlichen Dateityp für PSD kennt die Typdatenbank des Systems.
psd=$(awk -F: '$2 == "*.psd" { print $1; exit }' /usr/share/mime/globs 2>/dev/null || true)
sed "s|image/x-psd;|image/x-psd;${psd:+$psd;}|" packaging/linux/pixelflop.desktop > "$work/pixelflop.desktop"

# Gemeinsamer Dateibaum für beide Pakete
tree() {
  install -Dm755 target/release/pixelflop "$1/usr/bin/pixelflop"
  install -Dm644 "$work/pixelflop.desktop" "$1/usr/share/applications/pixelflop.desktop"
  install -Dm644 packaging/linux/pixelflop.xml "$1/usr/share/mime/packages/pixelflop.xml"
  for s in 16 24 32 48 64 128 256 512; do
    install -Dm644 "packaging/icons/$s.png" "$1/usr/share/icons/hicolor/${s}x$s/apps/pixelflop.png"
  done
  mkdir -p "$1/usr/share/doc/pixelflop"
  python3 packaging/licenses.py "$1/usr/share/doc/pixelflop/THIRD-PARTY-LICENSES.txt"
}

# Debian-Paket
deb="$work/deb"
tree "$deb"
mkdir -p "$deb/DEBIAN"
cat > "$deb/DEBIAN/control" <<CONTROL
Package: pixelflop
Version: $v
Architecture: amd64
Maintainer: jayjojayson <jayjojayson@users.noreply.github.com>
Installed-Size: $(du -sk "$deb/usr" | cut -f1)
Section: graphics
Priority: optional
Homepage: https://github.com/jayjojayson/PixelFlop
Depends: libc6 (>= 2.35), libgcc-s1, libx11-6, libx11-xcb1, libxcursor1, libxi6, libxrandr2, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0
Recommends: mesa-vulkan-drivers, libgl1, xdg-desktop-portal, fontconfig, libheif-examples, pkexec | policykit-1
Description: image editor with layers
 PixelFlop edits photos and graphics with layers, masks, adjustment layers,
 layer styles, filters, vector shapes and text.
CONTROL
dpkg-deb --root-owner-group --build "$deb" "dist/pixelflop_${v}_amd64.deb"

# AppImage: Werkzeug und Laufzeit sind auf feste Prüfsummen festgelegt.
get() {
  curl -fsSL --retry 3 -o "$2" "$1"
  echo "$3  $2" | sha256sum -c -
}
get https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage "$work/tool" ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
get https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 "$work/runtime" 2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
chmod +x "$work/tool"
dir="$work/PixelFlop.AppDir"
tree "$dir"
cp "$work/pixelflop.desktop" "$dir/"
cp packaging/icons/256.png "$dir/pixelflop.png"
ln -s pixelflop.png "$dir/.DirIcon"
ln -s usr/bin/pixelflop "$dir/AppRun"
ARCH=x86_64 "$work/tool" --appimage-extract-and-run --no-appstream --runtime-file "$work/runtime" "$dir" "dist/PixelFlop-$v-linux-x86_64.AppImage"
ls -l dist
