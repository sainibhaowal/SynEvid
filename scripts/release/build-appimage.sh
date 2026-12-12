#!/usr/bin/env bash
#
# build-appimage.sh — Package a built SynEvid binary into a .AppImage.
#
# Usage:
#   bash scripts/build-appimage.sh <binary> <version> <arch> <out_file>
#
# arch must be x86_64 or aarch64 (matches appimagetool asset names and uname -m).
set -euo pipefail

BIN="$1"
VERSION="$2"
ARCH="$3"
OUT="$4"

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"

WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

APPDIR="$WORK/synevid.AppDir"
mkdir -p "$APPDIR/usr/bin"
mkdir -p "$APPDIR/usr/share/applications"
mkdir -p "$APPDIR/usr/share/icons/hicolor/256x256/apps"

cp "$BIN" "$APPDIR/usr/bin/autopsy"
chmod 0755 "$APPDIR/usr/bin/autopsy"

if [ -f "$REPO_ROOT/assets/logo.png" ]; then
  cp "$REPO_ROOT/assets/logo.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/synevid.png"
fi

cat > "$APPDIR/synevid.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=SynEvid
Comment=Offline, deterministic software verification and blast-radius engine
Exec=autopsy
Icon=synevid
Categories=Development;
Terminal=false
EOF
cp "$APPDIR/synevid.desktop" "$APPDIR/usr/share/applications/synevid.desktop"

cd "$WORK"
curl -fSL -o appimagetool \
  "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-${ARCH}.AppImage"
chmod +x appimagetool

# --appimage-extract-and-run avoids requiring FUSE on CI runners
ARCH="$ARCH" ./appimagetool --appimage-extract-and-run "$APPDIR" "$OUT"

echo "Built $OUT"
