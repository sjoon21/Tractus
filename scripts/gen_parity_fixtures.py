"""Python 코어 기준으로 Rust(`crates/tractus-core`, `crates/tractus-onnx`) 동등성 골든 픽스처를 생성한다.

실행: `.venv/bin/python scripts/gen_parity_fixtures.py` (또는 `uv run python scripts/gen_parity_fixtures.py`)
결과: `tests/fixtures/parity/{glossary,itn,asr_text,mel}.json` (결정적 출력 — 다시 돌려도 diff가 없어야 한다)
"""

from __future__ import annotations

import json
import os
import tempfile
from pathlib import Path
from typing import Any

from tractus import asr, asr_onnx, itn, store, vad, vad_onnx

ROOT = Path(__file__).resolve().parent.parent
OUT_DIR = ROOT / "tests" / "fixtures" / "parity"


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


def run_glossary_case(case: dict[str, Any]) -> tuple[dict[str, Any], str | None]:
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
            result, expected = run_glossary_case(case)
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


def build_itn_fixture() -> dict[str, Any]:
    inputs = [
        "점유율이 삼십 프로 정도",
        "이천이십육 년 계획",
        "예산은 삼십오만 원입니다",
        "오조 원 규모",
        "삼억 오천만 원",
        "회의는 삼십 분 동안",
        "육 프로를 넘으면",
        "칠 명이 왔고 오 분 쉬고",
        "삼월에 사층에서",
        "이번 주에 이 시간에 이 분이",
        "구조를 바꾸고 오만하게",
        "일시 정지하고 일단 일대 일로",
        "오세요 사위 사명 사원 사번",
        "사실 오늘 사람들이 구분해",
        "두 번 세 가지",
        "백 프로 십 분 이십 명",
        "삼십 이백오십",
        "오십견 삼천리 만 원",
        "이십일 일",
        "공조 체계와 구조 개선 일조 원",
        "오 박사 삼 개발 일 배포 사 회의",
        "삼 년이 지나 오십 명씩 이십 분간",
        "hello 123",
        "WTO 2026 plan",
        "이천만 일",
        "삼억 이천만 일",
        "이십일일",
        "오일",
        "삼일",
        "삼 일",
        "이천만 ",
        "만 이천 원",
        "백분율과 십시일반",
        "영 점 오 퍼센트 상승, 구십구%",
        "백만 천만 억 원 오억원",
    ]
    return {"cases": [{"input": s, "expected": itn.korean_numbers(s)} for s in inputs]}


