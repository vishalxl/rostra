//! Opt-in retained avatar presentation, separate from selection and
//! publication.
//!
//! Static PNG/WebP use the unchanged raster policy. JPEG uses the fixed
//! retained JFIF subset. GIF/APNG are fully decoded into composited RGBA8
//! animation frames; hosts need no second animation decoder. Sources and signed
//! identities are not changed. APNG must be noninterlaced; 16-bit samples
//! become 8-bit. Noncanonical color declarations, ICC and orientation metadata
//! are unsupported for APNG. GIF metadata is ignored and its samples are
//! treated as sRGB. GIF uses a transparent background; plain-text rendering is
//! unsupported.
//!
//! Input is at most 1 MB, dimensions at most 2048 and canvas pixels at most 4M.
//! Animation has at most 128 frames, 4M aggregate full-canvas output pixels
//! (16 MB), and 16M decoded source pixels. GIF allows at most 512 extensions.
//! APNG permits at most 4096 chunks. Delays are clamped to 20..=60,000 ms.
//! Scratch buffers and allocators are not a process RSS cap or CPU deadline.
//! Hosts must run off UI/async executors, bound decode concurrency and cache
//! memory, and stop scheduling animation when offscreen or backgrounded.

use snafu::Snafu;

use crate::avatar::{
    MAX_AVATAR_DIMENSION, MAX_AVATAR_PIXELS, RasterAvatarError, validate_raster_avatar,
};

mod apng;
mod gif;

/// Validated source bytes or fully decoded animation, for display only.
#[derive(Debug)]
pub enum DisplayAvatar<'a> {
    /// Original static bytes accepted by the corresponding retained policy.
    Static {
        /// Original source bytes; never a normalized signed replacement.
        data: &'a [u8],
        /// Exact validated source MIME.
        mime_type: &'static str,
        /// Validated width.
        width: u32,
        /// Validated height.
        height: u32,
    },
    /// Fully composited frames, with no external decoding instructions.
    Animation(AnimatedAvatar),
}

/// Bounded frames ready for a host's animation scheduler.
#[derive(Debug)]
pub struct AnimatedAvatar {
    /// Full-canvas width shared by every frame.
    pub width: u32,
    /// Full-canvas height shared by every frame.
    pub height: u32,
    /// Number of complete plays; zero means repeat indefinitely.
    pub plays: u32,
    /// Frames in presentation order, without an APNG's excluded default image.
    pub frames: Vec<DisplayFrame>,
}

/// One already composited animation frame.
#[derive(Debug)]
pub struct DisplayFrame {
    /// Row-major RGBA8, straight (not premultiplied) alpha; exactly
    /// width*height*4.
    pub rgba: Vec<u8>,
    /// Presentation time in milliseconds, clamped to 20..=60,000.
    pub duration_ms: u32,
}

/// Non-sensitive display preparation failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Snafu)]
pub enum AvatarDisplayError {
    /// The unchanged PNG/WebP raster policy rejected the source.
    #[snafu(display("{error}"))]
    Raster { error: RasterAvatarError },
    /// Invalid or unsupported GIF structure or pixel data.
    #[snafu(display("Invalid or unsupported GIF avatar"))]
    InvalidGif,
    /// Invalid or unsupported animated PNG structure or pixel data.
    #[snafu(display("Invalid or unsupported APNG avatar"))]
    InvalidApng,
    /// The fixed retained JPEG validator rejected the source.
    #[snafu(display("Invalid or unsupported JPEG avatar"))]
    InvalidJpeg,
    /// Encoded bytes, geometry, frame count or cumulative work exceed limits.
    #[snafu(display("Avatar display resource limit exceeded"))]
    LimitExceeded,
}

/// Prepare retained bytes without changing source MIME, revision or identity.
///
/// Exact image/png (static or APNG), image/apng (animation required),
/// image/gif, image/webp (static only) and image/jpeg (restricted JFIF subset)
/// are supported. Keep the source event/revision separately and recheck it
/// before returning pixels across a host boundary. This API provides no
/// provenance validation.
pub fn prepare_avatar_for_display<'a>(
    mime: &str,
    data: &'a [u8],
) -> Result<DisplayAvatar<'a>, AvatarDisplayError> {
    match mime {
        "image/gif" => return gif::decode(data).map(DisplayAvatar::Animation),
        "image/png" | "image/apng" => {
            if let Some(animation) = apng::decode(data)? {
                return Ok(DisplayAvatar::Animation(animation));
            }
            if mime == "image/apng" {
                return Err(AvatarDisplayError::InvalidApng);
            }
        }
        "image/jpeg" => {
            let info = rostra_jpeg_validate::validate(data)
                .map_err(|_| AvatarDisplayError::InvalidJpeg)?;
            return Ok(DisplayAvatar::Static {
                data,
                mime_type: "image/jpeg",
                width: info.width,
                height: info.height,
            });
        }
        _ => {}
    }
    let info =
        validate_raster_avatar(mime, data).map_err(|error| AvatarDisplayError::Raster { error })?;
    Ok(DisplayAvatar::Static {
        data,
        mime_type: info.mime_type,
        width: info.width,
        height: info.height,
    })
}

fn geometry(width: u32, height: u32) -> Result<(), AvatarDisplayError> {
    if width == 0
        || height == 0
        || width > MAX_AVATAR_DIMENSION
        || height > MAX_AVATAR_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_AVATAR_PIXELS
    {
        return Err(AvatarDisplayError::LimitExceeded);
    }
    Ok(())
}

fn check_animation(width: u32, height: u32, frames: usize) -> Result<(), AvatarDisplayError> {
    geometry(width, height)?;
    if frames == 0
        || frames > 128
        || u64::from(width) * u64::from(height) * frames as u64 > 4_000_000
    {
        return Err(AvatarDisplayError::LimitExceeded);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
