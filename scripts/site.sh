#!/usr/bin/env bash
set -euo pipefail
REPO="$(cd "$(dirname "$0")/.." && pwd -P)"
OUT="${1:-$REPO/_site}"
rm -rf "$OUT"
mkdir -p "$OUT"
cp -R "$REPO/site/." "$OUT/"
mkdir -p "$OUT/assets/en" "$OUT/assets/ko"
cp "$REPO/docs/images/icon.png" "$OUT/assets/icon.png"
for s in note ask home record; do
  for m in light dark; do
    cp "$REPO/docs/images/en/$s-$m.png" "$OUT/assets/en/"
    cp "$REPO/docs/images/$s-$m.png" "$OUT/assets/ko/"
  done
done
uv run --no-project --quiet --with markdown-it-py==4.2.0 python "$REPO/scripts/releases_page.py" "$OUT"
echo "$OUT"
