#!/usr/bin/env bash
# Windows Tractus NSIS 설치본을 만든다 (Pure Rust CLI + onnxruntime.dll, Python 미포함).
# Windows(Git Bash)에서 실행한다 (.github/workflows/windows-bundle.yml).
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
OUT="$REPO/dist/windows"
FFMPEG_DIR=""
CHECK_ONLY=0

# uv.lock에 고정된 onnxruntime Windows x64 wheel(순수 C API DLL만 추출, Python 런타임 미포함)
ORT_WHL_URL="https://files.pythonhosted.org/packages/a9/3e/27039badc39a1b01628b6b40b1ff1bf4a886e6dfb2f311c483606b7c86f7/onnxruntime-1.32.0-cp312-cp312-win_amd64.whl"
ORT_WHL_FILE="onnxruntime-1.32.0-cp312-cp312-win_amd64.whl"
ORT_WHL_SHA256="efe7456952c243a05a53d5b8732953625144642c2f3989094277f6217f0c0c40"

usage() {
  cat <<'USAGE'
사용법: scripts/build_windows_bundle.sh [옵션]   (Windows, Git Bash)

  --out <폴더>      설치본(.exe)을 둘 폴더 (기본: dist/windows)
  --ffmpeg <폴더>   scripts/build_ffmpeg_windows.sh 결과 폴더: ffmpeg.exe 를 bin\, licenses\ 를 licenses\ffmpeg\ 에 넣습니다
  --check           필요한 도구와 ffmpeg 폴더만 확인합니다 (아무것도 만들지 않음)
  -h, --help        도움말 출력

만드는 순서: tractus-cli 릴리스 빌드(runtime\tractus.exe) → 고정 onnxruntime wheel 에서 onnxruntime.dll 추출 →
tractus-rec.exe 빌드 → Tauri NSIS 설치본 빌드(Python 없음).
USAGE
}

while [ $# -gt 0 ]; do
  case "$1" in
    --out) [ $# -ge 2 ] || { echo "--out 뒤에 폴더를 적어 주세요" >&2; exit 2; }; OUT="$2"; shift ;;
    --ffmpeg) [ $# -ge 2 ] || { echo "--ffmpeg 뒤에 폴더를 적어 주세요" >&2; exit 2; }; FFMPEG_DIR="$2"; shift ;;
    --check) CHECK_ONLY=1 ;;
    -h|--help) usage; exit 0 ;;
    -*) echo "알 수 없는 옵션: $1" >&2; usage >&2; exit 2 ;;
    *) echo "위치 인수는 받지 않습니다: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

step() { printf '\n\033[1m== %s\033[0m\n' "$1"; }
ok()   { printf '  ✓ %s\n' "$1"; }
fail() { printf '  ✗ %s\n' "$1" >&2; exit 1; }
mb()   { du -sk "$1" | awk '{printf "%.1f MB", $1/1024}'; }

step "사전 조건 확인"
case "$(uname -s)" in
  MINGW*|MSYS*|CYGWIN*) ok "Windows ($(uname -s))" ;;
  *) fail "Windows(Git Bash)에서 실행하세요. macOS 는 scripts/build_app_bundle.sh" ;;
esac
for t in cargo pnpm node curl tar sha256sum cygpath; do
  command -v "$t" >/dev/null 2>&1 || fail "$t 이(가) 필요합니다"
  ok "$t"
done
[ -z "$FFMPEG_DIR" ] || {
  [ -f "$FFMPEG_DIR/ffmpeg.exe" ] && [ -f "$FFMPEG_DIR/licenses/BUILD.txt" ] \
    && ok "ffmpeg: $FFMPEG_DIR" \
    || fail "$FFMPEG_DIR 에 ffmpeg.exe·licenses/BUILD.txt 가 없습니다 (scripts/build_ffmpeg_windows.sh 결과)"
}

if [ "$CHECK_ONLY" -eq 1 ]; then
  echo "확인했습니다."
  exit 0
fi

mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd -P)"
CACHE="$OUT/.cache"
mkdir -p "$CACHE"
# Tauri Windows 리소스 경로는 CARGO_MANIFEST_DIR(D:)과 같은 드라이브에 있어야 한다(/tmp는 C:라 실패).
STAGE="$OUT/.stage"
rm -rf "$STAGE"
trap 'rm -rf "$STAGE"' EXIT

RT="$STAGE/runtime"
mkdir -p "$RT" "$STAGE/bin"
VERSION="$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' "$REPO/app/src-tauri/tauri.conf.json" | head -1)"

