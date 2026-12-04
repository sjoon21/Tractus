"""Phase 1-B 골든 픽스처(tests/fixtures/parity/phase1b.json)가 현재 Python 구현과 일치하는지 검증한다."""

from __future__ import annotations

import json
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))

from gen_parity_fixtures import build_phase1b_fixture  # noqa: E402

DIR = ROOT / "tests" / "fixtures" / "parity"


def test_phase1b_parity_fixture_matches_python() -> None:
    saved = json.loads((DIR / "phase1b.json").read_text(encoding="utf-8"))
    fresh = build_phase1b_fixture()
    assert fresh == saved
