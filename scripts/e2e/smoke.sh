#!/usr/bin/env bash
set -euo pipefail
REPO="$(cd "$(dirname "$0")/../.." && pwd -P)"
OUT="$(cd "$(dirname "${1:-${TMPDIR:-/tmp}/tractus-e2e-shots}")" 2>/dev/null && pwd -P)/$(basename "${1:-tractus-e2e-shots}")"
curl -sf -o /dev/null "${PREVIEW_URL:-http://localhost:1420/preview.html}" || { echo "미리보기 서버가 없습니다: (cd app && pnpm dev)" >&2; exit 1; }
T="$(mktemp -d)"; trap 'rm -rf "$T"' EXIT
cp "$REPO/scripts/e2e/smoke.mjs" "$T/"
(cd "$T" && npm init -y >/dev/null && npm i --silent --no-audit --no-fund playwright-core@1.56.1)
node "$T/smoke.mjs" "$OUT"
echo "스크린샷: $OUT"
