#!/usr/bin/env bash
# Run on the disposable Ubuntu runner with an empty Xvfb display.
set -euo pipefail
export GDK_BACKEND=x11 WEBKIT_DISABLE_DMABUF_RENDERER=1
bumble-shield-launcher &
pid=$!
trap 'kill "$pid" 2>/dev/null || true' EXIT
for attempt in {1..30}; do
  sleep 1
  kill -0 "$pid"
  # The red SHIELD lettering and the home button occupy thousands of pixels.
  # A process and a blank WebKit window alone are not enough.
  if import -window root -depth 8 rgb:- | python3 -c '
import sys
pixels = sys.stdin.buffer.read()
assert len(pixels) >= 740 * 560 * 3
red = sum(r > 220 and 48 < g < 130 and b < 120 for r, g, b in zip(*[iter(pixels)] * 3))
print("Red pixels:", red)
sys.exit(0 if red > 2000 else 1)
'; then
    ps -p "$pid" -o pid,etime,rss,comm
    exit 0
  fi
done
echo "The home screen did not render within the allotted time" >&2
exit 1
