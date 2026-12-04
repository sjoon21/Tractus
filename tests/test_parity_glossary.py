"""사전 골든 픽스처(tests/fixtures/parity/glossary.json)가 현재 Python 구현과 일치하는지 검증한다."""

from __future__ import annotations

import json
from pathlib import Path

from tractus import asr, store

FIXTURE = Path(__file__).resolve().parent / "fixtures" / "parity" / "glossary.json"


def test_glossary_parity_fixture_matches_python(tmp_path: Path, monkeypatch) -> None:
    monkeypatch.delenv("TRACTUS_LANG", raising=False)
    doc = json.loads(FIXTURE.read_text(encoding="utf-8"))

    assert doc["header"] == store._glossary_header()
    assert doc["term_max"] == store.GLOSSARY_TERM_MAX
    assert doc["max"] == store.GLOSSARY_MAX
    assert doc["hotwords_max"] == asr.HOTWORDS_MAX

    for i, case in enumerate(doc["cases"]):
        name = case["name"]
        case_dir = tmp_path / f"c{i}"
        case_dir.mkdir()
        path = case_dir / "glossary.md"
        if case["initial"] is not None:
            path.write_bytes(case["initial"].encode("utf-8"))

        op = case["op"]
        args = case["args"]
        if op == "load":
            got = {"terms": store.load_glossary(path)}
        elif op == "add":
            before = store.load_glossary(path)
            skipped: list[str] = []
            added_count = store.add_glossary_terms(path, list(args), skipped)
            after = store.load_glossary(path)
            added = after[len(before):]
            assert len(added) == added_count, name
            got = {"added": added, "skipped": skipped}
        elif op == "remove":
            got = {"removed": store.remove_glossary_terms(path, list(args))}
        elif op == "rename":
            try:
                got = {"changed": store.rename_glossary_term(path, args["old"], args["new"])}
            except ValueError:
                got = {"error": "invalid_term"}
        else:
            raise AssertionError(f"unknown op: {op}")

        assert got == case["result"], f"[{name}] result mismatch"
        if case["expected"] is None:
            assert not path.exists(), f"[{name}] expected no file"
        else:
            assert path.read_bytes() == case["expected"].encode("utf-8"), f"[{name}] file bytes mismatch"
