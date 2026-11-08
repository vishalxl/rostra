use std::io::Cursor;
use std::num::NonZeroU64;

use super::{AnimatedAvatar, AvatarDisplayError, DisplayFrame, check_animation, geometry};
use crate::avatar::{MAX_AVATAR_BYTES, MAX_AVATAR_PIXELS};

pub(super) fn decode(data: &[u8]) -> Result<AnimatedAvatar, AvatarDisplayError> {
    let (width, height, frames, plays) = preflight(data)?;
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::Indexed);
    options.check_frame_consistency(true);
    options.check_lzw_end_code(true);
    options.set_memory_limit(gif::MemoryLimit::Bytes(
        NonZeroU64::new(MAX_AVATAR_PIXELS).expect("nonzero pixel budget"),
    ));
    let mut decoder = options
        .read_info(Cursor::new(data))
        .map_err(|_| AvatarDisplayError::InvalidGif)?;
    let global_palette = decoder.global_palette().map(<[u8]>::to_vec);
    let mut canvas = vec![0; width as usize * height as usize * 4];
    let mut output = Vec::with_capacity(frames);
    for _ in 0..frames {
        let frame = decoder
            .read_next_frame()
            .map_err(|_| AvatarDisplayError::InvalidGif)?
            .ok_or(AvatarDisplayError::InvalidGif)?;
        let palette = frame
            .palette
            .as_deref()
            .or(global_palette.as_deref())
            .ok_or(AvatarDisplayError::InvalidGif)?;
        if frame
            .transparent
            .is_some_and(|value| usize::from(value) >= palette.len() / 3)
        {
            return Err(AvatarDisplayError::InvalidGif);
        }
        let previous = if frame.dispose == gif::DisposalMethod::Previous {
            Some(canvas.clone())
        } else {
            None
        };
        for (pixel, &value) in frame.buffer.iter().enumerate() {
            let color = palette
                .get(usize::from(value) * 3..usize::from(value) * 3 + 3)
                .ok_or(AvatarDisplayError::InvalidGif)?;
            if frame.transparent != Some(value) {
                let x = usize::from(frame.left) + pixel % usize::from(frame.width);
                let y = usize::from(frame.top) + pixel / usize::from(frame.width);
                let start = (y * width as usize + x) * 4;
                canvas[start..start + 3].copy_from_slice(color);
                canvas[start + 3] = 255;
            }
        }
        output.push(DisplayFrame {
            rgba: canvas.clone(),
            duration_ms: (u32::from(frame.delay) * 10).clamp(20, 60_000),
        });
        match frame.dispose {
            gif::DisposalMethod::Background => {
                for y in usize::from(frame.top)..usize::from(frame.top + frame.height) {
                    let start = (y * width as usize + usize::from(frame.left)) * 4;
                    canvas[start..start + usize::from(frame.width) * 4].fill(0);
                }
            }
            gif::DisposalMethod::Previous => canvas = previous.expect("saved previous canvas"),
            _ => {}
        }
        // Reading the expected pixels alone does not prove that LZW ended.
        // Demand its end code now, rejecting excess decoded pixels as well.
        if decoder
            .fill_buffer(&mut [0])
            .map_err(|_| AvatarDisplayError::InvalidGif)?
        {
            return Err(AvatarDisplayError::InvalidGif);
        }
    }
    if decoder
        .read_next_frame()
        .map_err(|_| AvatarDisplayError::InvalidGif)?
        .is_some()
    {
        return Err(AvatarDisplayError::InvalidGif);
    }
    Ok(AnimatedAvatar {
        frames: output,
        width,
        height,
        plays,
    })
}

fn take<'a>(rest: &mut &'a [u8], count: usize) -> Result<&'a [u8], AvatarDisplayError> {
    let value = rest.get(..count).ok_or(AvatarDisplayError::InvalidGif)?;
    *rest = &rest[count..];
    Ok(value)
}

fn subblocks(rest: &mut &[u8]) -> Result<(), AvatarDisplayError> {
    loop {
        let len = usize::from(take(rest, 1)?[0]);
        if len == 0 {
            return Ok(());
        }
        take(rest, len)?;
    }
}

fn palette(rest: &mut &[u8], flags: u8) -> Result<(), AvatarDisplayError> {
    if flags & 0x80 != 0 {
        take(rest, 3 * (2_usize << (flags & 7)))?;
    }
    Ok(())
}

fn le(bytes: &[u8]) -> u32 {
    u32::from(u16::from_le_bytes([bytes[0], bytes[1]]))
}

