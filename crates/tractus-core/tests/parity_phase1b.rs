//! `phase1b.json` 골든 픽스처 대비 `tractus-core` Phase 1-B 모듈 1:1 동등성 및 동작 검증.

use serde_json::{json, Value};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};
use tractus_core::attach::{
    check_target, convert as attach_convert, finish_append, read_attach_target, remap_chat,
    remap_generic, remap_summary, AttachError,
};
use tractus_core::deferred::{check_recorded, finish_convert, note_tracks, read_recording, recorded_transcript, DeferredError};
use tractus_core::docx::{DocxBuilder, DocxError};
use tractus_core::export::{render_export, ExportError, ExportWords};
use tractus_core::obsidian::{render as obsidian_render, safe_name, send as obsidian_send, ObsidianWords};
use tractus_core::organize::{
    apply_meta, clean_folder_name, clean_tag, clean_tags, create_folder, delete_folder,
    folder_parts, fold, list_notes, load_folders, move_folder, rename_folder, OrganizeError,
};
use tractus_core::sample_note::{build as sample_build, create as sample_create};
use tractus_core::store::{read_transcript, save_transcript, DocWords};
use tractus_core::summary_io::{
    enhance_prompt_hash, enhance_sources, enhance_to_sections, render_generic_md,
    render_summary_md, SummaryWords,
};

