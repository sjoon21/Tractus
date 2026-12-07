//! Tractus 공용 코어 (Python 코어에서 옮겨 오는 중, `docs/design/rust-core.md`).
//! 화면 문장을 만들지 않는다. 사용자에게 보이는 문장·머리말은 호출자(앱 i18n)가 넘긴다.

pub mod align;
pub mod ask;
pub mod asr;
pub mod attach;
pub mod audio;
pub mod calendar_event;
pub mod deferred;
pub mod diarize;
pub mod difflib;
pub mod doctor;
pub mod docx;
pub mod embed;
pub mod export;
pub mod fbank;
pub mod fs_compat;
pub mod glossary;
pub mod index_text;
pub mod itn;
pub mod live;
pub mod mel;
pub mod minutes;
pub mod models_ops;
pub mod models_registry;
pub mod notes;
pub mod obsidian;
pub mod organize;
pub mod polish;
pub mod prompts;
pub mod pytext;
pub mod sample_note;
pub mod store;
pub mod summary_io;
pub mod summary_templates;
pub mod vad;
pub mod voices;
