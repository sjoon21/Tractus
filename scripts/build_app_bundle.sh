#!/usr/bin/env bash
# macOS Tractus.app 번들을 만든다 (Pure Rust CLI + Apple MLX/Metal, Python 미포함).
# 쓰는 곳: --out 폴더(기본 dist/bundle.noindex), app/src-tauri/target, app/dist.
set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
OUT="$REPO/dist/bundle.noindex"
WITH_FLUID=0
ALLOW_HOST_MINOS=0
CHECK_ONLY=0

usage() {
  cat <<'USAGE'
사용법: scripts/build_app_bundle.sh [옵션]

  --out <폴더>         결과를 둘 폴더 (기본: dist/bundle.noindex). 결과: <폴더>/Tractus.app
  --with-fluid         Fluid CoreML 화자 분리 도구(tractus-diar, macOS 15+)도 함께 빌드
  --allow-host-minos   로컬 Homebrew 병의 minos가 14.4보다 높을 때도 검사를 경고로 통과
  --check              필요한 도구와 Homebrew MLX 라이브러리만 확인 (아무것도 만들지 않음)
  -h, --help           도움말 출력

만드는 순서: tractus-cli 릴리스 빌드 → MLX/Metal(libmlxc·libmlx·mlx.metallib) 복사·rpath 정리 →
tractus-rec 빌드 → Tauri 앱 번들 빌드(Resources/runtime/·bin/) → ad-hoc 서명 → 검증.
USAGE
}

while [ $# -gt 0 ]; do
  case "$1" in
    --out) [ $# -ge 2 ] || { echo "--out 뒤에 폴더를 적어 주세요" >&2; exit 2; }; OUT="$2"; shift ;;
    --with-fluid) WITH_FLUID=1 ;;
    --allow-host-minos) ALLOW_HOST_MINOS=1 ;;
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
kb()   { du -sh "$1" | awk '{print $1}'; }

find_brew_prefix() {
  local pkg="$1"
  if command -v brew >/dev/null 2>&1; then
    local p
    p="$(brew --prefix "$pkg" 2>/dev/null || true)"
    if [ -n "$p" ] && [ -d "$p" ]; then
      printf '%s\n' "$p"
      return 0
    fi
  fi
  for base in /opt/homebrew/opt /usr/local/opt; do
    if [ -d "$base/$pkg" ]; then
      printf '%s\n' "$base/$pkg"
      return 0
    fi
  done
  return 1
}

step "사전 조건 확인"
[ "$(uname -s)" = "Darwin" ] || fail "macOS 전용 스크립트입니다"
[ "$(uname -m)" = "arm64" ] || fail "Apple Silicon(arm64) macOS 전용입니다"
for t in cargo swift pnpm node codesign ditto file otool install_name_tool; do
  command -v "$t" >/dev/null 2>&1 || fail "$t 이(가) 필요합니다"
  ok "$t"
done

MLXC_PREFIX="$(find_brew_prefix mlx-c || true)"
MLX_PREFIX="$(find_brew_prefix mlx || true)"
[ -n "$MLXC_PREFIX" ] && [ -f "$MLXC_PREFIX/lib/libmlxc.dylib" ] || fail "mlx-c(libmlxc.dylib)가 없습니다 (`brew install mlx mlx-c`)"
[ -n "$MLX_PREFIX" ] && [ -f "$MLX_PREFIX/lib/libmlx.dylib" ] || fail "mlx(libmlx.dylib)가 없습니다 (`brew install mlx`)"
[ -f "$MLX_PREFIX/lib/mlx.metallib" ] || fail "mlx.metallib가 없습니다 ($MLX_PREFIX/lib/mlx.metallib)"
ok "mlx-c: $MLXC_PREFIX/lib/libmlxc.dylib"
ok "mlx:   $MLX_PREFIX/lib/{libmlx.dylib, mlx.metallib}"

if [ "$CHECK_ONLY" -eq 1 ]; then
  echo "확인했습니다."
  exit 0
fi

mkdir -p "$OUT"
OUT="$(cd "$OUT" && pwd -P)"
STAGE="$(mktemp -d "${TMPDIR:-/tmp}/tractus-mac-bundle.XXXXXX")"
trap 'rm -rf "$STAGE"' EXIT
RT="$STAGE/runtime"
mkdir -p "$RT/bin" "$RT/lib" "$STAGE/bin"

step "1. tractus-cli 릴리스 빌드 (Pure Rust, Python 없음)"
(cd "$REPO" && cargo build --release --locked -p tractus-cli)
CLI_BIN="$REPO/app/src-tauri/target/release/tractus"
[ -x "$CLI_BIN" ] || fail "빌드된 tractus 바이너리가 없습니다: $CLI_BIN"
cp "$CLI_BIN" "$RT/bin/tractus"
chmod 755 "$RT/bin/tractus"
ok "tractus ($(kb "$RT/bin/tractus"))"

step "2. MLX 네이티브 라이브러리·Metal 커널 복사 및 install_name 정리"
cp -L "$MLXC_PREFIX/lib/libmlxc.dylib" "$RT/lib/libmlxc.dylib"
cp -L "$MLX_PREFIX/lib/libmlx.dylib" "$RT/lib/libmlx.dylib"
cp -L "$MLX_PREFIX/lib/mlx.metallib" "$RT/lib/mlx.metallib"
chmod 755 "$RT/lib/libmlxc.dylib" "$RT/lib/libmlx.dylib"
chmod 644 "$RT/lib/mlx.metallib"

