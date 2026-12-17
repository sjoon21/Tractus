#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
check=$(awk '/^## 5\. 금지어 검사/{f=1} f&&/^```bash/{g=1;next} g&&/^```/{exit} g' WORDS.md)
[ -n "$check" ] || { echo "WORDS.md §5에서 검사를 찾지 못했습니다" >&2; exit 2; }
out=$(bash -c "$check" || true)
if [ -n "$out" ]; then
  echo "$out"
  echo "금지어가 있습니다 (WORDS.md §5). 의도한 예외는 줄 끝에 words-ok와 이유를 적습니다." >&2
  exit 1
fi
