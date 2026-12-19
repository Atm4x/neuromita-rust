use serde::{Deserialize, Serialize};
use thiserror::Error;

const MAX_TENSORRT_DLL_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Error)]
pub(crate) enum TensorRtReferenceError {
    #[error("invalid TensorRT runtime reference: {0}")]
    Invalid(&'static str),
    #[error("invalid TensorRT file digest: {0}")]
    Digest(&'static str),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeFileRef {
    pub path: String,
    pub size_bytes: u64,
    pub sha256: String,
}

pub(crate) fn parse_sha256(value: &str) -> Result<[u8; 32], &'static str> {
    let bytes = value.as_bytes();
    if bytes.len() != 64 || !bytes.iter().all(u8::is_ascii_hexdigit) {
        return Err("invalid sha256 encoding");
    }
    let mut digest = [0; 32];
    for (i, value) in digest.iter_mut().enumerate() {
        let pair = std::str::from_utf8(&bytes[i * 2..i * 2 + 2]).map_err(|_| "invalid digest")?;
        *value = u8::from_str_radix(pair, 16).map_err(|_| "invalid digest")?;
    }
    Ok(digest)
}

pub(crate) fn valid_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VoiceSetReference {
    pub id: String,
    pub revision: String,
}

impl VoiceSetReference {
    pub(crate) fn valid(&self) -> bool {
        valid_set_id(&self.id) && super::model_identity::is_manifest_key(&self.revision)
    }
}

pub(crate) fn portable_component(value: &str) -> bool {
    let stem = value
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !value.ends_with('.')
        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit())
}

pub(crate) fn valid_set_id(value: &str) -> bool {
    valid_identifier(value) && portable_component(value)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TensorRtRuntime {
    pub library: NativeFileRef,
    pub cuda_runtime: NativeFileRef,
}

impl TensorRtRuntime {
    pub(crate) fn revision(&self) -> Result<String, TensorRtReferenceError> {
        if !matches!(
            self.library.path.as_str(),
            "tensorrt_rtx_1_7.dll" | "tensorrt_rtx.dll"
        ) || self.cuda_runtime.path != "cudart64_12.dll"
        {
            return Err(TensorRtReferenceError::Invalid(
                "expected TensorRT-RTX 1.7 and CUDA 12 runtime DLLs",
            ));
        }
        for file in [&self.library, &self.cuda_runtime] {
            if !(1..=MAX_TENSORRT_DLL_BYTES).contains(&file.size_bytes) {
                return Err(TensorRtReferenceError::Invalid(
                    "invalid TensorRT runtime file size",
                ));
            }
            parse_sha256(&file.sha256).map_err(TensorRtReferenceError::Digest)?;
        }
        let fields = serde_json::to_vec(self)?;
        let hash = ring::digest::digest(&ring::digest::SHA256, &fields);
        Ok(hash
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn immutable_resource_reference_preserves_revision_and_validation() {
        let mut runtime = TensorRtRuntime {
            library: NativeFileRef {
                path: "tensorrt_rtx_1_7.dll".into(),
                size_bytes: 1,
                sha256: "a".repeat(64),
            },
            cuda_runtime: NativeFileRef {
                path: "cudart64_12.dll".into(),
                size_bytes: 2,
                sha256: "B".repeat(64),
            },
        };
        let wire = serde_json::to_string(&runtime).unwrap();
        assert_eq!(
            serde_json::from_str::<TensorRtRuntime>(&wire).unwrap(),
            runtime
        );
        assert_eq!(
            runtime.revision().unwrap(),
            "bb3094e752e5db38a8e6e6550949a4d864541493db201f94449e1f4d1d95618c"
        );
        runtime.cuda_runtime.sha256 = "g".repeat(64);
        assert!(matches!(
            runtime.revision(),
            Err(TensorRtReferenceError::Digest(_))
        ));
        runtime.cuda_runtime.sha256 = "b".repeat(64);
        runtime.library.size_bytes = 0;
        assert!(matches!(
            runtime.revision(),
            Err(TensorRtReferenceError::Invalid(_))
        ));
        let mut voice = VoiceSetReference {
            id: "voices".into(),
            revision: "a".repeat(64),
        };
        assert!(voice.valid());
        voice.id = "COM1".into();
        assert!(!voice.valid());
        voice.id = "voices".into();
        voice.revision = "A".repeat(64);
        assert!(!voice.valid());
    }
}
