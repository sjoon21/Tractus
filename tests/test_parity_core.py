"""itn·asr_text 골든 픽스처(tests/fixtures/parity/*.json)가 현재 Python 구현과 일치하는지 검증한다."""

from __future__ import annotations

import json
from pathlib import Path

from tractus import asr, asr_onnx, itn, vad, vad_onnx

DIR = Path(__file__).resolve().parent / "fixtures" / "parity"


def test_itn_parity_fixture_matches_python() -> None:
    doc = json.loads((DIR / "itn.json").read_text(encoding="utf-8"))
    for case in doc["cases"]:
        assert itn.korean_numbers(case["input"]) == case["expected"], case["input"]


def test_asr_text_and_vad_parity_fixture_matches_python() -> None:
    doc = json.loads((DIR / "asr_text.json").read_text(encoding="utf-8"))
    for c in doc["prompts"]:
        assert asr_onnx.build_prompt(c["n_audio"], c["language"], c["hotwords"]) == c["expected"]
    for c in doc["parse_language"]:
        assert list(asr_onnx.parse_language(c["input"])) == c["expected"]
    for c in doc["loops"]:
        assert asr.has_loop(c["input"]) is c["has_loop"], c["input"]
        assert asr.collapse_repeats(c["input"]) == c["collapsed"], c["input"]
    for c in doc["echoes"]:
        assert asr.echoes_hotwords(c["text"], c["hotwords"]) is c["expected"], c["text"]
    for c in doc["note_terms"]:
        assert asr.note_terms(*c["inputs"]) == c["expected"], c["inputs"]
    for c in doc["vad"]:
        sp = vad_onnx.timestamps(c["probs"], c["audio_len"])
        assert [list(x) for x in sp] == c["timestamps"], c["name"]
        assert [list(x) for x in vad.merge(sp)] == c["merged"], c["name"]
