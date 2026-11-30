"""FFmpeg 호출. 링크하지 않고 따로 실행하는 프로그램으로 부른다(LGPL/GPL을 Apache-2.0 배포물과 분리).
macOS는 PATH(Homebrew)의 ffmpeg, Windows 설치본은 함께 넣은 LGPL 빌드 bin\\ffmpeg.exe(scripts/build_ffmpeg_windows.sh)."""

from __future__ import annotations

import hashlib
import shutil
import subprocess
import sys
from pathlib import Path
from typing import TYPE_CHECKING

from tractus import platform_compat
from tractus.i18n import t

if TYPE_CHECKING:
    import numpy as np


SR = 16000


class FFmpegError(RuntimeError):
    pass


class FFmpegMissing(FFmpegError):
    """ffmpeg가 설치되지 않음. 앱은 code=ffmpeg_missing으로 설치 안내를 보인다."""


def ffmpeg_bin() -> str | None:
    """Windows 설치본(<설치 폴더>\\runtime\\python.exe, paths.tool_bin과 같은 판정)이면 <설치 폴더>\\bin\\ffmpeg.exe, 아니면 PATH의 ffmpeg."""
    exe = Path(sys.executable)
    if platform_compat.WINDOWS and exe.parent.name.lower() == "runtime" and (bundled := exe.parent.parent / "bin" / "ffmpeg.exe").is_file():
        return str(bundled)
    return shutil.which("ffmpeg")


def require_ffmpeg() -> None:
    if ffmpeg_bin() is None:
        if platform_compat.WINDOWS:
            raise FFmpegMissing(t("음성 파일을 읽는 데 필요한 ffmpeg가 없습니다. 터미널에서 winget install Gyan.FFmpeg로 설치하세요."))
        raise FFmpegMissing(t("음성 파일을 읽는 데 필요한 ffmpeg가 없습니다. 터미널에서 brew install ffmpeg로 설치하세요."))


def _run(args: list[str], capture: bool = False) -> bytes:
    proc = subprocess.run([ffmpeg_bin() or "ffmpeg", "-nostdin", "-v", "error", *args], capture_output=True)
    if proc.returncode != 0:
        raise FFmpegError(proc.stderr.decode(errors="replace").strip() or t("ffmpeg 실패 (exit {code})", code=proc.returncode))
    return proc.stdout if capture else b""


def _inputs(paths: list[Path]) -> list[str]:
    """입력이 여러 개(녹음의 마이크·시스템 트랙)면 amix로 섞는다. normalize=0: 트랙 수만큼 음량을 줄이지 않는다."""
    args = [a for p in paths for a in ("-i", str(p))]
    if len(paths) > 1:
        args += ["-filter_complex", f"amix=inputs={len(paths)}:duration=longest:normalize=0"]
    return args


def decode(paths: Path | list[Path]) -> np.ndarray:
    """임의 형식(m4a/mp3/wav/webm/mp4/mov…)을 16kHz mono float32로 디코딩한다. 여러 파일이면 섞는다."""
    import numpy as np

    paths = [paths] if isinstance(paths, Path) else paths
    try:
        raw = _run([*_inputs(paths), "-vn", "-ac", "1", "-ar", str(SR), "-f", "f32le", "-"], capture=True)  # -vn: 동영상(mp4·mov)은 소리만
    except FFmpegError as e:
        if "does not contain any stream" in str(e):
            raise FFmpegError(t("소리가 없는 파일입니다. 소리 없는 동영상인지 확인하세요: {files}", files=", ".join(p.name for p in paths))) from e
        raise
    audio = np.frombuffer(raw, dtype=np.float32)
    if audio.size == 0:
        raise FFmpegError(t("녹음된 소리가 없습니다: {files}", files=", ".join(p.name for p in paths)))
    return audio


def encode_opus(srcs: Path | list[Path], dst: Path) -> None:
    """보관용 mono Opus 32kbps (1시간 약 14MB). dst 확장자가 .ogg면 Ogg 컨테이너 (Obsidian은 .opus를 열지 못함)."""
    srcs = [srcs] if isinstance(srcs, Path) else srcs
    _run(["-y", *_inputs(srcs), "-vn", "-ac", "1", "-c:a", "libopus", "-b:a", "32k", "-application", "voip", str(dst)])


def sha256(paths: Path | list[Path]) -> str:
    """파일 내용의 SHA-256. 여러 파일이면 순서대로 이어서 해시한다 (녹음 트랙 묶음 식별용)."""
    h = hashlib.sha256()
    for path in [paths] if isinstance(paths, Path) else paths:
        with path.open("rb") as f:
            for block in iter(lambda: f.read(1 << 20), b""):
                h.update(block)
    return h.hexdigest()
