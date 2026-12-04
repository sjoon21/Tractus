"""Phase 2-B 골든 픽스처(tests/fixtures/parity/phase2b.json)가 현재 Python 구현과 일치하는지 검증한다."""

from __future__ import annotations

import json
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))

from gen_parity_fixtures import build_phase2b_fixture  # noqa: E402

DIR = ROOT / "tests" / "fixtures" / "parity"


def test_phase2b_parity_fixture_matches_python() -> None:
    saved = json.loads((DIR / "phase2b.json").read_text(encoding="utf-8"))
    fresh = build_phase2b_fixture()
    assert fresh.keys() == saved.keys()
    for key in saved:
        if key != "fbank":
            assert fresh[key] == saved[key], f"mismatch on key {key}"
    assert len(fresh["fbank"]) == len(saved["fbank"])
    for got_case, want_case in zip(fresh["fbank"], saved["fbank"]):
        for field in ("name", "len", "mode", "shape"):
            assert got_case[field] == want_case[field], f"fbank {want_case['name']} {field}"
        assert len(got_case["fbank"]) == len(want_case["fbank"])
        for got_row, want_row in zip(got_case["fbank"], want_case["fbank"]):
            assert got_row == pytest.approx(want_row, abs=1e-3)
