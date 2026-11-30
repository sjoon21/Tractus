#!/usr/bin/env bash
# Windows 설치본에 넣는 최소 LGPL ffmpeg.exe 를 직접 빌드한다 (2026-11-30 소유자 결정, docs/windows/README.md "ffmpeg").
# Linux(ubuntu)에서 mingw-w64 로 크로스 컴파일한 정적 x86_64 exe 하나다. 결과는 실행하지 않고(호스트가 Linux) 문자열만 검사한다.
#   - LGPL-2.1+ 만: --enable-gpl·--enable-nonfree·--enable-version3 를 쓰지 않고, exe 안의 configure 문자열로 다시 확인한다.
#   - 음성 디코더는 손으로 고르지 않는다: libavcodec/allcodecs.c 의 audio·PCM·DPCM·ADPCM 절 전부(외부 라이브러리 절 제외), 디먹서 전부,
#     음성 코덱 ID 를 하나라도 다루는 파서 전부. 동영상 디코더·인코더, avdevice, swscale, 네트워크, ffplay·ffprobe 는 없다.
#   - 먹서·필터·인코더는 코어가 쓰는 인수(src/tractus/audio.py)만큼: pcm_f32le(-f f32le)·ogg(audio.ogg, libopus), amix(여러 트랙),
#     aresample(-ar·-ac, libopus 48kHz)·aformat·anull·atrim(ffmpeg 프로그램이 넣는 것), pcm_f32le·libopus 인코더, file·pipe 프로토콜.
# 결과(<out>): ffmpeg.exe, licenses/(LGPL-2.1 전문·FFmpeg LICENSE.md·libopus COPYING·BUILD.txt), source/(같은 판 소스 tarball 둘 + 이 스크립트).
# source/ 는 설치본에 넣지 않고 같은 GitHub 릴리스에 올린다(LGPL 2.1 §6, 릴리스 단계 몫).
# 판을 올릴 때: 아래 두 판과 sha256 을 공식 사이트(ffmpeg.org/releases 서명 확인, downloads.xiph.org/releases/opus/SHA256SUMS.txt)에서 옮긴다.
set -euo pipefail

FFMPEG_VER="9.1"
FFMPEG_SHA256="1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433"  # ffmpeg-9.1.tar.xz, .asc 서명(FCF986EA…D67658D8) 확인
OPUS_VER="1.6.1"
OPUS_SHA256="6ffcb593207be92584df15b32466ed64bbec99109f007c82205f0194572411a1"    # opus-1.6.1.tar.gz, xiph SHA256SUMS.txt
HOST="x86_64-w64-mingw32"
CC="$HOST-gcc-win32"  # win32 스레드 모델: winpthreads 를 링크하지 않는다 (스레드는 --enable-w32threads)

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
OUT="$REPO/dist/ffmpeg-windows"
case "${1:-}" in
  --out) [ $# -ge 2 ] || { echo "--out 뒤에 폴더를 적어 주세요" >&2; exit 2; }; OUT="$2" ;;
  -h|--help) echo "사용법: scripts/build_ffmpeg_windows.sh [--out <폴더>]   (Linux, gcc·mingw-w64·nasm·make·pkg-config·python3 필요)"; exit 0 ;;
  "") ;;
  *) echo "알 수 없는 옵션: $1" >&2; exit 2 ;;
esac
for t in "$CC" "$HOST-strip" gcc nasm make pkg-config curl sha256sum tar xz python3; do
  command -v "$t" >/dev/null 2>&1 || { echo "$t 이(가) 없습니다 (ubuntu: apt-get install gcc gcc-mingw-w64-x86-64-win32 nasm make pkg-config xz-utils python3)" >&2; exit 1; }
done

START=$SECONDS
mkdir -p "$OUT"; OUT="$(cd "$OUT" && pwd -P)"
SRC="$OUT/source"; WORK="$OUT/.build"; PREFIX="$WORK/prefix"
rm -rf "$WORK" "$OUT/licenses" "$OUT/ffmpeg.exe"; mkdir -p "$SRC" "$WORK" "$OUT/licenses"

