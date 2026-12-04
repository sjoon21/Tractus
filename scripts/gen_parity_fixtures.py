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

from tractus import align, asr, asr_onnx, index, itn, notes, polish, store, vad, vad_onnx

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


def build_store_notes_fixture() -> dict[str, Any]:
    prev_lang = os.environ.pop("TRACTUS_LANG", None)
    try:
        one_lines = ["  hello \t world\n ", "a\x00\x07b\x7fc", "\u3000띄어  쓰기\u00a0테스트\n"]
        dir_names = [
            store.meeting_dir_name("2026-12-04", "주간 회의: A/B*?", "01JABC"),
            store.meeting_dir_name("2026-12-04", "   ", "01JXYZ"),
            store.meeting_dir_name("2026-12-04", "가" * 50, "01JLONG"),
        ]
        yaml_inputs = ["", "plain title", "true", "False", "yes", "123", "2026-12-04", "0x1a", "- dash", "? query", "a: b", "  lead", "trail ", "foo#bar"]
        yaml_cases = [{"input": s, "expected": store._yaml_scalar(s)} for s in yaml_inputs]

        remap_cases = []
        w_old = [
            {"text": "오늘", "start": 0.0, "end": 0.5},
            {"text": "회의는", "start": 0.5, "end": 1.2},
            {"text": "예산", "start": 1.2, "end": 2.0},
            {"text": "검토", "start": 2.0, "end": 2.8},
        ]
        for new_txt in [
            "오늘 미팅은 예산 및 인건비 검토",
            "전체 삭제 후 새로",
            "오늘 회의는 예산 검토",
        ]:
            remap_cases.append({
                "old": w_old,
                "new_text": new_txt,
                "seg_start": 0.0,
                "seg_end": 2.8,
                "expected": align.remap_words(w_old, new_txt, 0.0, 2.8),
            })

        base_transcript = {
            "schema_version": 2,
            "meeting_id": "01TESTMEET",
            "title": "원래 제목",
            "created_at": "2026-12-04T10:00:00+09:00",
            "audio": {"file": "audio.ogg", "duration_sec": 65.4, "source": "mic", "sha256": "abc"},
            "asr": {"model": "qwen3-asr-1.7b-8bit"},
            "speakers": {
                "S1": {"name": None, "suggested": {"person_id": "p1", "name": "홍길동", "score": 0.88}, "dismissed": ["p0"]},
                "S2": {"name": "김철수"},
            },
            "segments": [
                {"id": "s0001", "start": 0.0, "end": 2.8, "text": "오늘 회의는 예산 검토", "lang": "ko", "speaker": "S1", "corrected_text": None, "words": w_old},
                {"id": "s0002", "start": 3.0, "end": 6.0, "text": "a --> b 안내", "lang": "ko", "speaker": "S2", "corrected_text": "수정된 문장", "words": None},
            ],
        }
        spk_seq = []
        cur = base_transcript
        for op, args in [
            ("dismiss", ["S1"]),
            ("set", ["s0002", "new"]),
            ("rename", ["S3", "이영희"]),
            ("merge", ["S1", "S3"]),
        ]:
            cur = store.apply_speaker_edit(cur, op, *args)
            spk_seq.append({"op": op, "args": args, "result": cur})

        text_step1, ch1 = store.apply_text_edits(base_transcript, [
            {"id": "s0001", "text": "오늘 미팅은 예산 및 인건비 검토", "by": "ai"},
        ])
        text_step2, ch2 = store.apply_text_edits(text_step1, [
            {"id": "s0001", "text": "오늘 회의는 예산 검토"},
        ])

        old_lines = [
            {"id": "m0001", "line": 1, "text": "첫 번째 메모 항목"},
            {"id": "m0002", "line": 2, "text": "예산 검토 진행"},
            {"id": "m0003", "line": 3, "text": "인건비 확인 필요"},
        ]
        d_lines1, seq1 = notes.derive_lines("첫 번째 메모 항목\n새로 끼운 줄\n예산 검토 긴급 진행\n", old_lines, 3, "m")
        d_lines2, seq2 = notes.derive_lines("", old_lines, 3, "m")

        memo_note = {
            "schema_version": 2,
            "kind": "memo",
            "meeting_id": "01MEMONOTE",
            "title": "메모 테스트",
            "created_at": "2026-12-04T10:00:00+09:00",
            "audio": {"file": None, "duration_sec": 0, "source": "memo", "sha256": None},
            "body": "첫 줄\n둘째 줄",
            "seg_seq": 2,
            "speakers": {},
            "diarization": None,
            "segments": notes.derive_segments("첫 줄\n둘째 줄")[0],
        }
        memo_after, memo_changed = notes.apply_body(memo_note, "첫 줄\n고친 둘째 줄\n셋째 줄")
        rec_after, rec_changed = notes.apply_body(base_transcript, "메모 한 줄\n메모 두 줄")
        rec_cleared, rec_clear_changed = notes.apply_body(rec_after, "   \n  ")

        with tempfile.TemporaryDirectory() as tmp:
            td = Path(tmp)
            (td / "transcript.json").write_text(json.dumps(rec_after, ensure_ascii=False, indent=1), encoding="utf-8")
            (td / "memos.json").write_text(json.dumps([
                {"t": 1.0, "kind": "memo", "text": "초기 메모"},
                {"t": 4.2, "kind": "bookmark", "text": None},
            ], ensure_ascii=False, indent=1), encoding="utf-8")
            saved_memos = store.save_memos(td, [
                {"t": 4.2, "kind": "bookmark", "text": "ignored"},
                {"t": 1.0, "kind": "memo", "text": "  고친 \n 메모  "},
            ])
            vtt_out = store.render_vtt(rec_after)
            md_rec = store.render_markdown(rec_after, saved_memos, folder="프로젝트")
            md_memo = store.render_markdown(memo_after)

            (td / "polish.json").write_text(json.dumps({
                "schema_version": 1,
                "meeting_id": "01TESTMEET",
                "suggestions": [
                    {"id": "s0001", "start": 0.0, "before": "오늘 회의는 예산 검토", "text": "오늘 미팅", "kind": "word", "flags": []},
                    {"id": "s0002", "start": 3.0, "before": "원문과 달라 무효", "text": "바꿈", "kind": "word", "flags": []},
                ],
            }, ensure_ascii=False, indent=1), encoding="utf-8")
            pol_pending = polish.pending(td, base_transcript)
            pol_rem = polish.resolve(td, base_transcript, {"s0001"})
            pol_exists = (td / "polish.json").exists()

        return {
            "one_lines": [{"input": s, "expected": store.one_line(s)} for s in one_lines],
            "dir_names": [
                {"date": "2026-12-04", "title": "주간 회의: A/*?", "id": "01JABC", "expected": store.meeting_dir_name("2026-12-04", "주간 회의: A/*?", "01JABC")},
                {"date": "2026-12-04", "title": "   ", "id": "01JXYZ", "expected": dir_names[1]},
                {"date": "2026-12-04", "title": "가" * 50, "id": "01JLONG", "expected": dir_names[2]},
            ],
            "yaml": yaml_cases,
            "remap_words": remap_cases,
            "base_transcript": base_transcript,
            "speaker_edits": spk_seq,
            "text_edits": [
                {"transcript": text_step1, "changed": ch1},
                {"transcript": text_step2, "changed": ch2},
            ],
            "derive_lines": [
                {"body": "첫 번째 메모 항목\n새로 끼운 줄\n예산 검토 긴급 진행\n", "old": old_lines, "seq": 3, "prefix": "m", "lines": d_lines1, "next_seq": seq1},
                {"body": "", "old": old_lines, "seq": 3, "prefix": "m", "lines": d_lines2, "next_seq": seq2},
            ],
            "apply_body": {
                "memo_after": memo_after,
                "memo_changed": memo_changed,
                "rec_after": rec_after,
                "rec_changed": rec_changed,
                "rec_cleared": rec_cleared,
                "rec_clear_changed": rec_clear_changed,
            },
            "save_memos": saved_memos,
            "vtt": vtt_out,
            "md_rec": md_rec,
            "md_memo": md_memo,
            "polish": {
                "pending": pol_pending,
                "remaining_after_resolve": pol_rem,
                "file_exists_after": pol_exists,
            },
        }
    finally:
        if prev_lang is not None:
            os.environ["TRACTUS_LANG"] = prev_lang


