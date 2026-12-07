#!/usr/bin/env bash
# 만든 Tractus.app을 저장소 밖에서 점검한다 (CI bundle-smoke.yml · release.yml이 같이 쓴다).
# Python 0개, MLX 라이브러리, Homebrew 경로 없음, 빈 환경(env -i)에서 doctor·메모 만들기·목록, 서명.
# 사용법: scripts/check_bundle.sh <Tractus.app> <빈 작업 폴더>
set -euo pipefail
APP="$1"; WORK="$2"
RES="$APP/Contents/Resources"
mkdir -p "$WORK"
test -z "$(find "$APP" \( -name '*.py' -o -name '*.pyc' -o -name 'python*' \))"
test -f "$RES/runtime/lib/libmlxc.dylib"
test -f "$RES/runtime/lib/libmlx.dylib"
test -f "$RES/runtime/lib/mlx.metallib"
for bin in "$RES/runtime/bin/tractus" "$RES/runtime/lib/libmlxc.dylib" "$RES/runtime/lib/libmlx.dylib"; do
  # `! 명령`은 set -e에서도 멈추지 않으므로 if로 직접 끝낸다
  if otool -L "$bin" | tail -n +2 | grep -E '/opt/homebrew/|/usr/local/'; then echo "Homebrew 경로를 참조합니다: $bin" >&2; exit 1; fi
done
run() { env -i HOME="$WORK/home" PATH=/usr/bin:/bin:/usr/sbin:/sbin TRACTUS_HOME="$WORK/home/Tractus" "$@"; }
run "$RES/runtime/bin/tractus" doctor --json > "$WORK/doctor.json"
python3 -c "import json,sys; d=json.load(open(sys.argv[1])); assert d['tools']['recorder']['found'], 'tractus-rec를 찾지 못했다'" "$WORK/doctor.json"
echo '{"title": "점검", "body": "번들에서 만든 메모"}' | run "$RES/runtime/bin/tractus" note new > /dev/null
run "$RES/runtime/bin/tractus" notes list --json | python3 -c "import json,sys; assert len(json.load(sys.stdin)['notes']) == 1"
codesign --verify --deep --strict "$APP"
echo "번들 점검 통과: $APP"
