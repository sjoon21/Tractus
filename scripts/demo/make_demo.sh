#!/usr/bin/env bash
set -euo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd -P)"
LANG_ARG=ko
[[ "${1:-}" == "--lang" ]] && LANG_ARG="${2:?--lang ko|en}"
case "$LANG_ARG" in ko) GIF=docs/images/demo.gif ;; en) GIF=docs/images/demo-en.gif ;; *) echo "--lang은 ko 또는 en" >&2; exit 2 ;; esac
curl -sf -o /dev/null http://localhost:1420/preview.html || { echo "미리보기 서버가 없습니다: (cd app && pnpm dev)" >&2; exit 1; }
command -v ffmpeg >/dev/null || { echo "ffmpeg가 필요합니다: brew install ffmpeg" >&2; exit 1; }
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
cp "$REPO"/scripts/demo/{demo-app.mjs,demo-term.mjs,screencast.mjs,terminal.html} "$T/"
(cd "$T" && npm init -y >/dev/null && npm i --silent --no-audit --no-fund playwright-core@1.56.1)
node "$T/demo-app.mjs" "$T/app" "$LANG_ARG"
node "$T/demo-term.mjs" "$T/term" "$LANG_ARG"
for f in app term; do
  ffmpeg -loglevel error -y -f concat -safe 0 -i "$T/$f/list.txt" -vf "fps=15,scale=1280:800,setsar=1" -pix_fmt yuv420p "$T/$f.mp4"
done
ffmpeg -loglevel error -y -i "$T/app.mp4" -i "$T/term.mp4" -filter_complex \
  "[0:v][1:v]concat=n=2:v=1[v];[v]fps=12,scale=960:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=160:stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=4:diff_mode=rectangle" \
  "$REPO/$GIF"
echo "$GIF ($(du -h "$REPO/$GIF" | cut -f1))"
