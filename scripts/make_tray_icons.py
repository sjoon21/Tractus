#!/usr/bin/env python3
from __future__ import annotations

import argparse
import math
import struct
import zlib
from pathlib import Path

BASE = 18
SUPERSAMPLE = 8

BAR_W = 2.0
BARS = [(2.0, 5.0), (5.5, 10.0), (9.0, 15.0), (12.5, 9.0), (16.0, 4.0)]
DOT = (14.25, 9.0, 2.9)
CY = BASE / 2


def _stadium(px: float, py: float, cx: float, height: float) -> bool:
    r = BAR_W / 2
    half = max(height / 2 - r, 0.0)
    dy = max(abs(py - CY) - half, 0.0)
    return math.hypot(px - cx, dy) <= r


def _inside(px: float, py: float, recording: bool) -> bool:
    bars = BARS[:3] if recording else BARS
    if any(_stadium(px, py, cx, h) for cx, h in bars):
        return True
    if recording:
        dx, dy, r = DOT
        return math.hypot(px - dx, py - dy) <= r
    return False


def render(scale: int, recording: bool) -> bytes:
    size = BASE * scale
    unit = BASE / size
    n = SUPERSAMPLE
    rows = bytearray()
    for y in range(size):
        rows.append(0)
        for x in range(size):
            hit = 0
            for sy in range(n):
                for sx in range(n):
                    px = (x + (sx + 0.5) / n) * unit
                    py = (y + (sy + 0.5) / n) * unit
                    hit += _inside(px, py, recording)
            rows += bytes((0, 0, 0, round(255 * hit / (n * n))))
    return bytes(rows)


def png(width: int, height: int, raw_rows: bytes) -> bytes:
    def chunk(kind: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF)

    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header) + chunk(b"IDAT", zlib.compress(raw_rows, 9)) + chunk(b"IEND", b"")


def write_all(out: Path) -> list[Path]:
    out.mkdir(parents=True, exist_ok=True)
    written = []
    for name, recording in (("tray-idle", False), ("tray-recording", True)):
        for scale, suffix in ((1, ""), (2, "@2x")):
            size = BASE * scale
            path = out / f"{name}{suffix}.png"
            path.write_bytes(png(size, size, render(scale, recording)))
            written.append(path)
    return written


def main() -> None:
    default = Path(__file__).resolve().parent.parent / "app" / "src-tauri" / "icons" / "tray"
    ap = argparse.ArgumentParser(description="메뉴 막대(트레이) 아이콘 PNG를 만든다. 표준 라이브러리만 쓴다 (zlib + struct로 PNG를 직접 쓴다).")
    ap.add_argument("--out", type=Path, default=default)
    for p in write_all(ap.parse_args().out):
        print(p)


if __name__ == "__main__":
    main()
