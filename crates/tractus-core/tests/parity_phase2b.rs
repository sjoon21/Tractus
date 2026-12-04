//! Python `voices.py` (Kaldi fbank · clips · match · profiles) 및 `store` 목소리 제안·삭제(`phase2b.json`) 동등성 검증.

use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::f64::consts::PI;
use std::fs;
use std::path::{Path, PathBuf};
use tractus_core::fbank::kaldi_fbank;
use tractus_core::store::{apply_suggestions, forget_person};
use tractus_core::voices::{
    clips, enroll, forget, match_speakers_with_params, needs_reenroll, usable_people, VoicePerson,
    VoiceProfiles, MAX_SAMPLES,
};

fn fixture_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("tests/fixtures/parity/phase2b.json")
}

fn synth_mel_pcm(n: usize, mode: usize) -> Vec<f32> {
    if mode == 2 {
        let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut out = Vec::with_capacity(n);
        for _ in 0..n {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let sample = ((((state >> 33) as f64) / 2_147_483_648.0) - 0.5) * 0.2;
            out.push(sample as f32);
        }
        return out;
    }
    (0..n)
        .map(|i| {
            let t = (i as f64) / 16000.0;
            let v = if mode == 0 {
                0.25 * (2.0 * PI * 440.0 * t).sin()
                    + 0.15 * (2.0 * PI * 1760.0 * t).cos()
                    + 0.10 * (2.0 * PI * 3520.0 * t + 0.7).sin()
            } else {
                0.20 * (2.0 * PI * 120.0 * t).sin()
                    + 0.15 * (2.0 * PI * 900.0 * t + 0.3).cos()
                    + 0.10 * (2.0 * PI * 5200.0 * t).sin()
            };
            v as f32
        })
        .collect()
}

#[derive(Deserialize)]
struct Phase2bFixture {
    model_id: String,
    fbank: Vec<FbankCase>,
    clips: Vec<ClipsCase>,
    #[serde(rename = "match")]
    matches: Vec<MatchCase>,
    store: StoreCases,
    profiles: ProfilesCases,
}

#[derive(Deserialize)]
struct FbankCase {
    name: String,
    len: usize,
    mode: usize,
    shape: [usize; 2],
    fbank: Vec<f32>,
}

#[derive(Deserialize)]
struct ClipsCase {
    segments: Vec<Value>,
    label: String,
    expected: Vec<[f64; 2]>,
}

#[derive(Deserialize)]
struct MatchCase {
    name: String,
    speaker_embs: BTreeMap<String, Vec<f32>>,
    people: Vec<VoicePerson>,
    dismissed: BTreeMap<String, Vec<String>>,
    threshold: f64,
    margin: f64,
    expected: Value,
}

#[derive(Deserialize)]
struct StoreCases {
    base: Value,
    suggestions_in: BTreeMap<String, Value>,
    apply_suggestions_expected: Value,
    forget_gone: Vec<String>,
    forget_base_expected: Value,
    legacy: Value,
    forget_legacy_expected: Value,
}

#[derive(Deserialize)]
struct ForgetResult {
    gone: Vec<String>,
    left: VoiceProfiles,
}

#[derive(Deserialize)]
struct ProfilesCases {
    old_needs_reenroll: bool,
    old_usable: Vec<VoicePerson>,
    sample_emb: Vec<f32>,
    enrolled_rounded_embedding: Vec<f32>,
    enrolled_model: String,
    enrolled_names: Vec<String>,
    for_forget: VoiceProfiles,
    forget_by_name: ForgetResult,
    forget_by_id: ForgetResult,
    forget_missing: ForgetResult,
}

fn load_fixture() -> Phase2bFixture {
    let raw = fs::read_to_string(fixture_path()).expect("read phase2b.json");
    serde_json::from_str(&raw).expect("parse phase2b.json")
}

#[test]
fn kaldi_fbank_matches_python_fixture_within_1e4() {
    let fx = load_fixture();
    for case in &fx.fbank {
        let pcm = synth_mel_pcm(case.len, case.mode);
        let (frames, got) = kaldi_fbank(&pcm);
        let bins = if frames == 0 { 80 } else { got.len() / frames };
        assert_eq!([frames, bins], case.shape, "shape mismatch in {}", case.name);
        assert_eq!(got.len(), case.fbank.len(), "len mismatch in {}", case.name);
        let mut max_diff = 0.0_f32;
        let mut sum_diff = 0.0_f64;
        for (a, b) in got.iter().zip(case.fbank.iter()) {
            let d = (a - b).abs();
            max_diff = max_diff.max(d);
            sum_diff += d as f64;
        }
        let mean_diff = if got.is_empty() {
            0.0
        } else {
            sum_diff / (got.len() as f64)
        };
        assert!(
            mean_diff < 1e-4,
            "fbank mean_abs_diff={mean_diff} in {} >= 1e-4",
            case.name
        );
        let max_limit = if case.mode == 2 || case.len <= 400 {
            1e-4
        } else {
            2e-3
        };
        assert!(
            max_diff < max_limit,
            "fbank max_abs_diff={max_diff} in {} >= {max_limit}",
            case.name
        );
    }
}

