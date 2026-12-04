//! `store_notes.json` · `index_text.json` 골든 픽스처 대비 `tractus-core` 1:1 동등성 검증.

use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};
use tractus_core::align::{remap_words, Word};
use tractus_core::index_text::{
    fuse, make_chunks, relaxed_query, rrf, to_fts_query, to_index_text, RRF_K, VECTOR_WEIGHT,
};
use tractus_core::notes::{apply_body, derive_lines};
use tractus_core::polish::{pending, resolve};
use tractus_core::store::{
    apply_speaker_edit, apply_text_edits, meeting_dir_name, one_line, render_markdown, render_vtt,
    save_memos, yaml_scalar, DocWords, SpeakerEdit, TextEdit,
};

#[test]
fn store_notes_matches_python_golden_fixture() {
    let doc: Value = serde_json::from_str(include_str!("../../../tests/fixtures/parity/store_notes.json"))
        .expect("valid store_notes.json");

    for c in doc["one_lines"].as_array().unwrap() {
        assert_eq!(
            one_line(c["input"].as_str().unwrap()),
            c["expected"].as_str().unwrap()
        );
    }

    for c in doc["dir_names"].as_array().unwrap() {
        assert_eq!(
            meeting_dir_name(
                c["date"].as_str().unwrap(),
                c["title"].as_str().unwrap(),
                c["id"].as_str().unwrap(),
            ),
            c["expected"].as_str().unwrap()
        );
    }

    for c in doc["yaml"].as_array().unwrap() {
        assert_eq!(
            yaml_scalar(c["input"].as_str().unwrap()),
            c["expected"].as_str().unwrap(),
            "yaml_scalar mismatch for {:?}",
            c["input"]
        );
    }

    for c in doc["remap_words"].as_array().unwrap() {
        let old: Vec<Word> = serde_json::from_value(c["old"].clone()).unwrap();
        let got = remap_words(
            Some(&old),
            c["new_text"].as_str().unwrap(),
            c["seg_start"].as_f64().unwrap(),
            c["seg_end"].as_f64().unwrap(),
        )
        .unwrap();
        let expected: Vec<Word> = serde_json::from_value(c["expected"].clone()).unwrap();
        assert_eq!(got, expected);
    }

    let mut cur = doc["base_transcript"].clone();
    for step in doc["speaker_edits"].as_array().unwrap() {
        let op = step["op"].as_str().unwrap();
        let args = step["args"].as_array().unwrap();
        let edit = match op {
            "dismiss" => SpeakerEdit::Dismiss {
                label: args[0].as_str().unwrap(),
            },
            "set" => SpeakerEdit::Set {
                segment: args[0].as_str().unwrap(),
                label: args[1].as_str().unwrap(),
            },
            "rename" => SpeakerEdit::Rename {
                label: args[0].as_str().unwrap(),
                name: args[1].as_str().unwrap(),
            },
            "merge" => SpeakerEdit::Merge {
                src: args[0].as_str().unwrap(),
                dst: args[1].as_str().unwrap(),
            },
            other => panic!("unexpected op {other}"),
        };
        cur = apply_speaker_edit(&cur, edit).unwrap();
        assert_eq!(cur, step["result"], "speaker edit {op} mismatch");
    }

    let (t1, ch1) = apply_text_edits(
        &doc["base_transcript"],
        &[TextEdit {
            id: "s0001".to_string(),
            text: "오늘 미팅은 예산 및 인건비 검토".to_string(),
            by: Some("ai".to_string()),
        }],
    )
    .unwrap();
    assert_eq!(ch1 as u64, doc["text_edits"][0]["changed"].as_u64().unwrap());
    assert_eq!(t1, doc["text_edits"][0]["transcript"]);

    let (t2, ch2) = apply_text_edits(
        &t1,
        &[TextEdit {
            id: "s0001".to_string(),
            text: "오늘 회의는 예산 검토".to_string(),
            by: None,
        }],
    )
    .unwrap();
    assert_eq!(ch2 as u64, doc["text_edits"][1]["changed"].as_u64().unwrap());
    assert_eq!(t2, doc["text_edits"][1]["transcript"]);

    for c in doc["derive_lines"].as_array().unwrap() {
        let (lines, seq) = derive_lines(
            c["body"].as_str().unwrap(),
            c["old"].as_array().unwrap(),
            c["seq"].as_u64().unwrap() as usize,
            c["prefix"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(serde_json::to_value(lines).unwrap(), c["lines"]);
        assert_eq!(seq as u64, c["next_seq"].as_u64().unwrap());
    }

    let ab = &doc["apply_body"];
    let rec_after = &ab["rec_after"];
    let (got_rec, ch) = apply_body(&doc["base_transcript"], "메모 한 줄\n메모 두 줄").unwrap();
    assert_eq!(ch, ab["rec_changed"].as_bool().unwrap());
    assert_eq!(&got_rec, rec_after);
    let (got_clear, ch_clear) = apply_body(&got_rec, "   \n  ").unwrap();
    assert_eq!(ch_clear, ab["rec_clear_changed"].as_bool().unwrap());
    assert_eq!(got_clear, ab["rec_cleared"]);

    let words = DocWords::korean();
    let uniq = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("tractus_parity_store_{uniq}"));
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("transcript.json"),
        serde_json::to_string_pretty(rec_after).unwrap(),
    )
    .unwrap();
    fs::write(
        dir.join("memos.json"),
        serde_json::to_string(&json!([
            {"t": 1.0, "kind": "memo", "text": "초기 메모"},
            {"t": 4.2, "kind": "bookmark", "text": null},
        ]))
        .unwrap(),
    )
    .unwrap();
    let saved = save_memos(
        &dir,
        &json!([
            {"t": 4.2, "kind": "bookmark", "text": "ignored"},
            {"t": 1.0, "kind": "memo", "text": "  고친 \n 메모  "},
        ]),
        &words,
    )
    .unwrap();
    assert_eq!(Value::Array(saved.clone()), doc["save_memos"]);
    assert_eq!(render_vtt(rec_after, &words), doc["vtt"].as_str().unwrap());
    assert_eq!(
        render_markdown(rec_after, &saved, Some("프로젝트"), &words),
        doc["md_rec"].as_str().unwrap()
    );
    assert_eq!(
        render_markdown(&ab["memo_after"], &[], None, &words),
        doc["md_memo"].as_str().unwrap()
    );

    fs::write(
        dir.join("polish.json"),
        serde_json::to_string(&json!({
            "schema_version": 1,
            "meeting_id": "01TESTMEET",
            "suggestions": [
                {"id": "s0001", "start": 0.0, "before": "오늘 회의는 예산 검토", "text": "오늘 미팅", "kind": "word", "flags": []},
                {"id": "s0002", "start": 3.0, "before": "원문과 달라 무효", "text": "바꿈", "kind": "word", "flags": []},
            ],
        }))
        .unwrap(),
    )
    .unwrap();
    let pol_p = pending(&dir, &doc["base_transcript"]);
    assert_eq!(Value::Array(pol_p), doc["polish"]["pending"]);
    let mut rm_ids = HashSet::new();
    rm_ids.insert("s0001".to_string());
    let rem = resolve(&dir, &doc["base_transcript"], &rm_ids).unwrap();
    assert_eq!(rem as u64, doc["polish"]["remaining_after_resolve"].as_u64().unwrap());
    assert_eq!(
        dir.join("polish.json").exists(),
        doc["polish"]["file_exists_after"].as_bool().unwrap()
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn index_text_matches_python_golden_fixture() {
    let doc: Value = serde_json::from_str(include_str!("../../../tests/fixtures/parity/index_text.json"))
        .expect("valid index_text.json");

    for c in doc["to_index_text"].as_array().unwrap() {
        assert_eq!(
            to_index_text(c["input"].as_str().unwrap()),
            c["expected"].as_str().unwrap()
        );
    }

    for c in doc["queries"].as_array().unwrap() {
        let q = c["input"].as_str().unwrap();
        assert_eq!(to_fts_query(q, "AND"), c["strict"].as_str().unwrap());
        assert_eq!(relaxed_query(q), c["relaxed"].as_str().unwrap());
    }

    let r = &doc["rrf"];
    let l0: Vec<i64> = serde_json::from_value(r["lists"][0].clone()).unwrap();
    let l1: Vec<i64> = serde_json::from_value(r["lists"][1].clone()).unwrap();
    let (rrf_order, rrf_scores) = rrf(&[&l0, &l1], RRF_K);
    let want_rrf_order: Vec<i64> = serde_json::from_value(r["order"].clone()).unwrap();
    assert_eq!(rrf_order, want_rrf_order);
    for (k, v) in r["scores"].as_object().unwrap() {
        let id: i64 = k.parse().unwrap();
        assert!((rrf_scores[&id] - v.as_f64().unwrap()).abs() < 1e-11);
    }

    let f = &doc["fuse"];
    let kw: Vec<i64> = serde_json::from_value(f["kw"].clone()).unwrap();
    let strict_vec: Vec<i64> = serde_json::from_value(f["strict"].clone()).unwrap();
    let strict: HashSet<i64> = strict_vec.into_iter().collect();
    let vec_pairs: Vec<(i64, f64)> = f["vec"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| (row[0].as_i64().unwrap(), row[1].as_f64().unwrap()))
        .collect();
    let (fuse_order, fuse_scores) = fuse(&kw, &strict, Some(&vec_pairs), VECTOR_WEIGHT);
    let want_fuse_order: Vec<i64> = serde_json::from_value(f["order"].clone()).unwrap();
    assert_eq!(fuse_order, want_fuse_order);
    for (k, v) in f["scores"].as_object().unwrap() {
        let id: i64 = k.parse().unwrap();
        assert!((fuse_scores[&id] - v.as_f64().unwrap()).abs() < 1e-11);
    }

    let mc = &doc["make_chunks"];
    let chunks = make_chunks(mc["segments"].as_array().unwrap(), Some(&mc["speakers"]));
    assert_eq!(serde_json::to_value(chunks).unwrap(), mc["expected"]);
}
