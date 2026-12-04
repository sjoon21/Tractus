"""itn·asr_text 골든 픽스처(tests/fixtures/parity/*.json)가 현재 Python 구현과 일치하는지 검증한다."""

from __future__ import annotations

import json
from pathlib import Path

from tractus import align, asr, asr_onnx, index, itn, notes, store, vad, vad_onnx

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


def _synth_mel_pcm(n: int, mode: int):
    import numpy as np

    t = np.arange(n, dtype=np.float64) / 16000.0
    if mode == 0:
        x = (
            0.25 * np.sin(2.0 * np.pi * 440.0 * t)
            + 0.15 * np.cos(2.0 * np.pi * 1760.0 * t)
            + 0.10 * np.sin(2.0 * np.pi * 3520.0 * t + 0.7)
        )
    else:
        x = (
            0.20 * np.sin(2.0 * np.pi * 120.0 * t)
            + 0.15 * np.cos(2.0 * np.pi * 900.0 * t + 0.3)
            + 0.10 * np.sin(2.0 * np.pi * 5200.0 * t)
        )
    return x.astype(np.float32)


def test_mel_parity_fixture_matches_python() -> None:
    import numpy as np

    doc = json.loads((DIR / "mel.json").read_text(encoding="utf-8"))
    for c in doc["cases"]:
        got = asr_onnx.log_mel(_synth_mel_pcm(c["len"], c["mode"]))
        assert list(got.shape) == c["shape"], c["name"]
        want = np.asarray(c["mel"], np.float32).reshape(c["shape"])
        assert np.allclose(got, want, atol=1e-5), c["name"]


def test_store_notes_and_index_text_fixtures_match_python() -> None:
    sn = json.loads((DIR / "store_notes.json").read_text(encoding="utf-8"))
    for c in sn["one_lines"]:
        assert store.one_line(c["input"]) == c["expected"]
    for c in sn["yaml"]:
        assert store._yaml_scalar(c["input"]) == c["expected"]
    for c in sn["remap_words"]:
        assert align.remap_words(c["old"], c["new_text"], c["seg_start"], c["seg_end"]) == c["expected"]
    for c in sn["derive_lines"]:
        got, seq = notes.derive_lines(c["body"], c["old"], c["seq"], c["prefix"])
        assert got == c["lines"] and seq == c["next_seq"]

    itx = json.loads((DIR / "index_text.json").read_text(encoding="utf-8"))
    for c in itx["to_index_text"]:
        assert index.to_index_text(c["input"]) == c["expected"]
    for c in itx["queries"]:
        assert index.to_fts_query(c["input"]) == c["strict"]
        assert index.relaxed_query(c["input"]) == c["relaxed"]
    assert index.make_chunks(itx["make_chunks"]["segments"], itx["make_chunks"]["speakers"]) == itx["make_chunks"]["expected"]