/// Walk complete containers and cap frame work before pixel composition.
fn preflight(data: &[u8]) -> Result<(u32, u32, usize, u32), AvatarDisplayError> {
    if data.len() > MAX_AVATAR_BYTES {
        return Err(AvatarDisplayError::LimitExceeded);
    }
    let mut rest = data;
    if !matches!(take(&mut rest, 6)?, b"GIF87a" | b"GIF89a") {
        return Err(AvatarDisplayError::InvalidGif);
    }
    let screen = take(&mut rest, 7)?;
    let (width, height) = (le(screen), le(&screen[2..]));
    geometry(width, height)?;
    if screen[4] & 0x80 != 0 && usize::from(screen[5]) >= (2_usize << (screen[4] & 7)) {
        return Err(AvatarDisplayError::InvalidGif);
    }
    palette(&mut rest, screen[4])?;
    let mut frames = 0;
    let mut extensions = 0;
    let mut pixels = 0_u64;
    let mut pending_control = false;
    let mut plays = None;
    loop {
        match take(&mut rest, 1)?[0] {
            0x2c => {
                let frame = take(&mut rest, 9)?;
                let (left, top, w, h) =
                    (le(frame), le(&frame[2..]), le(&frame[4..]), le(&frame[6..]));
                geometry(w, h)?;
                frames += 1;
                pixels += u64::from(w) * u64::from(h);
                check_animation(width, height, frames)?;
                if pixels > 16_000_000 {
                    return Err(AvatarDisplayError::LimitExceeded);
                }
                if left + w > width || top + h > height || frame[8] & 0x18 != 0 {
                    return Err(AvatarDisplayError::InvalidGif);
                }
                palette(&mut rest, frame[8])?;
                let code_size = take(&mut rest, 1)?[0];
                if !(2..=8).contains(&code_size) {
                    return Err(AvatarDisplayError::InvalidGif);
                }
                let mut compressed = Vec::new();
                loop {
                    let length = usize::from(take(&mut rest, 1)?[0]);
                    if length == 0 {
                        break;
                    }
                    compressed.extend_from_slice(take(&mut rest, length)?);
                }
                validate_lzw(&compressed, code_size, u64::from(w) * u64::from(h))?;
                pending_control = false;
            }
            0x21 => {
                extensions += 1;
                if extensions > 512 {
                    return Err(AvatarDisplayError::LimitExceeded);
                }
                match take(&mut rest, 1)?[0] {
                    0xf9 => {
                        let control = take(&mut rest, 6)?;
                        if pending_control
                            || control[0] != 4
                            || control[5] != 0
                            || control[1] & 0xe0 != 0
                            || (control[1] >> 2) & 7 > 3
                        {
                            return Err(AvatarDisplayError::InvalidGif);
                        }
                        pending_control = true;
                    }
                    0xff => {
                        if take(&mut rest, 1)?[0] != 11 {
                            return Err(AvatarDisplayError::InvalidGif);
                        }
                        let application = take(&mut rest, 11)?;
                        if matches!(application, b"NETSCAPE2.0" | b"ANIMEXTS1.0") {
                            let repeat = take(&mut rest, 5)?;
                            if plays.is_some() || repeat[0] != 3 || repeat[1] != 1 || repeat[4] != 0
                            {
                                return Err(AvatarDisplayError::InvalidGif);
                            }
                            let repeats = le(&repeat[2..]);
                            plays = Some(if repeats == 0 { 0 } else { repeats + 1 });
                        } else {
                            subblocks(&mut rest)?;
                        }
                    }
                    0xfe => subblocks(&mut rest)?,
                    _ => return Err(AvatarDisplayError::InvalidGif),
                }
            }
            0x3b if rest.is_empty() && frames != 0 && !pending_control => {
                return Ok((width, height, frames, plays.unwrap_or(1)));
            }
            _ => return Err(AvatarDisplayError::InvalidGif),
        }
    }
}

/// Limit input to one byte per call so LZW lookahead cannot hide bytes after
/// EOI.
fn validate_lzw(data: &[u8], code_size: u8, expected: u64) -> Result<(), AvatarDisplayError> {
    let mut decoder = weezl::decode::Decoder::new(weezl::BitOrder::Lsb, code_size);
    let mut input = 0;
    let mut output = 0_u64;
    let mut scratch = [0; 8192];
    loop {
        let end = (input + 1).min(data.len());
        let result = decoder.decode_bytes(&data[input..end], &mut scratch);
        input += result.consumed_in;
        output += result.consumed_out as u64;
        if output > expected {
            return Err(AvatarDisplayError::InvalidGif);
        }
        match result.status {
            Ok(weezl::LzwStatus::Done) if input == data.len() && output == expected => {
                return Ok(());
            }
            Ok(weezl::LzwStatus::Ok) if result.consumed_in != 0 || result.consumed_out != 0 => {}
            _ => return Err(AvatarDisplayError::InvalidGif),
        }
    }
}
