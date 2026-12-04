//! `tractus index [--rebuild]` CLI (`src/tractus/commands/search.py::index` 1:1 이식).

use crate::mcp::open_embedder;
use crate::ResolvedEnv;
use std::time::Instant;
use tractus_index::Index;

pub fn run_index(env: &ResolvedEnv, args: &[String]) -> i32 {
    let mut rebuild = false;
    for a in args {
        match a.as_str() {
            "--rebuild" => rebuild = true,
            "-h" | "--help" => {
                println!(
                    "{}",
                    if env.lang_en {
                        "Usage: tractus index [--rebuild]"
                    } else {
                        "사용법: tractus index [--rebuild]"
                    }
                );
                return 0;
            }
            other => {
                eprintln!(
                    "{}",
                    if env.lang_en {
                        format!("Unknown option: {other}")
                    } else {
                        format!("알 수 없는 옵션: {other}")
                    }
                );
                return 2;
            }
        }
    }

    let t0 = Instant::now();
    let _ = std::fs::create_dir_all(&env.home);
    let mut idx = match Index::open(&env.home) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("색인 열기 오류: {e}");
            return 1;
        }
    };
    let (mut embedder, is_upstage) = open_embedder(&env.home, &env.cwd, &env.models_dir);
    let model_id = embedder.as_ref().map(|e| e.model_id().to_string());
    let has_embedder = embedder.is_some();
    let rep = {
        let emb_opt = embedder.as_mut().map(|e| e.as_mut() as &mut dyn tractus_index::Embedder);
        if rebuild {
            idx.rebuild(emb_opt)
        } else {
            idx.sync(emb_opt)
        }
    };
    drop(embedder);
    let rep = match rep {
        Ok(r) => r,
        Err(e) => {
            eprintln!("색인 동기화 오류: {e}");
            return 1;
        }
    };
    let st = match idx.stats(model_id.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("색인 상태 조회 오류: {e}");
            return 1;
        }
    };
    let sec = format!("{:.1}", t0.elapsed().as_secs_f64());
    if env.lang_en {
        println!(
            "{} notes, {} chunks, {} vectors (+{}, ~{}, -{}, embedded {}, {sec}s)",
            st.meetings, st.chunks, st.vectors, rep.added, rep.updated, rep.removed, rep.embedded
        );
    } else {
        println!(
            "노트 {}개, 청크 {}개, 벡터 {}개 (추가 {}, 갱신 {}, 삭제 {}, 임베딩 {}, {sec}초)",
            st.meetings, st.chunks, st.vectors, rep.added, rep.updated, rep.removed, rep.embedded
        );
    }

    if !has_embedder && is_upstage {
        println!(
            "{}",
            if env.lang_en {
                "Upstage embeddings aren’t available, so only keyword search will work. Check UPSTAGE_API_KEY and the skipped items above."
            } else {
                "Upstage 임베딩을 쓸 수 없어 키워드 검색만 됩니다. UPSTAGE_API_KEY와 위의 건너뜀 줄을 확인하세요."
            }
        );
    } else if !has_embedder {
        println!(
            "{}",
            if env.lang_en {
                "The embedding model is missing or couldn’t load, so only keyword search will work. Download it with `tractus models download embedding`."
            } else {
                "임베딩 모델이 없거나 올리지 못해 키워드 검색만 됩니다. `tractus models download embedding`으로 받으세요."
            }
        );
    } else if st.pending > 0 {
        println!(
            "{}",
            if env.lang_en {
                format!("{} chunks still don’t have vectors.", st.pending)
            } else {
                format!("벡터가 없는 청크 {}개가 남았습니다.", st.pending)
            }
        );
    }
    for err in &rep.errors {
        println!(
            "{} {err}",
            if env.lang_en { "Skipped:" } else { "건너뜀:" }
        );
    }
    0
}
