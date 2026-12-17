use crate::models_registry::Platform;
use crate::pytext::py_strip;
use std::path::{Path, PathBuf};

pub const EMBED_DIM: usize = 1024;

pub const KURE_MLX_MODEL_ID: &str = "voyagar/KURE-v3-mlx-8bit@0e2a5e7c/8bit/1024";
pub const KURE_MLX_DIR: &str = "kure-v3-mlx-8bit";
pub const KURE_MLX_WEIGHTS: &str = "model.safetensors";

pub const KURE_ONNX_MODEL_ID: &str = "voyagar/KURE-v3-onnx-int8@1401ac80/int8/1024";
pub const KURE_ONNX_DIR: &str = "kure-v3-onnx-int8";
pub const KURE_ONNX_WEIGHTS: &str = "model.int8.onnx";

pub const QWEN_MLX_MODEL_ID: &str =
    "mlx-community/Qwen3-Embedding-0.6B-8bit@407ad232/8bit/1024/Given a web search q";
pub const QWEN_MLX_DIR: &str = "qwen3-embedding-0.6b-8bit";
pub const QWEN_MLX_WEIGHTS: &str = "model.safetensors";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalEmbedKind {
    Kure,
    Qwen,
}

impl LocalEmbedKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Kure => "kure",
            Self::Qwen => "qwen",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match py_strip(raw).to_ascii_lowercase().as_str() {
            "kure" | "kure-v3" | "embedding" => Some(Self::Kure),
            "qwen" | "qwen3" | "embedding-qwen" => Some(Self::Qwen),
            _ => None,
        }
    }
}

pub fn embed_preference_from_env(env_fn: impl Fn(&str) -> Option<String>) -> LocalEmbedKind {
    env_fn("TRACTUS_EMBED")
        .as_deref()
        .and_then(LocalEmbedKind::parse)
        .unwrap_or(LocalEmbedKind::Kure)
}

