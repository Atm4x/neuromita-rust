//! One bounded, connection-scoped upload. Large binary payloads never enter receipts.
use std::{io::Cursor, time::Duration};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use ring::digest::{SHA256, digest};
use serde::{Deserialize, Serialize};
use tokio::time::Instant;
use uuid::Uuid;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::{
    identity::{CharacterId, EventId},
    settings::GameCameraSettings,
    timeline::{
        camera_observation::{CameraFrame, CameraMode, CameraObservation},
        selection::TimelineAdmission,
        storage::assets::TimelineAssetStore,
    },
};

const MAX_FRAME_BYTES: usize = 2 * 1024 * 1024;
const MAX_FRAME_COUNT: usize = 4;
pub(super) const MAX_CHUNK_BYTES: usize = 32 * 1024;
const MAX_PIXELS: usize = 4096 * 2048;
const UPLOAD_TTL: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct FrameDescriptor {
    pub captured_at_unix_ms: u64,
    pub size_bytes: usize,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CameraDescriptor {
    pub event_id: Uuid,
    pub character: CharacterId,
    pub mode: CameraMode,
    pub occurred_at_unix_ms: u64,
    pub settings_revision: u64,
    pub frames: Vec<FrameDescriptor>,
}

impl CameraDescriptor {
    pub fn validate(&self, settings: GameCameraSettings, revision: u64) -> Result<(), &'static str> {
        if self.settings_revision != revision {
            return Err("camera settings revision changed");
        }
        if !settings.enabled || match self.mode {
            CameraMode::Continuous => !settings.continuous,
            CameraMode::OnDemand => !settings.on_demand,
        } {
            return Err("in-game camera mode is disabled");
        }
        if self.frames.is_empty() || self.frames.len() > MAX_FRAME_COUNT.min(settings.frames_to_send.into()) {
            return Err("camera frame count exceeds the configured limit");
        }
        if self.frames.iter().any(|frame| {
            !(4..=MAX_FRAME_BYTES).contains(&frame.size_bytes)
                || frame.captured_at_unix_ms > self.occurred_at_unix_ms
                || frame.sha256.len() != 64
                || !frame.sha256.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        }) || self.frames.windows(2).any(|pair| pair[0].captured_at_unix_ms > pair[1].captured_at_unix_ms) {
            return Err("invalid camera frame descriptors");
        }
        Ok(())
    }
}

pub(super) struct Upload {
    pub id: Uuid,
    pub descriptor: CameraDescriptor,
    pub admission: TimelineAdmission,
    pub deadline: Instant,
    bytes: Vec<Vec<u8>>,
}

impl Upload {
    pub fn new(descriptor: CameraDescriptor, admission: TimelineAdmission) -> Self {
        let bytes = descriptor.frames.iter().map(|frame| Vec::with_capacity(frame.size_bytes)).collect();
        Self { id: Uuid::new_v4(), descriptor, admission, deadline: Instant::now() + UPLOAD_TTL, bytes }
    }

    pub fn chunk(&mut self, frame_index: usize, offset: usize, encoded: &str) -> Result<usize, &'static str> {
        let descriptor = self.descriptor.frames.get(frame_index).ok_or("unknown camera frame")?;
        let frame = &mut self.bytes[frame_index];
        let bytes = STANDARD.decode(encoded).map_err(|_| "invalid camera chunk base64")?;
        if bytes.is_empty() || bytes.len() > MAX_CHUNK_BYTES {
            return Err("invalid camera chunk length");
        }
        let end = offset.checked_add(bytes.len()).ok_or("camera chunk offset overflow")?;
        if end > descriptor.size_bytes {
            return Err("camera chunk exceeds declared frame size");
        }
        if offset < frame.len() && end <= frame.len() && frame[offset..end] == bytes {
            return Ok(frame.len());
        }
        if offset != frame.len() {
            return Err("camera chunk offset mismatch");
        }
        frame.extend_from_slice(&bytes);
        Ok(frame.len())
    }

    pub fn complete(&self) -> bool {
        self.bytes.iter().zip(&self.descriptor.frames).all(|(bytes, desc)| bytes.len() == desc.size_bytes)
    }

    pub fn into_observation(self, assets: &TimelineAssetStore, session: Uuid) -> Result<CameraObservation, String> {
        if !self.complete() {
            return Err("camera upload incomplete".into());
        }
        for (frame, descriptor) in self.bytes.iter().zip(&self.descriptor.frames) {
            let hash = digest(&SHA256, frame);
            let sha256 = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect::<String>();
            if sha256 != descriptor.sha256 {
                return Err("camera frame SHA-256 mismatch".into());
            }
            validate_jpeg(frame)?;
        }
        let frames = self.bytes.into_iter().zip(self.descriptor.frames).map(|(bytes, descriptor)| {
            let asset = assets.import("image/jpeg", bytes.as_slice()).map_err(|e| e.to_string())?;
            Ok(CameraFrame { captured_at_unix_ms: descriptor.captured_at_unix_ms, asset })
        }).collect::<Result<Vec<_>, String>>()?;
        Ok(CameraObservation {
            event_id: EventId(self.descriptor.event_id),
            character: self.descriptor.character,
            occurred_at_unix_ms: self.descriptor.occurred_at_unix_ms,
            mode: self.descriptor.mode,
            game_session: session,
            frames,
        })
    }
}

fn validate_jpeg(bytes: &[u8]) -> Result<(), String> {
    if !bytes.starts_with(&[255, 216]) || !bytes.ends_with(&[255, 217]) {
        return Err("camera frame must be a complete JPEG".into());
    }
    let options = DecoderOptions::default()
        .set_max_width(4096)
        .set_max_height(4096)
        .set_strict_mode(true)
        .set_use_unsafe(false)
        .jpeg_set_max_scans(64);
    let mut decoder = JpegDecoder::new_with_options(Cursor::new(bytes), options);
    decoder.decode_headers().map_err(|e| format!("invalid camera JPEG: {e:?}"))?;
    let (width, height) = decoder.dimensions().ok_or("camera JPEG has no dimensions")?;
    if width == 0 || height == 0 || width.saturating_mul(height) > MAX_PIXELS {
        return Err("camera JPEG exceeds decoded pixel limit".into());
    }
    decoder.decode().map_err(|e| format!("invalid camera JPEG: {e:?}"))?;
    Ok(())
}
