//! 실제 `voyagar/KURE-v3-onnx-int8` ONNX 모델 정확도·배치 일관성 검증 (`-- --ignored` 전용).

use std::path::PathBuf;
use tractus_onnx::kure_embed::{LazyKureOnnxEmbedder, DIM, MODEL_DIR};

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

#[test]
#[ignore = "requires local kure-v3-onnx-int8 model and onnxruntime dylib"]
fn real_kure_v3_onnx_matches_reference() {
    let model_dir = std::env::var_os("TRACTUS_KURE_ONNX_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var("HOME").unwrap_or_default())
                .join("Library/Application Support/Tractus/models")
                .join(MODEL_DIR)
        });
    let mut emb = LazyKureOnnxEmbedder::new(model_dir);
    let query = "섭취량에 따라 체중 증가를 유발하는 호르몬은 무엇인가요?";
    let passages = [
        "글루카곤 유사 펩타이드-1(GLP-1)은 식사 후 장에서 분비되는 인크레틴 호르몬으로, 인슐린 분비를 촉진하고 식욕을 억제하여 체중 조절에 중요한 역할을 합니다.",
        "대한민국의 수도는 서울이며, 한강을 중심으로 강남과 강북으로 나뉩니다.",
        "양자 컴퓨터는 큐비트의 중첩과 얽힘 현상을 이용해 기존 컴퓨터보다 특정 연산을 훨씬 빠르게 수행합니다.",
    ];

    let q = emb.embed(&[query], true).expect("kure onnx query");
    let p_batch = emb.embed(&passages, false).expect("kure onnx passages batch");
    let p_single = emb.embed(&[passages[1]], false).expect("kure onnx passage single");

    assert_eq!(q[0].len(), DIM);
    let scores: Vec<f32> = p_batch.iter().map(|v| dot(&q[0], v)).collect();
    let batch_cos = dot(&p_batch[1], &p_single[0]);
    eprintln!("KURE-v3 ONNX scores (1024d): {scores:?}, batch_cos={batch_cos:.6}");
    assert!(scores[0] > 0.30 && scores[0] > scores[1] + 0.25 && scores[0] > scores[2] + 0.25, "scores={scores:?}");
    assert!(scores[1].abs() < 0.10 && scores[2].abs() < 0.10, "scores={scores:?}");
    assert!(batch_cos >= 0.9999, "batch_cos={batch_cos}");
}