fetch() {  # fetch <url> <sha256>: 받아 두었으면 다시 받지 않는다
  local f="$SRC/$(basename "$1")"
  { [ -f "$f" ] && echo "$2  $f" | sha256sum -c --status; } || curl -sSfL --retry 3 -o "$f" "$1"
  echo "$2  $f" | sha256sum -c --status || { echo "sha256 이 맞지 않습니다: $f" >&2; exit 1; }
}
fetch "https://ffmpeg.org/releases/ffmpeg-$FFMPEG_VER.tar.xz" "$FFMPEG_SHA256"
fetch "https://downloads.xiph.org/releases/opus/opus-$OPUS_VER.tar.gz" "$OPUS_SHA256"
cp "$REPO/scripts/build_ffmpeg_windows.sh" "$SRC/"
tar -xJf "$SRC/ffmpeg-$FFMPEG_VER.tar.xz" -C "$WORK"
tar -xzf "$SRC/opus-$OPUS_VER.tar.gz" -C "$WORK"
JOBS="$(nproc 2>/dev/null || echo 4)"

echo "== libopus $OPUS_VER (BSD-3, 정적)"
(cd "$WORK/opus-$OPUS_VER" && CC="$CC" ./configure --host="$HOST" --prefix="$PREFIX" --enable-static --disable-shared \
   --disable-doc --disable-extra-programs --disable-stack-protector --disable-hardening >/dev/null && make -j"$JOBS" >/dev/null && make install >/dev/null)

echo "== 구성 요소 (FFmpeg $FFMPEG_VER 소스에서 뽑기)"
COMPONENTS="$(python3 -I - "$WORK/ffmpeg-$FFMPEG_VER/libavcodec" <<'PY'
import pathlib, re, sys
src = pathlib.Path(sys.argv[1])
allc = (src / "allcodecs.c").read_text()
# audio·PCM·DPCM·ADPCM 절. 그 뒤 subtitles·external libraries·하드웨어 절은 빠진다
desc = re.findall(r"\.id\s*=\s*(AV_CODEC_ID_\w+),\s*\.type\s*=\s*(AVMEDIA_TYPE_\w+),\s*\.name\s*=\s*\"(\w+)\"", (src / "codec_desc.c").read_text())
types = {i: t for i, t, _ in desc}
video = {n for _, t, n in desc if t != "AVMEDIA_TYPE_AUDIO"}
# 절에 잘못 놓인 것(9.1: 이미지 디코더 hdr)은 codec_desc.c 의 같은 이름이 동영상이라 뺀다
dec = sorted(set(re.findall(r"ff_(\w+)_decoder;", allc[allc.index("/* audio codecs */"):allc.index("/* subtitles */")])) - video)
par = sorted({name for f in src.rglob("*.c")
              for name, ids in re.findall(r"FFCodecParser\s+ff_(\w+)_parser\s*=\s*\{.*?PARSER_CODEC_LIST\(([^)]*)\)", f.read_text(errors="replace"), re.S)
              if any(types.get(i.strip()) == "AVMEDIA_TYPE_AUDIO" for i in ids.split(","))})
# 소스 구조가 바뀌어 목록이 비거나 동영상이 섞이면 멈춘다
assert {"aac", "mp3float", "opus", "vorbis", "flac", "wmav2", "alac", "amrnb", "pcm_s16le", "adpcm_ms"} <= set(dec), dec
assert not {"h264", "hevc", "mpeg4", "vp9", "av1", "mjpeg", "hdr"} & set(dec), dec
assert {"aac", "mpegaudio", "opus", "vorbis", "flac", "ac3"} <= set(par) and not {"h264", "hevc", "vp9"} & set(par), par
print(",".join(dec)); print(",".join(par))
PY
)"
DECODERS="$(sed -n 1p <<<"$COMPONENTS")"; PARSERS="$(sed -n 2p <<<"$COMPONENTS")"
echo "  음성 디코더 $(tr ',' '\n' <<<"$DECODERS" | wc -l)개, 파서 $(tr ',' '\n' <<<"$PARSERS" | wc -l)개"

echo "== FFmpeg $FFMPEG_VER (LGPL-2.1+, 정적)"
CONFIGURE=(--target-os=mingw32 --arch=x86_64 --cross-prefix="$HOST-" --cc="$CC" --pkg-config=pkg-config --pkg-config-flags=--static
  --enable-static --disable-shared --extra-ldflags=-static
  --disable-everything --disable-autodetect --enable-w32threads --disable-network --disable-avdevice --disable-swscale
  --disable-ffplay --disable-ffprobe --disable-doc --disable-debug
  --enable-libopus
  --enable-decoder="$DECODERS" --enable-demuxers --enable-parser="$PARSERS"
  --enable-encoder=pcm_f32le,libopus --enable-muxer=pcm_f32le,ogg
  --enable-filter=amix,aresample,aformat,anull,atrim --enable-protocol=file,pipe)
