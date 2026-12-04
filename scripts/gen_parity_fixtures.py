"""Python 코어 기준으로 Rust(`crates/tractus-core`) 동등성 골든 픽스처를 생성한다.

실행: `uv run python scripts/gen_parity_fixtures.py`
결과: `tests/fixtures/parity/glossary.json` (결정적 출력 — 다시 돌려도 diff가 없어야 한다)
"""

from __future__ import annotations

import json
import os
import tempfile
from pathlib import Path
from typing import Any

from tractus import asr, store

ROOT = Path(__file__).resolve().parent.parent
OUT_PATH = ROOT / "tests" / "fixtures" / "parity" / "glossary.json"


def _glossary_cases() -> list[dict[str, Any]]:
    full_300 = "".join(f"- w{i:03d}\n" for i in range(store.GLOSSARY_MAX))
    return [
        {
            "name": "load_bullets_only",
            "initial": "# 제목\n\n- WTO\n* 김철수\n  - OECD\n-붙임\n- \n-  \n본문 줄\n",
            "op": "load",
            "args": None,
        },
        {
            "name": "load_missing_file",
            "initial": None,
            "op": "load",
            "args": None,
        },
        {
            "name": "add_new_file_dedupes_and_trims",
            "initial": None,
            "op": "add",
            "args": [" 쿠버네티스 ", "", "WTO", "쿠버네티스"],
        },
        {
            "name": "add_existing_case_sensitive_and_collapse",
            "initial": "- WTO\n",
            "op": "add",
            "args": ["WTO", "Project   Atlas", "project atlas"],
        },
        {
            "name": "add_term_length_boundary_40_41",
            "initial": None,
            "op": "add",
            "args": ["가" * 40, "나" * 41],
        },
        {
            "name": "add_max_300_full",
            "initial": full_300,
            "op": "add",
            "args": ["new", "w001"],
        },
        {
            "name": "add_crlf_existing_keeps_bytes",
            "initial": "# h\r\n- WTO\r\n",
            "op": "add",
            "args": ["WTO"],
        },
        {
            "name": "add_crlf_new_rewrites_lf",
            "initial": "# h\r\n- WTO\r\n",
            "op": "add",
            "args": ["OECD"],
        },
        {
            "name": "add_no_trailing_newline",
            "initial": "- WTO",
            "op": "add",
            "args": ["OECD"],
        },
        {
            "name": "remove_multiple_lines_same_term",
            "initial": "# h\n- WTO\n* WTO\n  - WTO  \n- OECD\n",
            "op": "remove",
            "args": ["WTO"],
        },
        {
            "name": "remove_missing_file_does_not_create",
            "initial": None,
            "op": "remove",
            "args": ["WTO"],
        },
        {
            "name": "remove_absent_term_keeps_crlf",
            "initial": "# h\r\n- WTO\r\n",
            "op": "remove",
            "args": ["OECD"],
        },
        {
            "name": "rename_keeps_marker_and_indent",
            "initial": "# h\n  * 김철수  \n- OECD\n",
            "op": "rename",
            "args": {"old": "김철수", "new": " 김철호 "},
        },
        {
            "name": "rename_into_existing_drops_old",
            "initial": "- 김철호\n- OECD2\n",
            "op": "rename",
            "args": {"old": "김철호", "new": "OECD2"},
        },
        {
            "name": "rename_same_term_noop",
            "initial": "- WTO\r\n",
            "op": "rename",
            "args": {"old": "WTO", "new": " WTO "},
        },
        {
            "name": "rename_empty_new_error",
            "initial": "- WTO\n",
            "op": "rename",
            "args": {"old": "WTO", "new": "   "},
        },
        {
            "name": "rename_too_long_41_error",
            "initial": "- WTO\n",
            "op": "rename",
            "args": {"old": "WTO", "new": "가" * 41},
        },
        {
            "name": "rename_missing_old_noop",
            "initial": "- WTO\r\n",
            "op": "rename",
            "args": {"old": "OECD", "new": "WHO"},
        },
        {
            "name": "rename_missing_file_noop",
            "initial": None,
            "op": "rename",
            "args": {"old": "WTO", "new": "WHO"},
        },
        {
            "name": "load_fullwidth_and_nbsp_spaces",
            "initial": "\u3000-\u00a0WTO\u3000\n*\u3000김철수\u00a0\n",
            "op": "load",
            "args": None,
        },
        {
            "name": "remove_fullwidth_and_nbsp_spaces",
            "initial": "\u3000-\u00a0WTO\u3000\n*\u3000김철수\u00a0\n",
            "op": "remove",
            "args": ["\u3000WTO\u00a0"],
        },
        {
            "name": "rename_duplicate_old_lines_collapses_to_one",
            "initial": "- A\n- A\n",
            "op": "rename",
            "args": {"old": "A", "new": "C"},
        },
        {
            "name": "load_unicode_line_separator_2028",
            "initial": "- WTO\u2028- OECD\n",
            "op": "load",
            "args": None,
        },
        {
            "name": "add_unicode_line_separator_2028",
            "initial": "- WTO\u2028- OECD\n",
            "op": "add",
            "args": ["WHO"],
        },
    ]


def run_case(case: dict[str, Any]) -> tuple[dict[str, Any], str | None]:
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "glossary.md"
        if case["initial"] is not None:
            path.write_bytes(case["initial"].encode("utf-8"))

        op = case["op"]
        args = case["args"]
        if op == "load":
            result: dict[str, Any] = {"terms": store.load_glossary(path)}
        elif op == "add":
            before = store.load_glossary(path)
            skipped: list[str] = []
            added_count = store.add_glossary_terms(path, list(args), skipped)
            after = store.load_glossary(path)
            added = after[len(before):]
            assert len(added) == added_count, (case["name"], added, added_count)
            result = {"added": added, "skipped": skipped}
        elif op == "remove":
            removed = store.remove_glossary_terms(path, list(args))
            result = {"removed": removed}
        elif op == "rename":
            try:
                changed = store.rename_glossary_term(path, args["old"], args["new"])
                result = {"changed": changed}
            except ValueError:
                result = {"error": "invalid_term"}
        else:
            raise ValueError(f"unknown op: {op}")

        expected = path.read_bytes().decode("utf-8") if path.exists() else None
        return result, expected


def build_glossary_fixture() -> dict[str, Any]:
    prev_lang = os.environ.pop("TRACTUS_LANG", None)
    try:
        cases_out = []
        for case in _glossary_cases():
            result, expected = run_case(case)
            cases_out.append({**case, "result": result, "expected": expected})
        return {
            "header": store._glossary_header(),
            "term_max": store.GLOSSARY_TERM_MAX,
            "max": store.GLOSSARY_MAX,
            "hotwords_max": asr.HOTWORDS_MAX,
            "cases": cases_out,
        }
    finally:
        if prev_lang is not None:
            os.environ["TRACTUS_LANG"] = prev_lang


def main() -> None:
    OUT_PATH.parent.mkdir(parents=True, exist_ok=True)
    fixture = build_glossary_fixture()
    OUT_PATH.write_text(json.dumps(fixture, ensure_ascii=False, indent=1) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    main()