fn tmp_dir(tag: &str) -> std::path::PathBuf {
    let uniq = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let d = std::env::temp_dir().join(format!("tractus_p1b_{tag}_{uniq}"));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn hex_decode(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

#[test]
fn export_matches_python_golden_fixture() {
    let doc: Value = serde_json::from_str(include_str!("../../../tests/fixtures/parity/phase1b.json"))
        .expect("valid phase1b.json");
    let fx = &doc["export"];
    let tmp = tmp_dir("export");
    let home = tmp.join("home");
    let mdir_name = fx["meeting_dir_name"].as_str().unwrap();
    let d = home.join("meetings").join(mdir_name);
    fs::create_dir_all(d.join("summaries")).unwrap();
    fs::create_dir_all(&home).unwrap();
    fs::write(
        home.join("folders.json"),
        serde_json::to_string(&doc["organize"]["folders_parsed"]).unwrap(),
    )
    .ok();
    // Write folders object accurately from phase1b
    fs::write(
        home.join("folders.json"),
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "folders": doc["organize"]["folders_parsed"],
        }))
        .unwrap(),
    )
    .unwrap();

    let dw = DocWords::korean();
    let sw = SummaryWords::korean();
    let ew = ExportWords::korean();

    save_transcript(&d, &fx["note"], &dw).unwrap();
    fs::write(
        d.join("memos.json"),
        serde_json::to_string_pretty(&fx["memos"]).unwrap(),
    )
    .unwrap();
    fs::write(d.join("audio.ogg"), b"OggS fake audio").unwrap();
    fs::write(
        d.join("event.json"),
        serde_json::to_string_pretty(&fx["event"]).unwrap(),
    )
    .unwrap();
    let v1 = &fx["v1_summary"];
    fs::write(
        d.join("summary.json"),
        serde_json::to_string_pretty(v1).unwrap(),
    )
    .unwrap();
    fs::write(
        d.join("summary.md"),
        render_summary_md(
            v1,
            &fx["note"],
            v1["provider"].as_str().unwrap(),
            v1["model"].as_str().unwrap(),
            v1["generated_at"].as_str().unwrap(),
            &sw,
        ),
    )
    .unwrap();

    for (key, field) in [
        ("brief", "v2_brief"),
        ("minutes", "v2_minutes"),
        ("enhanced", "v2_enhanced"),
    ] {
        let sdoc = &fx[field];
        fs::write(
            d.join("summaries").join(format!("{key}.json")),
            serde_json::to_string_pretty(sdoc).unwrap(),
        )
        .unwrap();
        fs::write(
            d.join("summaries").join(format!("{key}.md")),
            render_generic_md(sdoc, &fx["note"], &sw),
        )
        .unwrap();
    }

    assert_eq!(
        String::from_utf8(render_export(&d, "txt", None, None, None, &ew).unwrap()).unwrap(),
        fx["txt"].as_str().unwrap()
    );
    assert_eq!(
        String::from_utf8(render_export(&d, "md", None, None, None, &ew).unwrap()).unwrap(),
        fx["md_legacy"].as_str().unwrap()
    );
    let keys = vec![
        "enhanced".to_string(),
        "brief".to_string(),
        "minutes".to_string(),
    ];
    let parts = HashSet::from([
        "transcript".to_string(),
        "memo".to_string(),
        "marks".to_string(),
    ]);
    assert_eq!(
        String::from_utf8(
            render_export(&d, "md", None, Some(&keys), Some(&parts), &ew).unwrap()
        )
        .unwrap(),
        fx["md_select"].as_str().unwrap()
    );
    assert_eq!(
        String::from_utf8(render_export(&d, "srt", None, None, None, &ew).unwrap()).unwrap(),
        fx["srt"].as_str().unwrap()
    );
    assert_eq!(
        String::from_utf8(render_export(&d, "vtt", None, None, None, &ew).unwrap()).unwrap(),
        fx["vtt"].as_str().unwrap()
    );
    assert_eq!(
        render_export(&d, "csv", None, None, None, &ew).unwrap(),
        hex_decode(fx["csv_hex"].as_str().unwrap())
    );

    let memo_dir = home.join("meetings").join("2026-10-03_memo");
    fs::create_dir_all(&memo_dir).unwrap();
    save_transcript(&memo_dir, &fx["memo_note"], &dw).unwrap();
    assert_eq!(
        String::from_utf8(render_export(&memo_dir, "txt", None, None, None, &ew).unwrap()).unwrap(),
        fx["memo_txt"].as_str().unwrap()
    );
    assert_eq!(
        render_export(&memo_dir, "csv", None, None, None, &ew).unwrap(),
        hex_decode(fx["memo_csv_hex"].as_str().unwrap())
    );
    assert_eq!(
        String::from_utf8(render_export(&memo_dir, "md", None, None, None, &ew).unwrap()).unwrap(),
        fx["memo_md"].as_str().unwrap()
    );
    assert_eq!(
        render_export(&memo_dir, "srt", None, None, None, &ew),
        Err(ExportError::NoSubtitlesMemo)
    );

    // Bundle ZIP entries exact match
    let bundle_bytes = render_export(&d, "bundle", None, None, None, &ew).unwrap();
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bundle_bytes)).unwrap();
    let want_entries = fx["bundle_entries"].as_object().unwrap();
    assert_eq!(z.len(), want_entries.len());
    for i in 0..z.len() {
        let mut f = z.by_index(i).unwrap();
        let mut text = String::new();
        f.read_to_string(&mut text).unwrap();
        let want = want_entries[f.name()].as_str().unwrap();
        if f.name().ends_with(".json") {
            let v_got: Value = serde_json::from_str(&text).unwrap();
            let v_want: Value = serde_json::from_str(want).unwrap();
            assert_eq!(v_got, v_want, "bundle JSON mismatch: {}", f.name());
        } else {
            assert_eq!(text, want, "bundle text mismatch: {}", f.name());
        }
    }

    // DOCX generates valid ZIP with XML parts + validates control chars
    let docx_bytes =
        render_export(&d, "docx", None, Some(&keys), Some(&parts), &ew).unwrap();
    let mut dz = zip::ZipArchive::new(std::io::Cursor::new(docx_bytes)).unwrap();
    assert!(dz.by_name("word/document.xml").is_ok());
    assert!(dz.by_name("word/styles.xml").is_ok());
    assert!(dz.by_name("word/numbering.xml").is_ok());

    let mut bad_builder = DocxBuilder::new();
    bad_builder.add_heading("제목\x01", 0);
    assert!(matches!(bad_builder.finish(), Err(DocxError::InvalidXmlChar('\x01'))));

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn obsidian_and_organize_match_python_golden_fixture() {
    let doc: Value = serde_json::from_str(include_str!("../../../tests/fixtures/parity/phase1b.json"))
        .expect("valid phase1b.json");
    let fx_obs = &doc["obsidian"];
    let fx_org = &doc["organize"];
    let fx_exp = &doc["export"];
    let tmp = tmp_dir("obs_org");
    let home = tmp.join("home");
    let dw = DocWords::korean();
    let sw = SummaryWords::korean();
    let ow = ObsidianWords::korean();

    // Organize unit checks
    for c in fx_org["folds"].as_array().unwrap() {
        assert_eq!(fold(c["in"].as_str().unwrap()), c["expected"].as_str().unwrap());
    }
    for c in fx_org["clean_tags_one"].as_array().unwrap() {
        assert_eq!(
            clean_tag(c["in"].as_str().unwrap()).unwrap(),
            c["expected"].as_str().unwrap()
        );
    }
    assert_eq!(
        clean_tags(&json!([" #Beta ", "alpha", "ALPHA", "", "Beta"])).unwrap(),
        serde_json::from_value::<Vec<String>>(fx_org["clean_tags_list"].clone()).unwrap()
    );
    assert_eq!(
        clean_folder_name("  내\u{200b} 폴더  ").unwrap(),
        fx_org["clean_folder_name"].as_str().unwrap()
    );
    let (patched, meta_out) = apply_meta(
        &json!({"meeting_id": "01X", "title": "t", "favorite": true, "tags": ["Old"]}),
        &json!({"favorite": false, "tags": [" #New ", "new"], "folder": "01FSUB"}),
        &HashSet::from(["01FTOP".to_string(), "01FSUB".to_string()]),
    )
    .unwrap();
    assert_eq!(patched, fx_org["apply_meta_patched"]);
    assert_eq!(serde_json::to_value(meta_out).unwrap(), fx_org["apply_meta_out"]);

    for c in fx_obs["safe_names"].as_array().unwrap() {
        assert_eq!(
            safe_name(
                c["in"].as_str().unwrap(),
                c["limit"].as_u64().unwrap() as usize,
                &ow.untitled
            ),
            c["expected"].as_str().unwrap()
        );
    }

    // Build home with folders, notes, summaries
    let d = home.join("meetings").join(fx_exp["meeting_dir_name"].as_str().unwrap());
    fs::create_dir_all(d.join("summaries")).unwrap();
    fs::write(
        home.join("folders.json"),
        serde_json::to_string_pretty(&json!({
            "version": 1,
            "folders": fx_org["folders_parsed"],
        }))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(
        serde_json::to_value(load_folders(&home)).unwrap(),
        fx_org["folders_parsed"]
    );
    assert_eq!(
        folder_parts(&home, &fx_exp["note"]),
        serde_json::from_value::<Vec<String>>(fx_org["folder_parts"].clone()).unwrap()
    );

    save_transcript(&d, &fx_exp["note"], &dw).unwrap();
    fs::write(
        d.join("memos.json"),
        serde_json::to_string_pretty(&fx_exp["memos"]).unwrap(),
    )
    .unwrap();
    fs::write(d.join("audio.ogg"), b"OggS fake audio").unwrap();
    fs::write(
        d.join("event.json"),
        serde_json::to_string_pretty(&fx_exp["event"]).unwrap(),
    )
    .unwrap();
    let v1 = &fx_exp["v1_summary"];
    fs::write(d.join("summary.json"), serde_json::to_string_pretty(v1).unwrap()).unwrap();
    fs::write(
        d.join("summary.md"),
        render_summary_md(
            v1,
            &fx_exp["note"],
            v1["provider"].as_str().unwrap(),
            v1["model"].as_str().unwrap(),
            v1["generated_at"].as_str().unwrap(),
            &sw,
        ),
    )
    .unwrap();
    for (key, field) in [("brief", "v2_brief"), ("minutes", "v2_minutes"), ("enhanced", "v2_enhanced")] {
        let sdoc = &fx_exp[field];
        fs::write(
            d.join("summaries").join(format!("{key}.json")),
            serde_json::to_string_pretty(sdoc).unwrap(),
        )
        .unwrap();
        fs::write(
            d.join("summaries").join(format!("{key}.md")),
            render_generic_md(sdoc, &fx_exp["note"], &sw),
        )
        .unwrap();
    }

    let memo_id = fx_exp["memo_note"]["meeting_id"].as_str().unwrap();
    let memo_dir = home.join("meetings").join(format!("2026-10-03_예산_메모_{memo_id}"));
    fs::create_dir_all(&memo_dir).unwrap();
    save_transcript(&memo_dir, &fx_exp["memo_note"], &dw).unwrap();

    assert_eq!(
        serde_json::to_value(list_notes(&home, false, &[], None, "created", "desc").unwrap()).unwrap(),
        fx_org["list_notes_desc"]
    );
    assert_eq!(
        serde_json::to_value(
            list_notes(&home, true, &["q4".to_string()], Some("프로젝트"), "title", "asc").unwrap()
        )
        .unwrap(),
        fx_org["list_notes_fav_folder"]
    );

    // Obsidian render + lifecycle
    let mid = fx_exp["note"]["meeting_id"].as_str().unwrap();
    assert_eq!(
        obsidian_render(
            &d,
            &fx_exp["note"],
            &home,
            Some("enhanced"),
            Some(&format!("{mid}.ogg")),
            &ow
        ),
        fx_obs["render_rec"].as_str().unwrap()
    );
    assert_eq!(
        obsidian_render(&memo_dir, &fx_exp["memo_note"], &home, None, None, &ow),
        fx_obs["render_memo"].as_str().unwrap()
    );

    let vault = tmp.join("vault");
    fs::create_dir_all(vault.join(".obsidian")).unwrap();
    let vroot = fs::canonicalize(&vault).unwrap().join("Tractus");

    let r1 = obsidian_send(&d, &fx_exp["note"], &home, &vault, Some("enhanced"), true, false, &ow).unwrap();
    let r2 = obsidian_send(&d, &fx_exp["note"], &home, &vault, Some("enhanced"), true, false, &ow).unwrap();
    let existing_md = fs::read_to_string(&r1.path).unwrap();
    fs::write(&r1.path, format!("{existing_md}\n수정됨\n")).unwrap();
    let r3 = obsidian_send(&d, &fx_exp["note"], &home, &vault, Some("enhanced"), true, false, &ow).unwrap();
    let r4 = obsidian_send(&d, &fx_exp["note"], &home, &vault, Some("enhanced"), true, true, &ow).unwrap();
    let mut renamed = fx_exp["note"].clone();
    renamed["title"] = json!("새 제목: Atlas");
    let r5 = obsidian_send(&d, &renamed, &home, &vault, Some("enhanced"), true, false, &ow).unwrap();

    let got_steps: Vec<Value> = [r1, r2, r3, r4, r5]
        .iter()
        .map(|r| {
            let rel = std::path::Path::new(&r.path)
                .strip_prefix(&vroot)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let arel = r.audio.as_ref().map(|a| {
                std::path::Path::new(a)
                    .strip_prefix(&vroot)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            });
            json!({ "status": r.status, "rel": rel, "audio_rel": arel })
        })
        .collect();
    assert_eq!(Value::Array(got_steps), fx_obs["steps"]);
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(vroot.join(".tractus.json")).unwrap()).unwrap();
    assert_eq!(manifest, fx_obs["manifest"]);

    // Vault inside home refused
    assert!(matches!(
        obsidian_send(&d, &fx_exp["note"], &home, &home, None, false, false, &ow),
        Err(tractus_core::obsidian::ObsidianError::InsideHome)
    ));

    // Folder CRUD cycle + depth + loop + collision rename
    let f1 = create_folder(&home, "새1", None, None).unwrap();
    let f2 = create_folder(&home, "하위", Some(&f1.id), None).unwrap();
    assert_eq!(
        create_folder(&home, "없음", Some("01NOPE"), None),
        Err(OrganizeError::FolderMissing)
    );
    assert_eq!(
        move_folder(&home, &f1.id, Some(&f2.id)),
        Err(OrganizeError::FolderLoop)
    );
    let _ = rename_folder(&home, &f1.id, "바뀐1", &dw).unwrap();
    let del_res = delete_folder(&home, &f1.id, &dw).unwrap();
    assert_eq!(del_res.moved_folders, 1);

    let _ = fs::remove_dir_all(&tmp);
}

