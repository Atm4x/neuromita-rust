//! Core admission of visual bytes, independent of presentation and GameLink.
//! Preparing assets neither publishes an event nor admits a generation request.
use std::io::{Cursor, Read};

use image::{ImageDecoder, ImageFormat, ImageReader, Limits};
use serde::Serialize;
use thiserror::Error;
use zune_core::options::DecoderOptions;
use zune_jpeg::JpegDecoder;

use crate::timeline::{
    domain::TimelineAssetRef,
    storage::assets::{TimelineAssetError, TimelineAssetStore},
};

pub(crate) const MAX_CAPTURE_FRAMES: usize = 4;
pub(crate) const MAX_CAPTURE_BYTES: usize = 2 * 1024 * 1024;
const MAX_FILE_BYTES: usize = 8 * 1024 * 1024;
const MAX_CAPTURE_PIXELS: u64 = 4096 * 2048;
const MAX_FILE_PIXELS: u64 = 8192 * 4096;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum VisualSource {
    File,
    Screen,
    Webcam,
    MitaCamera,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Perspective {
    Player,
    Character,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Trigger {
    ExplicitSend,
    OnDemand,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Representation {
    Frame,
    Sequence,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct VisualProvenance {
    source: VisualSource,
    perspective: Perspective,
    representation: Representation,
    trigger: Trigger,
}

impl VisualProvenance {
    pub(crate) fn new(
        source: VisualSource,
        perspective: Perspective,
        trigger: Trigger,
        count: usize,
    ) -> Self {
        Self {
            source,
            perspective,
            representation: if count == 1 {
                Representation::Frame
            } else {
                Representation::Sequence
            },
            trigger,
        }
    }
}

#[derive(Debug, Error)]
pub(crate) enum VisualError {
    #[error("invalid visual image: {0}")]
    Invalid(String),
    #[error(transparent)]
    Asset(#[from] TimelineAssetError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl VisualSource {
    fn byte_limit(self) -> usize {
        match self {
            Self::File => MAX_FILE_BYTES,
            _ => MAX_CAPTURE_BYTES,
        }
    }

    fn decoded_limits(self) -> (u32, u64) {
        match self {
            Self::File => (8192, MAX_FILE_PIXELS),
            _ => (4096, MAX_CAPTURE_PIXELS),
        }
    }
}

pub(crate) struct ImageInput<'a> {
    pub media_type: &'a str,
    pub bytes: &'a [u8],
}

pub(crate) struct PreparedVisual {
    pub assets: Vec<TimelineAssetRef>,
    pub provenance: VisualProvenance,
}

/// The file adapter reads at most one byte past the applicable input limit.
pub(crate) fn read_visual_file(
    store: &TimelineAssetStore,
    reader: impl Read,
) -> Result<Vec<u8>, VisualError> {
    let limit = store.max_bytes().min(MAX_FILE_BYTES as u64);
    let mut bytes = Vec::new();
    reader.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(TimelineAssetError::TooLarge.into());
    }
    Ok(bytes)
}

/// Validate every frame before importing any. The only persisted bytes belong
/// to TimelineAssetStore; source and event metadata never affect its identity.
pub(crate) fn prepare(
    store: &TimelineAssetStore,
    source: VisualSource,
    perspective: Perspective,
    trigger: Trigger,
    frames: &[ImageInput<'_>],
) -> Result<PreparedVisual, VisualError> {
    if frames.is_empty()
        || frames.len() > MAX_CAPTURE_FRAMES
        || (source == VisualSource::File && frames.len() != 1)
    {
        return Err(VisualError::Invalid("invalid frame count".into()));
    }
    for frame in frames {
        if frame.bytes.len() as u64 > store.max_bytes() || frame.bytes.len() > source.byte_limit() {
            return Err(TimelineAssetError::TooLarge.into());
        }
        validate(source, frame)?;
    }
    let assets = frames
        .iter()
        .map(|frame| store.import(frame.media_type, frame.bytes))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(PreparedVisual {
        assets,
        provenance: VisualProvenance::new(source, perspective, trigger, frames.len()),
    })
}

fn validate(source: VisualSource, frame: &ImageInput<'_>) -> Result<(), VisualError> {
    let format = match frame.media_type {
        "image/jpeg" => ImageFormat::Jpeg,
        "image/png" => ImageFormat::Png,
        "image/gif" => ImageFormat::Gif,
        "image/webp" => ImageFormat::WebP,
        _ => return Err(VisualError::Invalid("unsupported media type".into())),
    };
    if source != VisualSource::File && format != ImageFormat::Jpeg {
        return Err(VisualError::Invalid("capture must be JPEG".into()));
    }
    if image::guess_format(frame.bytes).ok() != Some(format) {
        return Err(VisualError::Invalid(
            "image bytes do not match declared format".into(),
        ));
    }
    let (max_dimension, max_pixels) = source.decoded_limits();
    let check_dimensions = |width: u64, height: u64| {
        if width == 0
            || height == 0
            || width > u64::from(max_dimension)
            || height > u64::from(max_dimension)
            || width.saturating_mul(height) > max_pixels
        {
            return Err(VisualError::Invalid(
                "image exceeds decoded pixel limit".into(),
            ));
        }
        Ok(())
    };
    if format == ImageFormat::Jpeg {
        if !frame.bytes.ends_with(&[255, 217]) {
            return Err(VisualError::Invalid("incomplete JPEG".into()));
        }
        let options = DecoderOptions::default()
            .set_max_width(max_dimension as usize)
            .set_max_height(max_dimension as usize)
            .set_strict_mode(true)
            .set_use_unsafe(false)
            .jpeg_set_max_scans(64);
        let mut decoder = JpegDecoder::new_with_options(Cursor::new(frame.bytes), options);
        decoder
            .decode_headers()
            .map_err(|e| VisualError::Invalid(format!("JPEG: {e:?}")))?;
        let (width, height) = decoder
            .dimensions()
            .ok_or_else(|| VisualError::Invalid("JPEG has no dimensions".into()))?;
        check_dimensions(width as u64, height as u64)?;
        decoder
            .decode()
            .map_err(|e| VisualError::Invalid(format!("JPEG: {e:?}")))?;
    } else {
        let mut reader = ImageReader::with_format(Cursor::new(frame.bytes), format);
        let mut limits = Limits::default();
        limits.max_image_width = Some(max_dimension);
        limits.max_image_height = Some(max_dimension);
        limits.max_alloc = Some(max_pixels * 8);
        reader.limits(limits);
        let decoder = reader
            .into_decoder()
            .map_err(|e| VisualError::Invalid(e.to_string()))?;
        let (width, height) = decoder.dimensions();
        check_dimensions(u64::from(width), u64::from(height))?;
        // Decode the primary image, not merely its signature or dimensions.
        let size = decoder.total_bytes();
        if size > max_pixels * 8 {
            return Err(VisualError::Invalid(
                "image exceeds decoded byte limit".into(),
            ));
        }
        let mut decoded = vec![0; size as usize];
        decoder
            .read_image(&mut decoded)
            .map_err(|e| VisualError::Invalid(e.to_string()))?;
    }
    Ok(())
}
