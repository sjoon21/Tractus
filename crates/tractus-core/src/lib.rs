//! Tractus 공용 코어 (Python 코어에서 옮겨 오는 중, `docs/design/rust-core.md`).
//! 화면 문장을 만들지 않는다. 사용자에게 보이는 문장·머리말은 호출자(앱 i18n)가 넘긴다.

pub mod asr;
pub mod fs_compat;
pub mod glossary;
pub mod itn;
pub mod pytext;
pub mod vad;