def build_index_text_fixture() -> dict[str, Any]:
    texts = [
        "오늘은 2026년 1분기 예산을 1,200만 원에서 2.4% 조정했습니다.",
        "Tractus v2.4 검색과 앱은 빠른가? AI/ML 파이프라인",
        "한글 한 글자 컵 물 AI v",
    ]
    queries = [
        "예산은 1,200만 원",
        "앱에서 v2.4 검색",
        "컵 한 잔 2026",
        "---",
    ]
    segs = [
        {"id": f"s{i:04d}", "start": float(i * 10), "end": float(i * 10 + 9), "text": ("가" * 180) + f" {i}", "speaker": "S1"}
        for i in range(1, 5)
    ] + [
        {"id": "s0005", "start": 50.0, "end": 55.0, "text": "   ", "speaker": "S2"},
    ]
    speakers = {"S1": {"name": "김민수"}, "S2": {"name": None}}
    kw = [10, 20, 30, 40]
    strict = [10, 30]
    vec = {20: 0.1, 50: 0.2, 10: 0.3}
    fuse_order, fuse_scores = index.fuse(kw, set(strict), vec)
    rrf_order, rrf_scores = index.rrf([10, 20, 30], [30, 40, 10])

    return {
        "to_index_text": [{"input": s, "expected": index.to_index_text(s)} for s in texts],
        "queries": [
            {"input": q, "strict": index.to_fts_query(q), "relaxed": index.relaxed_query(q)}
            for q in queries
        ],
        "rrf": {
            "lists": [[10, 20, 30], [30, 40, 10]],
            "order": rrf_order,
            "scores": {str(k): round(v, 12) for k, v in rrf_scores.items()},
        },
        "fuse": {
            "kw": kw,
            "strict": strict,
            "vec": [[k, d] for k, d in vec.items()],
            "order": fuse_order,
            "scores": {str(k): round(v, 12) for k, v in fuse_scores.items()},
        },
        "make_chunks": {
            "segments": segs,
            "speakers": speakers,
            "expected": index.make_chunks(segs, speakers),
        },
    }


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
    _write("store_notes.json", build_store_notes_fixture())
    _write("index_text.json", build_index_text_fixture())


if __name__ == "__main__":
    main()
