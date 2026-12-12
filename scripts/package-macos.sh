#!/usr/bin/env bash
# Run on Linux with GNU tar, gzip and 7-Zip. No timestamps from the extraction host.
set -euo pipefail
export LC_ALL=C
dir="$(realpath "$1")"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
app='Bumble Shield Launcher.app'
for arch in arm64 x64; do
  name="$dir/bumble-shield-launcher-$arch"
  "${SEVENZIP:-7z}" x "-o$tmp/$arch" "$name.dmg" "Bumble Shield Launcher/$app/*" >/dev/null
  base="$tmp/$arch/Bumble Shield Launcher"
  test -f "$base/$app/Contents/Info.plist"
  test -z "$(find "$base/$app" ! -type d ! -type f -print -quit)"
  find "$base/$app" -type d -exec chmod 755 {} +
  find "$base/$app" -type f -exec chmod 644 {} +
  chmod 755 "$base/$app/Contents/MacOS/bumble-shield-launcher"
  tar --format=gnu --sort=name --mtime=@0 --owner=0 --group=0 --numeric-owner \
    -C "$base" -cf - "$app" | gzip -n -6 > "$name.app.tar.gz"
done
