#!/usr/bin/env bash
set -euo pipefail
APP="$1"; WORK="$2"
RES="$APP/Contents/Resources"
mkdir -p "$WORK"
test -z "$(find "$APP" \( -name '*.py' -o -name '*.pyc' -o -name 'python*' \))"
test -f "$RES/runtime/lib/libmlxc.dylib"
test -f "$RES/runtime/lib/libmlx.dylib"
test -f "$RES/runtime/lib/mlx.metallib"
for bin in "$RES/runtime/bin/tractus" "$RES/runtime/lib/libmlxc.dylib" "$RES/runtime/lib/libmlx.dylib"; do
  if otool -L "$bin" | tail -n +2 | grep -E '/opt/homebrew/|/usr/local/'; then echo "Homebrew 경로를 참조합니다: $bin" >&2; exit 1; fi
done
run() { env -i HOME="$WORK/home" PATH=/usr/bin:/bin:/usr/sbin:/sbin TRACTUS_HOME="$WORK/home/Tractus" "$@"; }
run "$RES/runtime/bin/tractus" doctor --json > "$WORK/doctor.json"
python3 -c "import json,sys; d=json.load(open(sys.argv[1])); assert d['tools']['recorder']['found'], 'tractus-rec를 찾지 못했다'" "$WORK/doctor.json"
echo '{"title": "점검", "body": "번들에서 만든 메모"}' | run "$RES/runtime/bin/tractus" note new > /dev/null
run "$RES/runtime/bin/tractus" notes list --json | python3 -c "import json,sys; assert len(json.load(sys.stdin)['notes']) == 1"
codesign --verify --deep --strict "$APP"
echo "번들 점검 통과: $APP"
