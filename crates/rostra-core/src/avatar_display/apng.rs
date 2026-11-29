use std::io::Cursor;

use super::{AnimatedAvatar, AvatarDisplayError, DisplayFrame, check_animation, geometry};
use crate::avatar::{MAX_AVATAR_BYTES, validate_png_zlib};

const INVALID: AvatarDisplayError = AvatarDisplayError::InvalidApng;
type Chunks<'a> = Vec<(&'a [u8], &'a [u8])>;

pub(super) fn decode(data: &[u8]) -> Result<Option<AnimatedAvatar>, AvatarDisplayError> {
    if data.len() > MAX_AVATAR_BYTES {
        return Err(AvatarDisplayError::LimitExceeded);
    }
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err(INVALID);
    }
    // Static PNG remains governed by the original validator, not this subset.
    let chunks = chunks(data)?;
    if !chunks.iter().any(|(kind, _)| *kind == b"acTL") {
        return Ok(None);
    }
    validate_crcs(data)?;
    let (width, height, count, plays, default_included) = preflight(&chunks)?;
    if chunks[0].1[9] == 3 {
        validate_palette_indices(data, count + usize::from(!default_included))?;
    }
    let mut options = png::DecodeOptions::default();
    options.set_skip_ancillary_crc_failures(false);
    let mut decoder = png::Decoder::new_with_options(Cursor::new(data), options);
    decoder.set_limits(png::Limits {
        bytes: 64 * 1024 * 1024,
    });
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|_| INVALID)?;
    let size = reader.output_buffer_size().ok_or(INVALID)?;
    if size > width as usize * height as usize * 4 {
        return Err(INVALID);
    }
    let mut buffer = vec![0; size];
    let mut canvas = vec![0; width as usize * height as usize * 4];
    if !default_included {
        reader.next_frame(&mut buffer).map_err(|_| INVALID)?;
    }
    let mut frames = Vec::with_capacity(count);
    for _ in 0..count {
        let info = reader.next_frame(&mut buffer).map_err(|_| INVALID)?;
        let control = reader.info().frame_control.ok_or(INVALID)?;
        let previous = if control.dispose_op == png::DisposeOp::Previous {
            Some(canvas.clone())
        } else {
            None
        };
        let channels = info.color_type.samples();
        if info.bit_depth != png::BitDepth::Eight || info.color_type == png::ColorType::Indexed {
            return Err(INVALID);
        }
        for (index, sample) in buffer[..info.buffer_size()]
            .chunks_exact(channels)
            .enumerate()
        {
            let pixel = match info.color_type {
                png::ColorType::Grayscale => [sample[0], sample[0], sample[0], 255],
                png::ColorType::GrayscaleAlpha => [sample[0], sample[0], sample[0], sample[1]],
                png::ColorType::Rgb => [sample[0], sample[1], sample[2], 255],
                png::ColorType::Rgba => [sample[0], sample[1], sample[2], sample[3]],
                png::ColorType::Indexed => return Err(INVALID),
            };
            let x = control.x_offset as usize + index % info.width as usize;
            let y = control.y_offset as usize + index / info.width as usize;
            let start = (y * width as usize + x) * 4;
            let target = &mut canvas[start..start + 4];
            if control.blend_op == png::BlendOp::Source {
                target.copy_from_slice(&pixel);
            } else {
                over(target, pixel);
            }
        }
        let denominator = if control.delay_den == 0 {
            100
        } else {
            u32::from(control.delay_den)
        };
        frames.push(DisplayFrame {
            rgba: canvas.clone(),
            duration_ms: (u32::from(control.delay_num) * 1000 / denominator).clamp(20, 60_000),
        });
        match control.dispose_op {
            png::DisposeOp::None => {}
            png::DisposeOp::Background => {
                for y in control.y_offset..control.y_offset + control.height {
                    let start = (y as usize * width as usize + control.x_offset as usize) * 4;
                    canvas[start..start + control.width as usize * 4].fill(0);
                }
            }
            png::DisposeOp::Previous => canvas = previous.expect("saved previous canvas"),
        }
    }
    reader.finish().map_err(|_| INVALID)?;
    Ok(Some(AnimatedAvatar {
        width,
        height,
        plays,
        frames,
    }))
}