(cd "$WORK/ffmpeg-$FFMPEG_VER" && PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig" ./configure "${CONFIGURE[@]}" >"$WORK/configure.log" \
   || { tail -30 ffbuild/config.log >&2; exit 1; })
# configure 는 모르는 구성 요소 이름을 말없이 넘긴다: 코어가 쓰는 것이 실제로 켜졌는지 생성된 목록에서 본다
for want in libavformat/muxer_list.c:ff_pcm_f32le_muxer libavformat/muxer_list.c:ff_ogg_muxer \
            libavcodec/codec_list.c:ff_pcm_f32le_encoder libavcodec/codec_list.c:ff_libopus_encoder \
            libavfilter/filter_list.c:ff_af_amix libavfilter/filter_list.c:ff_af_aresample libavfilter/filter_list.c:ff_af_aformat \
            libavformat/protocol_list.c:ff_file_protocol libavformat/protocol_list.c:ff_pipe_protocol; do
  grep -q "${want#*:}" "$WORK/ffmpeg-$FFMPEG_VER/${want%%:*}" || { echo "configure 가 ${want#*:} 를 켜지 않았습니다" >&2; exit 1; }
done
(cd "$WORK/ffmpeg-$FFMPEG_VER" && make -j"$JOBS" ffmpeg.exe >"$WORK/make.log" 2>&1 || { tail -40 "$WORK/make.log" >&2; exit 1; })
cp "$WORK/ffmpeg-$FFMPEG_VER/ffmpeg.exe" "$OUT/"
"$HOST-strip" "$OUT/ffmpeg.exe"

echo "== LGPL 검사 (exe 안의 configure 문자열, 실행하지 않음)"
CONF_STR="$(grep -ao -- '--target-os=mingw32[ -~]*' "$OUT/ffmpeg.exe" | sed -n 1p)"  # head 는 grep 을 SIGPIPE 로 끊어 pipefail 에 걸린다
[ -n "$CONF_STR" ] || { echo "exe 에서 configure 문자열을 찾지 못했습니다" >&2; exit 1; }
for bad in --enable-gpl --enable-nonfree --enable-version3; do
  if grep -aq -- "$bad" "$OUT/ffmpeg.exe"; then echo "$bad 빌드입니다. LGPL-2.1+ 만 넣습니다" >&2; exit 1; fi
done
grep -aq 'LGPL version 2.1 or later' "$OUT/ffmpeg.exe" || { echo "exe 의 라이선스 문자열이 LGPL 2.1+ 가 아닙니다" >&2; exit 1; }
echo "  ✓ --enable-gpl·--enable-nonfree·--enable-version3 없음, LGPL version 2.1 or later"

cp "$WORK/ffmpeg-$FFMPEG_VER/COPYING.LGPLv2.1" "$WORK/ffmpeg-$FFMPEG_VER/LICENSE.md" "$OUT/licenses/"
mv "$OUT/licenses/LICENSE.md" "$OUT/licenses/FFmpeg-LICENSE.md"
cp "$WORK/opus-$OPUS_VER/COPYING" "$OUT/licenses/libopus-COPYING.txt"
cat > "$OUT/licenses/BUILD.txt" <<TXT
This program includes ffmpeg.exe (bin\\ffmpeg.exe), built from unmodified sources:

  FFmpeg $FFMPEG_VER  https://ffmpeg.org/  LGPL-2.1-or-later (COPYING.LGPLv2.1, FFmpeg-LICENSE.md)
    ffmpeg-$FFMPEG_VER.tar.xz  sha256 $FFMPEG_SHA256
  libopus $OPUS_VER  https://opus-codec.org/  BSD-3-Clause (libopus-COPYING.txt)
    opus-$OPUS_VER.tar.gz  sha256 $OPUS_SHA256

ffmpeg.exe is a separate program: Tractus runs it as a subprocess and does not link to it.
You may replace bin\\ffmpeg.exe with your own build.

The complete corresponding source (both tarballs and the build script
build_ffmpeg_windows.sh) is published with the same GitHub release as this
installer: https://github.com/sjoon21/Tractus/releases

Build: mingw-w64 cross compile ($HOST, static), libopus configure:
  --host=$HOST --enable-static --disable-shared --disable-doc --disable-extra-programs --disable-stack-protector --disable-hardening

FFmpeg configuration (as embedded in ffmpeg.exe):
  $CONF_STR
TXT
rm -rf "$WORK"
echo "ffmpeg.exe: $(du -k "$OUT/ffmpeg.exe" | awk '{printf "%.1fMB", $1/1024}'), 걸린 시간 $((SECONDS - START))초"
echo "결과: $OUT (ffmpeg.exe, licenses/, source/)"
