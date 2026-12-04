//! `phase1d.json` 골든 픽스처 대비 `tractus-core::ask` 및 `tractus-index::ask_search` 1:1 동등성 검증.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};
use tractus_core::ask::{
    build_messages, cite_label, finalize, is_recap, memo_sources, parse_request, summary_items,
    transcript_sources, trim_history, AskWords, ChatTurn,
};
use tractus_index::ask_search::{global_sources, recap_sources, search_sources};
use tractus_index::{Index, SearchFilter};

fn tmp_dir(tag: &str) -> PathBuf {
    let ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!("tractus_p1d_{tag}_{ns}"));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn copy_dir_all(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for entry in fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        let target = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_all(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn find_meeting_dir(meetings: &Path, mid: &str) -> PathBuf {
    fs::read_dir(meetings)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(mid))
        })
        .expect("eval meeting dir")
}

#[test]
fn ask_rules_and_search_retrieval_match_python_golden_fixture() {
    let doc: Value = serde_json::from_str(include_str!("../../../tests/fixtures/parity/phase1d.json"))
        .expect("valid phase1d.json");

    let words = AskWords::korean();
    for case in doc["parse_request"].as_array().unwrap() {
        let input = case["input"].as_str().unwrap();
        let expected_ok = case["ok"].as_bool().unwrap();
        match parse_request(input) {
            Ok((q, hist)) => {
                assert!(expected_ok, "expected err for {input}");
                assert_eq!(q, case["question"].as_str().unwrap());
                assert_eq!(json!(hist), case["history"]);
            }
            Err(e) => {
                assert!(!expected_ok, "unexpected err {e} for {input}");
                let _ = e.format_with(&words);
            }
        }
    }

    let turns_10: Vec<Value> = (0..10)
        .map(|i| {
            json!({
                "role": if i % 2 == 0 { "user" } else { "assistant" },
                "content": format!("m{i}")
            })
        })
        .collect();
    assert_eq!(
        json!(trim_history(&Value::Array(turns_10)).unwrap()),
        doc["trim_history"]["turns_10"]
    );
    let turns_budget = json!([
        {"role": "user", "content": "가".repeat(7000)},
        {"role": "assistant", "content": "나".repeat(7000)},
    ]);
    assert_eq!(
        json!(trim_history(&turns_budget).unwrap()),
        doc["trim_history"]["turns_budget"]
    );

    for case in doc["is_recap"].as_array().unwrap() {
        let q = case["question"].as_str().unwrap();
        let dated = case["dated"].as_bool().unwrap();
        let expected = case["expected"].as_bool().unwrap();
        assert_eq!(is_recap(q, dated), expected, "is_recap({q:?}, {dated})");
    }

    for case in doc["cite_label"].as_array().unwrap() {
        assert_eq!(
            cite_label(
                case["title"].as_str().unwrap(),
                case["where"].as_str().unwrap(),
            ),
            case["expected"].as_str().unwrap()
        );
    }

    // Eval meetings 복사 + 동일 변경 후 search / recap / global_sources / build_messages 대조
    let eval = &doc["eval"];
    let budget_id = eval["budget_id"].as_str().unwrap();
    let mobile_id = eval["mobile_id"].as_str().unwrap();
    let daon_id = eval["daon_id"].as_str().unwrap();

    let home = tmp_dir("eval");
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let eval_src = manifest.join("../../tests/fixtures/eval/meetings");
    copy_dir_all(&eval_src, &home.join("meetings"));

    let budget_dir = find_meeting_dir(&home.join("meetings"), budget_id);
    let mobile_dir = find_meeting_dir(&home.join("meetings"), mobile_id);
    let daon_dir = find_meeting_dir(&home.join("meetings"), daon_id);

    fs::create_dir_all(budget_dir.join("summaries")).unwrap();
    fs::write(
        budget_dir.join("summaries/minutes.json"),
        serde_json::to_string(&json!({
            "schema_version": 2,
            "kind": "minutes",
            "summary": [{"text": "예산 회의", "segment_ids": ["s0001"]}],
            "topics": [{"title": "GPU", "agreed": [{"text": "클라우드 GPU로 간다", "segment_ids": ["s0008"]}], "discussed": []}],
            "actions": [{"text": "backend 채용 공고 게시", "segment_ids": ["s0011"], "owner": "정하은", "team": null, "due": null}],
        }))
        .unwrap(),
    )
    .unwrap();
    let mut budget_tr: Value =
        serde_json::from_str(&fs::read_to_string(budget_dir.join("transcript.json")).unwrap())
            .unwrap();
    budget_tr["memo"] = json!([{"id": "m0001", "line": 1, "text": "메모: 예산 상한 3억 재확인"}]);
    fs::write(
        budget_dir.join("transcript.json"),
        serde_json::to_string_pretty(&budget_tr).unwrap(),
    )
    .unwrap();

    assert_eq!(json!(summary_items(&budget_dir)), eval["summary_items_budget"]);
    assert_eq!(json!(summary_items(&mobile_dir)), eval["summary_items_mobile"]);

    let tr_srcs = transcript_sources(&budget_tr, None, "참석자 {n}");
    assert_eq!(json!(tr_srcs), eval["transcript_sources_budget"]);
    assert_eq!(json!(memo_sources(&budget_tr, None)), eval["memo_sources_budget"]);

    let mut idx = Index::open(&home).unwrap();
    idx.sync_keywords().unwrap();

    let src_kw = search_sources(
        &mut idx,
        None,
        "edge n-gram analyzer",
        &[],
        &SearchFilter::default(),
        "참석자 {n}",
    )
    .unwrap();
    assert_eq!(json!(src_kw), eval["search_sources_keyword"]);

    let hist = vec![
        ChatTurn {
            role: "user".into(),
            content: "Redis 캐시는 누가 맡았어?".into(),
        },
        ChatTurn {
            role: "assistant".into(),
            content: "오태양 님입니다 [s0007].".into(),
        },
    ];
    let src_followup = search_sources(
        &mut idx,
        None,
        "그럼 그건 언제까지야?",
        &hist,
        &SearchFilter::default(),
        "참석자 {n}",
    )
    .unwrap();
    assert_eq!(json!(src_followup), eval["search_sources_followup"]);

    let dated_filter = SearchFilter {
        date_from: Some("2026-09-01"),
        ..Default::default()
    };
    let src_dated = search_sources(
        &mut idx,
        None,
        "edge n-gram analyzer",
        &[],
        &dated_filter,
        "참석자 {n}",
    )
    .unwrap();
    assert_eq!(json!(src_dated), eval["search_sources_date_from"]);

    let scope_set: HashSet<String> = [budget_id.to_string(), mobile_id.to_string()]
        .into_iter()
        .collect();
    let scope_filter = SearchFilter {
        meeting_ids: Some(&scope_set),
        ..Default::default()
    };
    let src_global_scope = global_sources(
        &mut idx,
        None,
        "모든 노트의 할 일",
        &[],
        &scope_filter,
        None,
        "참석자 {n}",
    )
    .unwrap();
    assert_eq!(json!(src_global_scope), eval["global_sources_scope"]);

    let empty_set: HashSet<String> = HashSet::new();
    let empty_filter = SearchFilter {
        meeting_ids: Some(&empty_set),
        ..Default::default()
    };
    let src_empty = global_sources(
        &mut idx,
        None,
        "예산",
        &[],
        &empty_filter,
        None,
        "참석자 {n}",
    )
    .unwrap();
    assert_eq!(json!(src_empty), eval["global_sources_empty"]);

    // recap_sources: DAON summary 삭제 + MOBILE summary에 없는 s0999 설정
    fs::remove_file(daon_dir.join("summary.json")).unwrap();
    let mut mob_sum: Value =
        serde_json::from_str(&fs::read_to_string(mobile_dir.join("summary.json")).unwrap())
            .unwrap();
    mob_sum["decisions"][0]["segment_ids"] = json!(["s0999"]);
    fs::write(
        mobile_dir.join("summary.json"),
        serde_json::to_string(&mob_sum).unwrap(),
    )
    .unwrap();

    let sep_filter = SearchFilter {
        date_from: Some("2026-09-01"),
        date_to: Some("2026-09-30"),
        ..Default::default()
    };
    let src_sep = recap_sources(
        &mut idx,
        None,
        "9월 결정사항 정리해 줘",
        &[],
        &sep_filter,
        None,
        "참석자 {n}",
    )
    .unwrap();
    assert_eq!(json!(src_sep), eval["recap_sources_sep"]);

    let jul_filter = SearchFilter {
        date_from: Some("2026-07-01"),
        date_to: Some("2026-07-31"),
        ..Default::default()
    };
    let src_jul = global_sources(
        &mut idx,
        None,
        "7월에 결정한 것은?",
        &[],
        &jul_filter,
        None,
        "참석자 {n}",
    )
    .unwrap();
    assert_eq!(json!(src_jul), eval["global_sources_jul"]);

    let msg_meeting = build_messages(
        "GPU 서버는?",
        &[
            ChatTurn {
                role: "user".into(),
                content: "이전 질문".into(),
            },
            ChatTurn {
                role: "assistant".into(),
                content: "이전 답".into(),
            },
        ],
        &tr_srcs,
        "meeting",
        Some("2026-11-13"),
        &words.no_evidence,
    );
    assert_eq!(json!(msg_meeting), eval["messages_meeting"]);

    let msg_global_recap = build_messages(
        "7월에 결정한 것은?",
        &[],
        &src_jul,
        "global",
        Some("2026-11-13"),
        &words.no_evidence,
    );
    assert_eq!(json!(msg_global_recap), eval["messages_global_recap"]);

    for case in eval["finalize"].as_array().unwrap() {
        let name = case["name"].as_str().unwrap();
        let ans = case["answer"].as_str().unwrap();
        let scope = case["scope"].as_str().unwrap();
        let srcs = case["sources"].as_array().unwrap();
        let (got_ans, got_cites) = finalize(ans, srcs, scope);
        assert_eq!(got_ans, case["expected_answer"].as_str().unwrap(), "{name}");
        assert_eq!(json!(got_cites), case["expected_citations"], "{name}");
    }

    let _ = fs::remove_dir_all(&home);
}