#[test]
fn attach_sample_and_deferred_match_python_golden_fixture() {
    let doc: Value = serde_json::from_str(include_str!("../../../tests/fixtures/parity/phase1b.json"))
        .expect("valid phase1b.json");
    let dw = DocWords::korean();
    let sw = SummaryWords::korean();

    // Attach
    let fx_att = &doc["attach"];
    let tmp = tmp_dir("att_smp_def");
    let att_dir = tmp.join("att");
    fs::create_dir_all(att_dir.join("summaries")).unwrap();
    let (conv_note, conv_idmap) = attach_convert(
        &fx_att["old"],
        &fx_att["built"],
        Some("2026-10-03T10:00:00+09:00"),
    )
    .unwrap();
    assert_eq!(serde_json::to_value(&conv_idmap).unwrap(), fx_att["idmap"]);
    assert_eq!(conv_note, fx_att["converted"]);

    let v1_in = json!({
        "schema_version": 1,
        "meeting_id": fx_att["old"]["meeting_id"],
        "provider": doc["export"]["v1_summary"]["provider"],
        "model": doc["export"]["v1_summary"]["model"],
        "generated_at": doc["export"]["v1_summary"]["generated_at"],
        "title": doc["export"]["v1_summary"]["title"],
        "summary": doc["export"]["v1_summary"]["summary"],
        "topics": [{"title": "t", "segment_ids": ["s0001", "s0099"]}],
        "decisions": [{"text": "d", "segment_ids": ["s0001"]}],
        "action_items": [{"task": "a", "owner": Value::Null, "due": Value::Null, "segment_ids": ["s0002"]}],
    });
    fs::write(att_dir.join("summary.json"), serde_json::to_string(&v1_in).unwrap()).unwrap();
    let mut brief_in = doc["export"]["v2_brief"].clone();
    brief_in["meeting_id"] = fx_att["old"]["meeting_id"].clone();
    brief_in["sections"] = json!([{"heading": "h", "style": "bullets", "items": [{"text": "i", "segment_ids": ["s0001", "s0099"], "owner": Value::Null, "due": Value::Null}]}]);
    fs::write(
        att_dir.join("summaries/brief.json"),
        serde_json::to_string(&brief_in).unwrap(),
    )
    .unwrap();
    let mid = fx_att["old"]["meeting_id"].as_str().unwrap();
    fs::write(
        att_dir.join("chat.json"),
        serde_json::to_string(&json!({
            "schema_version": 1,
            "meeting_id": mid,
            "turns": [
                {
                    "question": "q1",
                    "answer": format!("답 [s0002] 그리고 다른 노트 [01OTHERMEETING000000000000#s0001] 및 자기 [{mid}#s0001]"),
                    "citations": [
                        {"meeting_id": mid, "segment_id": "s0002", "start": 0.0, "line": 3},
                        {"meeting_id": "01OTHERMEETING000000000000", "segment_id": "s0001", "start": 1.0, "line": 1},
                    ],
                    "no_evidence": false,
                },
                {
                    "question": "q2",
                    "answer": "없어진 근거 [s0099]",
                    "citations": [{"meeting_id": mid, "segment_id": "s0099", "start": 0.0, "line": 9}],
                    "no_evidence": false,
                },
            ],
        }))
        .unwrap(),
    )
    .unwrap();

    remap_summary(&att_dir, &conv_idmap, &conv_note, &sw).unwrap();
    remap_generic(&att_dir, &conv_idmap, &conv_note, &sw).unwrap();
    remap_chat(&att_dir, &conv_idmap, mid).unwrap();

    let got_sum: Value = serde_json::from_str(&fs::read_to_string(att_dir.join("summary.json")).unwrap()).unwrap();
    assert_eq!(got_sum, fx_att["remapped_summary_json"]);
    assert_eq!(
        fs::read_to_string(att_dir.join("summary.md")).unwrap(),
        fx_att["remapped_summary_md"].as_str().unwrap()
    );
    let got_brief: Value =
        serde_json::from_str(&fs::read_to_string(att_dir.join("summaries/brief.json")).unwrap()).unwrap();
    assert_eq!(got_brief, fx_att["remapped_brief_json"]);
    assert_eq!(
        fs::read_to_string(att_dir.join("summaries/brief.md")).unwrap(),
        fx_att["remapped_brief_md"].as_str().unwrap()
    );
    let got_chat: Value = serde_json::from_str(&fs::read_to_string(att_dir.join("chat.json")).unwrap()).unwrap();
    assert_eq!(got_chat, fx_att["remapped_chat_json"]);

    // attach finish_append guard & read_attach_target
    let rec_dir = tmp.join("rec_att");
    fs::create_dir_all(&rec_dir).unwrap();
    assert_eq!(read_attach_target(&rec_dir), None);
    fs::write(rec_dir.join("attach.json"), r#"{"meeting_id":"01K6X3MEMONOTE000000000000"}"#).unwrap();
    assert_eq!(read_attach_target(&rec_dir).as_deref(), Some("01K6X3MEMONOTE000000000000"));
    assert_eq!(check_target(&conv_note), Err(AttachError::HasAudio));

    let fin_dir = tmp.join("finish_att");
    fs::create_dir_all(&fin_dir).unwrap();
    save_transcript(&fin_dir, &fx_att["old"], &dw).unwrap();
    let (fin_note, fin_ok) = finish_append(&fin_dir, &fx_att["built"], &dw, &sw, Some("2026-10-03T10:00:00+09:00")).unwrap();
    assert!(fin_ok && fin_note == fx_att["converted"]);
    assert_eq!(read_transcript(&fin_dir).unwrap(), fin_note);

    // Sample note + enhance hash
    let fx_smp = &doc["sample_note"];
    let ko_raw: Value = serde_json::from_str(include_str!("../../../src/tractus/sample_note.json")).unwrap();
    let en_raw: Value = serde_json::from_str(include_str!("../../../src/tractus/sample_note_en.json")).unwrap();
    let ko_t = sample_build(&ko_raw, "01SAMPLEKO0000000000000000", "2026-12-04T10:00:00+09:00").unwrap();
    let en_t = sample_build(&en_raw, "01SAMPLEEN0000000000000000", "2026-12-04T10:00:00+09:00").unwrap();
    assert_eq!(ko_t, fx_smp["ko_built"]);
    assert_eq!(en_t, fx_smp["en_built"]);
    assert_eq!(enhance_prompt_hash(false), fx_smp["enhance_prompt_hash_ko"].as_str().unwrap());
    assert_eq!(enhance_prompt_hash(true), fx_smp["enhance_prompt_hash_en"].as_str().unwrap());

    let smp_marks_dir = tmp.join("smp_marks");
    fs::create_dir_all(&smp_marks_dir).unwrap();
    fs::write(smp_marks_dir.join("memos.json"), serde_json::to_string(&ko_raw["marks"]).unwrap()).unwrap();
    let srcs = enhance_sources(&ko_t, &smp_marks_dir);
    let secs = enhance_to_sections(&ko_raw["enhanced"], &ko_t, &srcs, &sw);
    assert_eq!(secs, fx_smp["ko_enhance_sections"]);

    // Full sample create (ko + en zero-Hangul + idempotent)
    let home_ko = tmp.join("home_ko");
    let (sd1, sid1, c1) = sample_create(&home_ko, false, "예시", &dw, &sw).unwrap();
    let (sd2, sid2, c2) = sample_create(&home_ko, false, "예시", &dw, &sw).unwrap();
    assert!(c1 && !c2 && sd1 == sd2 && sid1 == sid2);
    assert!(sd1.join("summary.json").is_file() && sd1.join("summaries/enhanced.json").is_file());

    let home_en = tmp.join("home_en");
    let ew_doc = DocWords {
        not_converted: "Not transcribed yet.".to_string(),
        memo: "Memo".to_string(),
        bookmark: "Bookmark".to_string(),
        speaker: "Speaker {n}".to_string(),
    };
    let (sde, _, ce) = sample_create(&home_en, true, "Sample", &ew_doc, &SummaryWords::english()).unwrap();
    assert!(ce);
    for fname in ["transcript.json", "transcript.md", "transcript.vtt", "summary.md", "summary.json", "summaries/enhanced.md", "summaries/enhanced.json"] {
        let content = fs::read_to_string(sde.join(fname)).unwrap();
        assert!(!content.chars().any(|c| ('가'..='힣').contains(&c)), "Hangul leaked in {fname}");
    }

    // Deferred
    let fx_def = &doc["deferred"];
    let got_rt = recorded_transcript(
        "01REC0",
        "녹음 14:00",
        "2026-10-02T14:00:00+09:00",
        8.0,
        "01RECDIR",
        &"a".repeat(64),
    );
    assert_eq!(got_rt, fx_def["recorded_transcript"]);
    assert!(check_recorded(&got_rt).is_ok());
    assert_eq!(check_recorded(&fx_att["old"]), Err(DeferredError::NotRecordedMemo));
    assert_eq!(check_recorded(&fx_att["converted"]), Err(DeferredError::NotRecordedConverted));

    let def_dir = tmp.join("def_note");
    fs::create_dir_all(def_dir.join("tracks")).unwrap();
    save_transcript(&def_dir, &got_rt, &dw).unwrap();
    fs::write(def_dir.join("tracks/mic.wav"), vec![0u8; 64]).unwrap();
    fs::write(
        def_dir.join("tracks/recording.json"),
        r#"{"started_at":"2026-10-02T14:00:00+09:00","tracks":{"mic":"mic.wav"},"marks":[{"t":1.0,"kind":"memo","text":"hi"}]}"#,
    )
    .unwrap();
    assert!(read_recording(&def_dir.join("tracks/recording.json")).is_ok());
    let (tpaths, tmarks, used_tr) = note_tracks(&def_dir, &got_rt).unwrap();
    assert!(used_tr && tpaths.len() == 1 && tmarks.len() == 1);
    let converted = finish_convert(&def_dir, &fx_att["built"], &dw, Some("2026-10-02T15:00:00+09:00")).unwrap();
    assert!(converted.get("state").is_none() && check_recorded(&converted) == Err(DeferredError::NotRecordedConverted));
    let _ = BTreeMap::<String, String>::new();

    let _ = fs::remove_dir_all(&tmp);
}