def build_asr_text_fixture() -> dict[str, Any]:
    prompt_cases = [
        {"n_audio": 3, "language": "Korean", "hotwords": ["WTO", " 쿠버네티스 ", ""]},
        {"n_audio": 1, "language": None, "hotwords": []},
        {"n_audio": 2, "language": "korean", "hotwords": ["WTO"]},
        {"n_audio": 2, "language": "ENGLISH", "hotwords": []},
        {"n_audio": 1, "language": "Klingon", "hotwords": []},
    ]
    parse_lang_inputs = [
        "language Korean<asr_text>안녕하세요",
        "language Chinese <asr_text> 你好",
        "language Korean<asr_text>",
        "",
        "그냥 글",
        "말하길 language Korean<asr_text>x",
    ]
    loop_inputs = [
        "조사를 하며 조사를 하며 조사를 하며 조사를 하며",
        "준비해 조사를 하며 조사를 하며 조사를 하며 끝",
        "한국어의 동일한 의미입니다. 한국어의 동일한 의미입니다. 한국어의 동일한 의미입니다.",
        "네 네 네 좋습니다",
        "회의를 시작하겠습니다. 오늘 안건은 두 가지입니다.",
        "줄바꿈\n반복입니다줄바꿈\n반복입니다줄바꿈\n반복입니다",
    ]
    echo_cases = [
        {"text": "Kubernetes, Project Atlas, 김민수", "hotwords": ["Kubernetes", "Project Atlas", "김민수"]},
        {"text": "김민수 님이 Kubernetes 클러스터를 Project Atlas 일정에 맞춰 올리기로 했습니다", "hotwords": ["Kubernetes", "Project Atlas", "김민수"]},
        {"text": "Kubernetes Kubernetes", "hotwords": ["Kubernetes", "Project Atlas", "김민수"]},
        {"text": "A B C D", "hotwords": ["A", "A", "B", "C"]},
    ]
    note_term_cases = [
        ["자원 온톨로지 미팅", "GraphRAG로 루트 코즈 찾기, K8s 파드는?"],
        ["녹음 14:05", ""],
        ["Recording 2:05 PM", ""],
        ["온톨로지 온톨로지를"],
        [" ".join(f"용어{chr(0xAC00 + i)}" for i in range(40))],
    ]
    vad_cases = [
        {
            "name": "single_span_padded",
            "probs": [0.0] * 10 + [0.9] * 20 + [0.0] * 30,
            "audio_len": 60 * 512,
        },
        {
            "name": "short_gap_bridged_and_neg_threshold",
            "probs": [0.0] * 10 + [0.9] * 10 + [0.4] * 20 + [0.0] * 40,
            "audio_len": 80 * 512,
        },
        {
            "name": "speech_until_end_clamped",
            "probs": [0.0] * 5 + [0.9] * 25,
            "audio_len": 30 * 512 - 100,
        },
    ]
    vad_out = []
    for c in vad_cases:
        sp = vad_onnx.timestamps(c["probs"], c["audio_len"])
        vad_out.append({
            **c,
            "timestamps": [list(p) for p in sp],
            "merged": [list(p) for p in vad.merge(sp)],
        })

    return {
        "prompts": [
            {**c, "expected": asr_onnx.build_prompt(c["n_audio"], c["language"], c["hotwords"])}
            for c in prompt_cases
        ],
        "parse_language": [
            {"input": s, "expected": list(asr_onnx.parse_language(s))}
            for s in parse_lang_inputs
        ],
        "loops": [
            {"input": s, "has_loop": asr.has_loop(s), "collapsed": asr.collapse_repeats(s)}
            for s in loop_inputs
        ],
        "echoes": [
            {**c, "expected": asr.echoes_hotwords(c["text"], c["hotwords"])}
            for c in echo_cases
        ],
        "note_terms": [
            {"inputs": xs, "expected": asr.note_terms(*xs)}
            for xs in note_term_cases
        ],
        "vad": vad_out,
    }


def synth_mel_pcm(n: int, mode: int):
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


def build_mel_fixture() -> dict[str, Any]:
    cases_spec = [
        ("short_3200", 3200, 0),
        ("unaligned_8050", 8050, 1),
        ("one_sec_16000", 16000, 0),
    ]
    cases = []
    for name, length, mode in cases_spec:
        mel = asr_onnx.log_mel(synth_mel_pcm(length, mode))
        cases.append({
            "name": name,
            "len": length,
            "mode": mode,
            "shape": list(mel.shape),
            "mel": [round(float(v), 6) for v in mel.reshape(-1).tolist()],
        })
    return {"cases": cases}


def _write(name: str, data: dict[str, Any], *, compact: bool = False) -> None:
    text = (
        json.dumps(data, ensure_ascii=False, separators=(",", ":"))
        if compact
        else json.dumps(data, ensure_ascii=False, indent=1)
    )
    (OUT_DIR / name).write_text(text + "\n", encoding="utf-8", newline="\n")


def main() -> None:
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    _write("glossary.json", build_glossary_fixture())
    _write("itn.json", build_itn_fixture())
    _write("asr_text.json", build_asr_text_fixture())
    _write("mel.json", build_mel_fixture(), compact=True)


if __name__ == "__main__":
    main()
