//! 사전 (WORDS.md §4.29, 코드 이름 glossary): `tractus-core` 직접 호출(Python 코어와 같은 규칙·같은 `.glossary.lock`).

use super::{blocking, meetings, AppState};
use crate::i18n::{t, tv};
use serde_json::{json, Value};
use tauri::State;
use tractus_core::glossary::{self, RenameError};

/// 사전 단어 입력 검사. 중복·한도·없는 단어는 코어가 가린다.
/// 여기서는 빈 값과 줄바꿈(한 줄에 한 단어인 파일 형식을 깬다)만 막는다.
fn clean_terms(verb: &str, terms: &[String]) -> Result<Vec<String>, String> {
    let terms: Vec<String> = terms
        .iter()
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    let count_ok = if verb == "rename" {
        terms.len() == 2
    } else {
        !terms.is_empty()
    };
    if !count_ok || terms.iter().any(|s| s.contains(['\n', '\r'])) {
        return Err(t("사전에 넣을 단어가 없습니다"));
    }
    Ok(terms)
}

/// 사전에 단어 더하기 → {"added": N, "skipped": M} (skipped: 40자 초과·사전이 가득 참)
#[tauri::command]
pub async fn glossary_add(state: State<'_, AppState>, terms: Vec<String>) -> Result<Value, String> {
    let terms = clean_terms("add", &terms)?;
    let path = state.settings().home().join(glossary::FILE);
    blocking(move || {
        let header = t("# 자주 쓰는 단어\n\n녹음을 텍스트로 변환할 때 이 단어들을 더 정확하게 인식합니다. 한 줄에 하나씩 `- 단어` 형식으로 적습니다.\n\n"); // words-ok: 기존 glossary.md 머리말(store._glossary_header와 동일)
        let out = glossary::add(&path, &terms, &header)
            .map_err(|e| format!("{}\n{e}", t("사전을 고치지 못했습니다")))?;
        Ok(json!({ "added": out.added.len(), "skipped": out.skipped.len() }))
    })
    .await
}

/// 사전 단어 지우기 → {"removed": N}
#[tauri::command]
pub async fn glossary_remove(state: State<'_, AppState>, terms: Vec<String>) -> Result<Value, String> {
    let terms = clean_terms("remove", &terms)?;
    let path = state.settings().home().join(glossary::FILE);
    blocking(move || {
        let removed = glossary::remove(&path, &terms)
            .map_err(|e| format!("{}\n{e}", t("사전을 고치지 못했습니다")))?;
        Ok(json!({ "removed": removed }))
    })
    .await
}

/// 사전 단어 하나 고치기 → {"changed": bool}. 새 단어가 이미 있으면 옛 단어만 지운다
#[tauri::command]
pub async fn glossary_rename(state: State<'_, AppState>, old: String, new: String) -> Result<Value, String> {
    let terms = clean_terms("rename", &[old, new])?;
    let path = state.settings().home().join(glossary::FILE);
    blocking(move || match glossary::rename(&path, &terms[0], &terms[1]) {
        Ok(changed) => Ok(json!({ "changed": changed })),
        Err(RenameError::InvalidTerm) => Err(tv(
            "사전 단어는 1~{n}자로 적어 주세요.",
            &[("n", glossary::TERM_MAX.to_string())],
        )),
        Err(RenameError::Io(e)) => Err(format!("{}\n{e}", t("사전을 고치지 못했습니다"))),
    })
    .await
}

/// 사전 단어 목록 → {"terms": [최근에 더한 것부터], "max": 변환이 쓰는 개수}
#[tauri::command]
pub async fn glossary_list(state: State<'_, AppState>) -> Result<Value, String> {
    let path = state.settings().home().join(glossary::FILE);
    blocking(move || {
        let mut terms = glossary::load(&path)
            .map_err(|e| format!("{}\n{e}", t("사전을 읽지 못했습니다")))?;
        terms.reverse();
        Ok(json!({ "terms": terms, "max": glossary::HOTWORDS_MAX }))
    })
    .await
}

/// 사전 제안의 재료: 녹음 노트에서 사람이 고친 문장 쌍 [원문, 고친 문장] (meetings::corrections)
#[tauri::command]
pub async fn glossary_corrections(state: State<'_, AppState>) -> Result<Vec<(String, String)>, String> {
    let home = state.settings().home();
    blocking(move || Ok(meetings::corrections(&home))).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glossary_clean_terms() {
        let c = |verb: &str, v: &[&str]| {
            clean_terms(verb, &v.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(c("add", &[" budget ", "", "-WTO"]).unwrap(), ["budget", "-WTO"]);
        assert_eq!(c("remove", &["-WTO"]).unwrap(), ["-WTO"]);
        assert!(c("add", &["  "]).is_err());
        assert!(c("add", &["a\nb"]).is_err());
        // 고치기는 옛 단어·새 단어 정확히 둘: 새 단어가 비면 거절 (코어가 1~40자를 본다)
        assert_eq!(c("rename", &["쿠버", " 쿠버네티스 "]).unwrap(), ["쿠버", "쿠버네티스"]);
        assert!(c("rename", &["쿠버", " "]).is_err());
        assert!(c("rename", &["a", "b\nc"]).is_err());
    }
}