pub fn available_local_embeds(platform: Platform) -> Vec<LocalEmbedKind> {
    match platform {
        Platform::Mac => vec![LocalEmbedKind::Kure, LocalEmbedKind::Qwen],
        Platform::Windows => vec![LocalEmbedKind::Kure],
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedLocalEmbed {
    pub kind: LocalEmbedKind,
    pub dir: PathBuf,
    pub model_id: &'static str,
    pub is_onnx: bool,
}

fn check_candidate(
    models_dir: &Path,
    kind: LocalEmbedKind,
    platform: Platform,
) -> Option<ResolvedLocalEmbed> {
    match (platform, kind) {
        (Platform::Mac, LocalEmbedKind::Kure) => {
            let dir = models_dir.join(KURE_MLX_DIR);
            dir.join(KURE_MLX_WEIGHTS)
                .is_file()
                .then_some(ResolvedLocalEmbed {
                    kind,
                    dir,
                    model_id: KURE_MLX_MODEL_ID,
                    is_onnx: false,
                })
        }
        (Platform::Mac, LocalEmbedKind::Qwen) => {
            let dir = models_dir.join(QWEN_MLX_DIR);
            dir.join(QWEN_MLX_WEIGHTS)
                .is_file()
                .then_some(ResolvedLocalEmbed {
                    kind,
                    dir,
                    model_id: QWEN_MLX_MODEL_ID,
                    is_onnx: false,
                })
        }
        (Platform::Windows, LocalEmbedKind::Kure) => {
            let dir = models_dir.join(KURE_ONNX_DIR);
            dir.join(KURE_ONNX_WEIGHTS)
                .is_file()
                .then_some(ResolvedLocalEmbed {
                    kind,
                    dir,
                    model_id: KURE_ONNX_MODEL_ID,
                    is_onnx: true,
                })
        }
        (Platform::Windows, LocalEmbedKind::Qwen) => None,
    }
}

pub fn installed_local_embeds(models_dir: &Path, platform: Platform) -> Vec<LocalEmbedKind> {
    available_local_embeds(platform)
        .into_iter()
        .filter(|&kind| check_candidate(models_dir, kind, platform).is_some())
        .collect()
}

pub fn resolve_local_embed(
    models_dir: &Path,
    preferred: LocalEmbedKind,
    platform: Platform,
) -> Option<ResolvedLocalEmbed> {
    let order: &[LocalEmbedKind] = match (platform, preferred) {
        (Platform::Mac, LocalEmbedKind::Qwen) => &[LocalEmbedKind::Qwen, LocalEmbedKind::Kure],
        (Platform::Mac, LocalEmbedKind::Kure) => &[LocalEmbedKind::Kure, LocalEmbedKind::Qwen],
        (Platform::Windows, _) => &[LocalEmbedKind::Kure],
    };
    order
        .iter()
        .find_map(|&kind| check_candidate(models_dir, kind, platform))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn tmp_models(tag: &str) -> PathBuf {
        let ns = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let d = std::env::temp_dir().join(format!("tractus_embed_{tag}_{ns}"));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn parse_and_env_preference_normalize_legacy_values() {
        assert_eq!(LocalEmbedKind::parse("kure"), Some(LocalEmbedKind::Kure));
        assert_eq!(LocalEmbedKind::parse("QWEN"), Some(LocalEmbedKind::Qwen));
        assert_eq!(LocalEmbedKind::parse("upstage"), None);
        assert_eq!(
            embed_preference_from_env(|_| Some("qwen".into())),
            LocalEmbedKind::Qwen
        );
        assert_eq!(
            embed_preference_from_env(|_| Some("upstage".into())),
            LocalEmbedKind::Kure
        );
        assert_eq!(embed_preference_from_env(|_| None), LocalEmbedKind::Kure);
    }

    #[test]
    fn mac_prefers_requested_model_and_falls_back_to_installed() {
        let root = tmp_models("mac");
        assert!(resolve_local_embed(&root, LocalEmbedKind::Kure, Platform::Mac).is_none());

        fs::create_dir_all(root.join(QWEN_MLX_DIR)).unwrap();
        fs::write(root.join(QWEN_MLX_DIR).join(QWEN_MLX_WEIGHTS), b"w").unwrap();
        let r = resolve_local_embed(&root, LocalEmbedKind::Kure, Platform::Mac).unwrap();
        assert_eq!(r.kind, LocalEmbedKind::Qwen);
        assert_eq!(r.model_id, QWEN_MLX_MODEL_ID);

        fs::create_dir_all(root.join(KURE_MLX_DIR)).unwrap();
        fs::write(root.join(KURE_MLX_DIR).join(KURE_MLX_WEIGHTS), b"w").unwrap();
        assert_eq!(
            installed_local_embeds(&root, Platform::Mac),
            vec![LocalEmbedKind::Kure, LocalEmbedKind::Qwen]
        );
        assert_eq!(
            resolve_local_embed(&root, LocalEmbedKind::Kure, Platform::Mac)
                .unwrap()
                .kind,
            LocalEmbedKind::Kure
        );
        assert_eq!(
            resolve_local_embed(&root, LocalEmbedKind::Qwen, Platform::Mac)
                .unwrap()
                .kind,
            LocalEmbedKind::Qwen
        );
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn windows_resolves_kure_onnx_only() {
        let root = tmp_models("win");
        assert_eq!(
            available_local_embeds(Platform::Windows),
            vec![LocalEmbedKind::Kure]
        );
        fs::create_dir_all(root.join(KURE_ONNX_DIR)).unwrap();
        fs::write(root.join(KURE_ONNX_DIR).join(KURE_ONNX_WEIGHTS), b"w").unwrap();
        let r = resolve_local_embed(&root, LocalEmbedKind::Qwen, Platform::Windows).unwrap();
        assert_eq!(r.kind, LocalEmbedKind::Kure);
        assert!(r.is_onnx);
        assert_eq!(r.model_id, KURE_ONNX_MODEL_ID);
        let _ = fs::remove_dir_all(&root);
    }
}