fn over(target: &mut [u8], source: [u8; 4]) {
    let sa = u32::from(source[3]);
    let da = u32::from(target[3]);
    let alpha = sa * 255 + da * (255 - sa);
    if alpha == 0 {
        target.fill(0);
        return;
    }
    for channel in 0..3 {
        let numerator =
            u32::from(source[channel]) * sa * 255 + u32::from(target[channel]) * da * (255 - sa);
        target[channel] = ((numerator + alpha / 2) / alpha) as u8;
    }
    target[3] = ((alpha + 127) / 255) as u8;
}

fn be(bytes: &[u8]) -> u32 {
    u32::from_be_bytes(bytes[..4].try_into().expect("preflight chunk length"))
}

fn chunks(mut data: &[u8]) -> Result<Chunks<'_>, AvatarDisplayError> {
    data = &data[8..];
    let mut chunks = Vec::new();
    while !data.is_empty() {
        if data.len() < 12 {
            return Err(INVALID);
        }
        let size = be(data) as usize;
        let chunk = data
            .get(..size.checked_add(12).ok_or(INVALID)?)
            .ok_or(INVALID)?;
        chunks.push((&chunk[4..8], &chunk[8..8 + size]));
        data = &data[chunk.len()..];
    }
    Ok(chunks)
}

fn validate_crcs(data: &[u8]) -> Result<(), AvatarDisplayError> {
    let mut rest = &data[8..];
    while !rest.is_empty() {
        let size = be(rest) as usize;
        if crc32fast::hash(&rest[4..8 + size]) != be(&rest[8 + size..]) {
            return Err(INVALID);
        }
        rest = &rest[size + 12..];
    }
    Ok(())
}

