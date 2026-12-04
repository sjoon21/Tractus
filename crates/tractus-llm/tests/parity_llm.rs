use serde_json::{json, Value};
use tractus_llm::{extract_json, host_of, is_loopback, normalize_base_url, safe_hint, LlmWords};

#[test]
fn llm_helpers_match_python_golden_fixture() {
    let doc: Value = serde_json::from_str(include_str!("../../../tests/fixtures/parity/phase1c.json"))
        .expect("valid phase1c.json");
    let lfx = &doc["llm"];
    let words = LlmWords::korean();

    for case in lfx["urls"].as_array().unwrap() {
        let inp = case["input"].as_str().unwrap();
        assert_eq!(host_of(inp), case["host"].as_str().unwrap(), "host_of {inp}");
        assert_eq!(is_loopback(inp), case["loopback"].as_bool().unwrap(), "is_loopback {inp}");
        let res = normalize_base_url(inp, "TRACTUS_LLM_BASE_URL", &words);
        if case["ok"].as_bool().unwrap() {
            assert_eq!(res.unwrap(), case["value"].as_str().unwrap());
        } else {
            assert!(res.is_err());
        }
    }

    for case in lfx["safe_hints"].as_array().unwrap() {
        assert_eq!(
            safe_hint(case["text"].as_str().unwrap(), case["key"].as_str().unwrap()),
            case["expected"].as_str().unwrap()
        );
    }

    for case in lfx["extract_json"].as_array().unwrap() {
        assert_eq!(
            json!(extract_json(case["input"].as_str().unwrap())),
            case["expected"]
        );
    }
}