#[test]
fn voices_clips_match_store_and_profiles_match_python_fixture() {
    let fx = load_fixture();

    for c in &fx.clips {
        let got: Vec<[f64; 2]> = clips(&c.segments, &c.label)
            .into_iter()
            .map(|(s, e)| [s, e])
            .collect();
        assert_eq!(got, c.expected, "clips mismatch for {}", c.label);
    }

    for mc in &fx.matches {
        let embs: Vec<(String, Vec<f32>)> = mc
            .speaker_embs
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let dismissed: BTreeMap<String, HashSet<String>> = mc
            .dismissed
            .iter()
            .map(|(k, vs)| (k.clone(), vs.iter().cloned().collect()))
            .collect();
        let got = match_speakers_with_params(&embs, &mc.people, &dismissed, mc.threshold, mc.margin);
        assert_eq!(
            serde_json::to_value(got).unwrap(),
            mc.expected,
            "match mismatch in {}",
            mc.name
        );
    }

    let got_applied = apply_suggestions(&fx.store.base, &fx.store.suggestions_in);
    assert_eq!(got_applied, fx.store.apply_suggestions_expected);

    let gone: HashSet<String> = fx.store.forget_gone.iter().cloned().collect();
    assert_eq!(forget_person(&fx.store.base, &gone), fx.store.forget_base_expected);
    assert_eq!(
        forget_person(&fx.store.legacy, &gone),
        fx.store.forget_legacy_expected
    );

    let old_prof = VoiceProfiles {
        version: 1,
        model: "other-model".to_string(),
        people: fx.profiles.for_forget.people[..1].to_vec(),
    };
    assert_eq!(needs_reenroll(&old_prof), fx.profiles.old_needs_reenroll);
    assert_eq!(usable_people(&old_prof), fx.profiles.old_usable);

    let (mut enrolled_fresh, p_new) = enroll(&old_prof, "김영희", &fx.profiles.sample_emb, "m1");
    assert_eq!(enrolled_fresh.model, fx.profiles.enrolled_model);
    assert_eq!(enrolled_fresh.model, fx.model_id);
    assert_eq!(
        enrolled_fresh
            .people
            .iter()
            .map(|p| p.name.clone())
            .collect::<Vec<_>>(),
        fx.profiles.enrolled_names
    );
    assert_eq!(
        p_new.samples[0].embedding,
        fx.profiles.enrolled_rounded_embedding
    );

    // 동일 이름 7회 연속 등록 -> ID 유지 + 최신 5개만 보관
    let first_id = p_new.id.clone();
    for i in 2..=7 {
        let (next, updated) = enroll(&enrolled_fresh, "김영희", &fx.profiles.sample_emb, &format!("m{i}"));
        assert_eq!(updated.id, first_id);
        enrolled_fresh = next;
    }
    let mids: Vec<&str> = enrolled_fresh.people[0]
        .samples
        .iter()
        .map(|s| s.meeting_id.as_str())
        .collect();
    assert_eq!(mids.len(), MAX_SAMPLES);
    assert_eq!(mids, vec!["m3", "m4", "m5", "m6", "m7"]);

    let (left_name, gone_name) = forget(&fx.profiles.for_forget, "홍길동");
    assert_eq!(gone_name, fx.profiles.forget_by_name.gone);
    assert_eq!(left_name, fx.profiles.forget_by_name.left);

    let (left_id, gone_id) = forget(&fx.profiles.for_forget, "P2");
    assert_eq!(gone_id, fx.profiles.forget_by_id.gone);
    assert_eq!(left_id, fx.profiles.forget_by_id.left);

    let (left_miss, gone_miss) = forget(&fx.profiles.for_forget, "없는사람");
    assert_eq!(gone_miss, fx.profiles.forget_missing.gone);
    assert_eq!(left_miss, fx.profiles.forget_missing.left);
}