/// Bound all geometry/work and validate each complete compressed stream first.
fn preflight(
    chunks: &[(&[u8], &[u8])],
) -> Result<(u32, u32, usize, u32, bool), AvatarDisplayError> {
    if chunks.len() > 4096 {
        return Err(AvatarDisplayError::LimitExceeded);
    }
    let (kind, header) = chunks.first().ok_or(INVALID)?;
    if *kind != b"IHDR" || header.len() != 13 || header[12] != 0 {
        return Err(INVALID);
    }
    let (width, height) = (be(header), be(&header[4..]));
    geometry(width, height)?;
    let channels = match header[9] {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return Err(INVALID),
    };
    let depth = u64::from(header[8]);
    if !matches!(depth, 1 | 2 | 4 | 8 | 16) {
        return Err(INVALID);
    }
    let mut animation = None;
    let mut sequence = 0_u32;
    let mut controls = 0_usize;
    let mut default_included = false;
    let mut seen_idat = false;
    let mut idat_closed = false;
    let mut seen_data = false;
    let mut compressed = Vec::new();
    let mut frame_size = (width, height);
    let mut source_pixels = u64::from(width) * u64::from(height);
    let mut palette_entries = None;
    let mut transparency = false;
    let finish_stream = |compressed: &mut Vec<u8>, size: (u32, u32)| {
        if compressed.is_empty() {
            return Err(INVALID);
        }
        let expected = ((u64::from(size.0) * channels * depth).div_ceil(8) + 1) * u64::from(size.1);
        if validate_png_zlib(compressed, expected).map_err(|_| INVALID)? != expected {
            return Err(INVALID);
        }
        compressed.clear();
        Ok(())
    };
    for (index, &(kind, body)) in chunks.iter().enumerate() {
        match kind {
            b"IHDR" if index == 0 => {}
            b"acTL" if animation.is_none() && !seen_idat && controls == 0 && body.len() == 8 => {
                let count = be(body) as usize;
                check_animation(width, height, count)?;
                animation = Some((count, be(&body[4..])));
            }
            b"fcTL" if animation.is_some() && body.len() == 26 => {
                if be(body) != sequence {
                    return Err(INVALID);
                }
                sequence += 1;
                if controls != 0 || seen_idat {
                    finish_stream(&mut compressed, frame_size)?;
                }
                let (w, h, x, y) = (
                    be(&body[4..]),
                    be(&body[8..]),
                    be(&body[12..]),
                    be(&body[16..]),
                );
                geometry(w, h)?;
                if w > width
                    || h > height
                    || x > width - w
                    || y > height - h
                    || body[24] > 2
                    || body[25] > 1
                {
                    return Err(INVALID);
                }
                if !seen_idat {
                    if controls != 0 || (w, h, x, y) != (width, height, 0, 0) {
                        return Err(INVALID);
                    }
                    default_included = true;
                } else {
                    source_pixels += u64::from(w) * u64::from(h);
                }
                if source_pixels > 16_000_000 {
                    return Err(AvatarDisplayError::LimitExceeded);
                }
                frame_size = (w, h);
                controls += 1;
                if controls > animation.ok_or(INVALID)?.0 {
                    return Err(INVALID);
                }
                seen_data = false;
            }
            b"IDAT" if animation.is_some() && !idat_closed => {
                seen_idat = true;
                seen_data = true;
                compressed.extend_from_slice(body);
            }
            b"fdAT" if seen_idat && controls != 0 && body.len() >= 4 => {
                if be(body) != sequence {
                    return Err(INVALID);
                }
                sequence += 1;
                idat_closed = true;
                seen_data = true;
                compressed.extend_from_slice(&body[4..]);
            }
            b"IEND" if index + 1 == chunks.len() && body.is_empty() && seen_data => {
                finish_stream(&mut compressed, frame_size)?;
                let (count, plays) = animation.ok_or(INVALID)?;
                if controls != count {
                    return Err(INVALID);
                }
                return Ok((width, height, count, plays, default_included));
            }
            // Color/orientation transforms are explicitly excluded for
            // animation.
            b"PLTE" => {
                if palette_entries.is_some()
                    || seen_idat
                    || body.is_empty()
                    || !body.len().is_multiple_of(3)
                    || body.len() > 768
                    || matches!(header[9], 0 | 4)
                    || (header[9] == 3 && body.len() / 3 > 1_usize << depth)
                {
                    return Err(INVALID);
                }
                palette_entries = Some(body.len() / 3);
            }
            b"tRNS" => {
                if seen_idat || transparency {
                    return Err(INVALID);
                }
                transparency = true;
                let valid = match header[9] {
                    3 => palette_entries
                        .is_some_and(|entries| !body.is_empty() && body.len() <= entries),
                    0 | 2 => {
                        let length = if header[9] == 0 { 2 } else { 6 };
                        body.len() == length
                            && body.as_chunks::<2>().0.iter().all(|sample| {
                                u32::from(u16::from_be_bytes([sample[0], sample[1]]))
                                    < (1_u32 << depth)
                            })
                    }
                    _ => false,
                };
                if !valid {
                    return Err(INVALID);
                }
            }
            b"tEXt" | b"zTXt" | b"iTXt" | b"tIME" | b"pHYs" => {}
            b"sRGB" if !seen_idat && palette_entries.is_none() && body == [0] => {}
            b"gAMA"
                if !seen_idat && palette_entries.is_none() && body == 45455_u32.to_be_bytes() => {}
            b"cHRM"
                if !seen_idat
                    && palette_entries.is_none()
                    && body
                        == [31270_u32, 32900, 64000, 33000, 30000, 60000, 15000, 6000]
                            .into_iter()
                            .flat_map(u32::to_be_bytes)
                            .collect::<Vec<_>>() => {}
            _ => return Err(INVALID),
        }
        if seen_idat && kind != b"IDAT" {
            idat_closed = true;
        }
    }
    Err(INVALID)
}

fn validate_palette_indices(data: &[u8], frames: usize) -> Result<(), AvatarDisplayError> {
    let mut decoder = png::Decoder::new_with_limits(
        Cursor::new(data),
        png::Limits {
            bytes: 64 * 1024 * 1024,
        },
    );
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    let mut reader = decoder.read_info().map_err(|_| INVALID)?;
    let entries = reader.info().palette.as_ref().ok_or(INVALID)?.len() / 3;
    let size = reader.output_buffer_size().ok_or(INVALID)?;
    if size > 4_000_000 {
        return Err(INVALID);
    }
    let mut buffer = vec![0; size];
    for _ in 0..frames {
        let info = reader.next_frame(&mut buffer).map_err(|_| INVALID)?;
        let depth = info.bit_depth as usize;
        let mask = (1_usize << depth) - 1;
        for row in buffer[..info.buffer_size()].chunks_exact(info.line_size) {
            for x in 0..info.width as usize {
                let bit = x * depth;
                let index = (usize::from(row[bit / 8]) >> (8 - depth - bit % 8)) & mask;
                if index >= entries {
                    return Err(INVALID);
                }
            }
        }
    }
    reader.finish().map_err(|_| INVALID)?;
    Ok(())
}