install_name_tool -id "@loader_path/libmlxc.dylib" "$RT/lib/libmlxc.dylib"
install_name_tool -id "@loader_path/libmlx.dylib" "$RT/lib/libmlx.dylib"
while IFS= read -r dep; do
  [ -n "$dep" ] || continue
  install_name_tool -change "$dep" "@loader_path/libmlx.dylib" "$RT/lib/libmlxc.dylib"
done < <(otool -L "$RT/lib/libmlxc.dylib" | tail -n +2 | awk '{print $1}' | grep -E '/(opt/homebrew|usr/local)/.*libmlx\.dylib' || true)

for f in "$RT/bin/tractus" "$RT/lib/libmlxc.dylib" "$RT/lib/libmlx.dylib"; do
  FOREIGN="$(otool -L "$f" | tail -n +2 | awk '{print $1}' | grep -vE '^(/usr/lib/|/System/|@executable_path/|@loader_path/)' || true)"
  [ -z "$FOREIGN" ] || fail "외부 동적 라이브러리 참조가 남았습니다 ($f): $FOREIGN"
done
ok "runtime/lib 구성 완료 ($(kb "$RT/lib"))"

PY_LEAKS="$(find "$STAGE" \( -name '*.py' -o -name '*.pyc' -o -name 'python*' \) || true)"
[ -z "$PY_LEAKS" ] || fail "번들 스테이지에 Python 파일이 섞였습니다: $PY_LEAKS"

step "3. 녹음 프로그램 tractus-rec 빌드"
swift build -c release --product tractus-rec --package-path "$REPO/recorder" --scratch-path "$STAGE/rec-build" 2>&1 | tail -5
cp "$STAGE/rec-build/release/tractus-rec" "$STAGE/bin/"
chmod 755 "$STAGE/bin/tractus-rec"
ok "tractus-rec ($(kb "$STAGE/bin/tractus-rec"))"

if [ "$WITH_FLUID" -eq 1 ]; then
  swift build -c release --package-path "$REPO/recorder/diar" --scratch-path "$STAGE/diar-build" 2>&1 | tail -5
  cp "$STAGE/diar-build/release/tractus-diar" "$STAGE/bin/"
  chmod 755 "$STAGE/bin/tractus-diar"
  ok "tractus-diar ($(kb "$STAGE/bin/tractus-diar"))"
fi

step "4. 최소 macOS 버전(minos <= 14.4) 검사"
TOO_NEW=""
while IFS= read -r -d '' f; do
  case "$f" in
    *.dylib|*/tractus|*/tractus-rec|*/tractus-diar)
      line="$(otool -l "$f" 2>/dev/null | awk -v f="$f" '
        /LC_BUILD_VERSION/{b=1}
        b && $1=="minos"{v=$2; b=0}
        /LC_VERSION_MIN_MACOSX/{m=1}
        m && $1=="version"{v=$2; m=0}
        END{
          if (v != "") {
            split(v, a, ".")
            maj=a[1]+0; min=a[2]+0
            if (maj > 14 || (maj == 14 && min > 4)) printf "%s  %s\n", v, f
          }
        }')"
      [ -z "$line" ] || TOO_NEW+="$line"$'\n'
      ;;
  esac
done < <(find "$STAGE/runtime" "$STAGE/bin" -type f -print0)

if [ -n "$TOO_NEW" ]; then
  if [ "$ALLOW_HOST_MINOS" -eq 1 ]; then
    printf '  ! 경고(--allow-host-minos): minos > 14.4 바이너리 있음:\n%s' "$TOO_NEW" >&2
  else
    echo "macOS 14.4 보다 새 시스템을 요구하는 파일이 있습니다 (로컬 시험은 --allow-host-minos):" >&2
    echo "$TOO_NEW" | head -20 >&2
    exit 1
  fi
else
  ok "minos <= 14.4 확인 통과"
fi

step "5. tauri 릴리스 빌드 (Resources 에 runtime/·bin/ 포함)"
CONF="{\"bundle\":{\"resources\":{\"$STAGE/runtime\":\"runtime\",\"$STAGE/bin\":\"bin\"}}}"
(
  cd "$REPO/app"
  [ -d node_modules ] || pnpm install --frozen-lockfile
  pnpm tauri build --bundles app --config "$CONF" 2>&1 | tail -10
)
APP_BUILT="$REPO/app/src-tauri/target/release/bundle/macos/Tractus.app"
[ -d "$APP_BUILT" ] || fail "빌드된 Tractus.app 이 없습니다: $APP_BUILT"

APP="$OUT/Tractus.app"
rm -rf "$APP"
ditto "$APP_BUILT" "$APP"

PY_APP_LEAKS="$(find "$APP" \( -name '*.py' -o -name '*.pyc' -o -name 'python*' \) || true)"
[ -z "$PY_APP_LEAKS" ] || fail "완성된 .app 안에 Python 파일이 있습니다: $PY_APP_LEAKS"

step "6. 서명 (ad-hoc): 안쪽 Mach-O 전부 → 앱"
find "$APP/Contents" -type f \( -perm -111 -o -name '*.dylib' \) -print0 \
  | xargs -0 -n 20 -P 8 codesign --force --sign - --timestamp=none 2>&1 | grep -v 'replacing existing signature' || true
codesign --force --deep --sign - --timestamp=none --entitlements "$REPO/app/src-tauri/Entitlements.plist" "$APP" 2>&1 | grep -v 'replacing existing signature' || true
codesign --verify --deep --strict "$APP" && ok "codesign --verify --deep --strict 통과"

step "끝"
ok "Tractus.app: $APP ($(kb "$APP"), runtime $(kb "$APP/Contents/Resources/runtime"))"
