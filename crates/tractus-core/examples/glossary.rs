//! 사전 벤치마크·잠금 상호운용 검증용 CLI 예제.
//! 사용법: `glossary <home> list` | `glossary <home> add <term...>`

use std::env;
use std::path::PathBuf;
use std::process;
use tractus_core::glossary;

const DEFAULT_HEADER: &str = "# 자주 쓰는 단어\n\n녹음을 텍스트로 변환할 때 이 단어들을 더 정확하게 인식합니다. 한 줄에 하나씩 `- 단어` 형식으로 적습니다.\n\n";

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.len() < 2 {
        eprintln!("usage: glossary <home> list | add <term...>");
        process::exit(2);
    }
    let path = PathBuf::from(&args[0]).join(glossary::FILE);
    match args[1].as_str() {
        "list" => {
            let mut terms = glossary::load(&path).unwrap_or_else(|e| {
                eprintln!("{e}");
                process::exit(1);
            });
            terms.reverse();
            let out = serde_json::json!({
                "terms": terms,
                "max": glossary::HOTWORDS_MAX,
            });
            println!("{out}");
        }
        "add" => {
            let outcome = glossary::add(&path, &args[2..], DEFAULT_HEADER).unwrap_or_else(|e| {
                eprintln!("{e}");
                process::exit(1);
            });
            let out = serde_json::json!({
                "added": outcome.added.len(),
                "skipped": outcome.skipped.len(),
            });
            println!("{out}");
        }
        "remove" => {
            let removed = glossary::remove(&path, &args[2..]).unwrap_or_else(|e| {
                eprintln!("{e}");
                process::exit(1);
            });
            let out = serde_json::json!({ "removed": removed });
            println!("{out}");
        }
        other => {
            eprintln!("unknown subcommand: {other}");
            process::exit(2);
        }
    }
}
