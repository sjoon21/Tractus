#!/usr/bin/env bash
set -euo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd -P)"
LANG_ARG=ko
[[ "${1:-}" == "--lang" ]] && LANG_ARG="${2:?--lang ko|en}"
case "$LANG_ARG" in ko) OUT="$REPO/docs/images" ;; en) OUT="$REPO/docs/images/en" ;; *) echo "--lang은 ko 또는 en" >&2; exit 2 ;; esac
curl -sf -o /dev/null http://localhost:1420/preview.html || { echo "미리보기 서버가 없습니다: (cd app && pnpm dev)" >&2; exit 1; }
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
cp "$REPO/scripts/screenshots/readme-shots.mjs" "$T/"
(cd "$T" && npm init -y >/dev/null && npm i --silent --no-audit --no-fund playwright-core@1.56.1)
mkdir -p "$OUT"
node "$T/readme-shots.mjs" "$OUT" "$LANG_ARG"
echo "$OUT"