step "1. tractus-cli 릴리스 빌드 (runtime\\tractus.exe, Pure Rust)"
(cd "$REPO" && cargo build --release --locked -p tractus-cli)
CLI_EXE="$REPO/app/src-tauri/target/release/tractus.exe"
[ -f "$CLI_EXE" ] || fail "빌드된 tractus.exe 가 없습니다: $CLI_EXE"
cp "$CLI_EXE" "$RT/tractus.exe"
ok "tractus.exe ($(mb "$RT/tractus.exe"))"

step "2. ONNX Runtime DLL 받기·해시 검증 ($ORT_WHL_FILE)"
WHL="$CACHE/$ORT_WHL_FILE"
if [ ! -f "$WHL" ]; then
  curl -sSfL --retry 3 -o "$WHL" "$ORT_WHL_URL"
fi
echo "$ORT_WHL_SHA256 *$WHL" | sha256sum -c - >/dev/null || { rm -f "$WHL"; fail "onnxruntime wheel sha256 불일치"; }

ORT_UNPACK="$STAGE/ort-unpack"
mkdir -p "$ORT_UNPACK"
if command -v unzip >/dev/null 2>&1; then
  unzip -q -o "$WHL" "onnxruntime/capi/*.dll" -d "$ORT_UNPACK"
else
  (cd "$ORT_UNPACK" && tar -xf "$(cygpath -u "$WHL")" onnxruntime/capi)
fi
cp "$ORT_UNPACK/onnxruntime/capi/"*.dll "$RT/"
[ -f "$RT/onnxruntime.dll" ] || fail "onnxruntime.dll 추출 실패"
ok "runtime/*.dll 추출 완료 ($(mb "$RT"))"

step "3. 녹음 프로그램 tractus-rec.exe"
(cd "$REPO/recorder/win" && cargo build --release --locked) 2>&1 | tail -5
cp "$REPO/recorder/win/target/release/tractus-rec.exe" "$STAGE/bin/"
ok "tractus-rec.exe ($(mb "$STAGE/bin/tractus-rec.exe"))"

RESOURCES=""
if [ -n "$FFMPEG_DIR" ]; then
  step "4. ffmpeg.exe (LGPL)"
  for bad in "--enable-gpl" "--enable-nonfree"; do
    if grep -aq -- "$bad" "$FFMPEG_DIR/ffmpeg.exe"; then
      fail "$FFMPEG_DIR/ffmpeg.exe 가 $bad 빌드입니다"
    fi
  done
  cp "$FFMPEG_DIR/ffmpeg.exe" "$STAGE/bin/"
  mkdir -p "$STAGE/licenses"
  cp -R "$FFMPEG_DIR/licenses" "$STAGE/licenses/ffmpeg"
  RESOURCES=", \"$(cygpath -m "$STAGE/licenses")\": \"licenses\""
  ok "ffmpeg.exe ($(mb "$STAGE/bin/ffmpeg.exe"))"
fi

PY_LEAKS="$(find "$STAGE" \( -name '*.py' -o -name '*.pyc' -o -name '*.pyd' -o -name 'python*' \) || true)"
[ -z "$PY_LEAKS" ] || fail "번들 스테이지에 Python 파일이 섞였습니다: $PY_LEAKS"

step "5. 경로 길이 점검"
INSTALL_PREFIX="C:/Users/xxxxxxxxxxxxxxxxxxxx/AppData/Local/Tractus"
LONGEST="$(cd "$STAGE" && find runtime bin ${RESOURCES:+licenses} -type f | awk -v p="$INSTALL_PREFIX/" '{n=length(p $0); if(n>m){m=n;f=p $0}} END{printf "%d자  %s", m, f}')"
ok "가장 긴 경로(가정): $LONGEST"

step "6. tauri 릴리스 빌드 (NSIS, currentUser, runtime\\·bin\\·licenses\\)"
CONF="$STAGE/tauri.windows.json"
cat > "$CONF" <<JSON
{"bundle": {"resources": {"$(cygpath -m "$STAGE/runtime")": "runtime", "$(cygpath -m "$STAGE/bin")": "bin"$RESOURCES},
            "windows": {"nsis": {"installMode": "currentUser"}}}}
JSON
(
  cd "$REPO/app"
  [ -d node_modules ] || pnpm install --frozen-lockfile
  pnpm tauri build --bundles nsis --config "$(cygpath -m "$CONF")" 2>&1 | tail -10
)
SETUP="$REPO/app/src-tauri/target/release/bundle/nsis/Tractus_${VERSION}_x64-setup.exe"
[ -f "$SETUP" ] || fail "빌드된 설치본이 없습니다: $SETUP"
cp "$SETUP" "$OUT/"

step "끝"
ok "설치본: $OUT/$(basename "$SETUP") ($(mb "$OUT/$(basename "$SETUP")"))"
