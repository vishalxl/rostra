use std::borrow::Cow;

use ::gif;

use super::*;
use crate::avatar::MAX_AVATAR_BYTES;

fn animation(count: usize) -> Vec<u8> {
    let mut data = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut data, 256, 256, &[255, 0, 0, 0, 255, 0]).unwrap();
        encoder.set_repeat(gif::Repeat::Infinite).unwrap();
        for index in 0..count {
            let first = index == 0;
            let frame = gif::Frame {
                width: if first { 256 } else { 16 },
                height: if first { 256 } else { 16 },
                left: if first { 0 } else { 32 },
                top: if first { 0 } else { 48 },
                delay: 10,
                buffer: Cow::Owned(vec![u8::from(!first); if first { 65536 } else { 256 }]),
                ..Default::default()
            };
            encoder.write_frame(&frame).unwrap();
        }
    }
    data
}

fn decoded(mime: &str, data: &[u8]) -> AnimatedAvatar {
    match prepare_avatar_for_display(mime, data).unwrap() {
        DisplayAvatar::Animation(animation) => animation,
        _ => panic!("expected animation"),
    }
}

#[test]
fn animated_source_preserves_frames_without_changing_upload_policy() {
    let source = animation(6);
    let original = source.clone();
    let display = decoded("image/gif", &source);
    assert_eq!((display.width, display.height), (256, 256));
    assert_eq!(display.frames.len(), 6);
    assert_eq!(display.plays, 0);
    assert!(
        display.frames[0]
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [255, 0, 0, 255])
    );
    assert_eq!(
        &display.frames[1].rgba[(48 * 256 + 32) * 4..][..4],
        &[0, 255, 0, 255]
    );
    assert_eq!(display.frames[0].duration_ms, 100);
    assert_eq!(source, original);
    assert!(validate_raster_avatar("image/gif", &source).is_err());
    assert!(crate::static_media::normalize_static_media("image/gif", &source).is_err());
}

#[test]
fn rejects_every_truncation_and_trailing_bytes() {
    let source = animation(6);
    for end in 0..source.len() {
        assert!(
            prepare_avatar_for_display("image/gif", &source[..end]).is_err(),
            "accepted prefix of {end} bytes"
        );
    }
    let mut trailing = source;
    trailing.push(0);
    assert!(prepare_avatar_for_display("image/gif", &trailing).is_err());
}

#[test]
fn rejects_mismatch_geometry_and_frame_work_before_decode() {
    let source = animation(6);
    for mime in [
        "image/png",
        "image/webp",
        "image/GIF",
        "image/gif;foo=bar",
        "image/jpeg",
    ] {
        assert!(prepare_avatar_for_display(mime, &source).is_err());
    }
    for size in [0_u16, 2049, u16::MAX] {
        let mut invalid = source.clone();
        invalid[6..8].copy_from_slice(&size.to_le_bytes());
        assert!(prepare_avatar_for_display("image/gif", &invalid).is_err());
    }
    let mut oversized = source.clone();
    oversized.resize(MAX_AVATAR_BYTES + 1, 0);
    assert_eq!(
        prepare_avatar_for_display("image/gif", &oversized).unwrap_err(),
        AvatarDisplayError::LimitExceeded
    );
    assert_eq!(
        prepare_avatar_for_display("image/gif", &animation(129)).unwrap_err(),
        AvatarDisplayError::LimitExceeded
    );
}

fn single_frame(width: u16, height: u16, pixels: Vec<u8>, left: u16, top: u16) -> Vec<u8> {
    let mut data = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut data, 4, 4, &[255, 0, 0, 0, 255, 0]).unwrap();
        encoder
            .write_frame(&gif::Frame {
                width,
                height,
                left,
                top,
                transparent: Some(1),
                buffer: Cow::Owned(pixels),
                ..Default::default()
            })
            .unwrap();
    }
    data
}

#[test]
fn first_offset_frame_uses_transparent_canvas_and_transparency() {
    let source = single_frame(2, 1, vec![0, 1], 1, 2);
    let display = decoded("image/gif", &source);
    let pixels = &display.frames[0].rgba;
    for (index, pixel) in pixels.as_chunks::<4>().0.iter().enumerate() {
        assert_eq!(
            pixel,
            if index == 9 {
                &[255, 0, 0, 255]
            } else {
                &[0, 0, 0, 0]
            }
        );
    }
    assert!(
        prepare_avatar_for_display("image/gif", &single_frame(2, 1, vec![0, 1], 3, 0)).is_err()
    );
}

#[test]
fn rejects_invalid_palette_and_wrong_decoded_pixel_count() {
    assert!(prepare_avatar_for_display("image/gif", &single_frame(1, 1, vec![3], 0, 0)).is_err());
    let valid = single_frame(2, 1, vec![0, 1], 0, 0);
    // This fixture has a global two-color palette and one graphic control.
    let image = valid.iter().position(|&b| b == 0x2c).unwrap();
    for width in [1_u16, 3] {
        let mut invalid = valid.clone();
        invalid[image + 5..image + 7].copy_from_slice(&width.to_le_bytes());
        assert!(prepare_avatar_for_display("image/gif", &invalid).is_err());
    }
}

#[test]
fn rejects_unbounded_extensions_and_unsupported_rendering() {
    let source = animation(1);
    let trailer = source.len() - 1;
    let mut extended = source[..trailer].to_vec();
    for _ in 0..513 {
        extended.extend_from_slice(&[0x21, 0xfe, 0]);
    }
    extended.push(0x3b);
    assert_eq!(
        prepare_avatar_for_display("image/gif", &extended).unwrap_err(),
        AvatarDisplayError::LimitExceeded
    );
    let mut plaintext = source[..trailer].to_vec();
    plaintext.extend_from_slice(&[0x21, 0x01, 0, 0x3b]);
    assert!(prepare_avatar_for_display("image/gif", &plaintext).is_err());
}

fn apng_fixture(separate_default: bool) -> Vec<u8> {
    let mut data = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut data, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_animated(4, 2).unwrap();
        encoder.set_sep_def_img(separate_default).unwrap();
        let mut writer = encoder.write_header().unwrap();
        if separate_default {
            writer
                .write_image_data(&[0, 0, 255, 255, 0, 0, 255, 255])
                .unwrap();
        }
        writer.set_frame_delay(1, 10).unwrap();
        writer
            .write_image_data(&[255, 0, 0, 255, 255, 0, 0, 255])
            .unwrap();
        writer.set_frame_dimension(1, 1).unwrap();
        writer.set_frame_position(1, 0).unwrap();
        writer.set_blend_op(png::BlendOp::Over).unwrap();
        writer.set_dispose_op(png::DisposeOp::Previous).unwrap();
        writer.write_image_data(&[0, 0, 255, 128]).unwrap();
        writer.set_frame_position(0, 0).unwrap();
        writer.set_blend_op(png::BlendOp::Source).unwrap();
        writer.set_dispose_op(png::DisposeOp::Background).unwrap();
        writer.write_image_data(&[0, 255, 0, 255]).unwrap();
        writer.set_frame_position(1, 0).unwrap();
        writer.write_image_data(&[0, 0, 255, 255]).unwrap();
        writer.finish().unwrap();
    }
    data
}

#[test]
fn apng_composites_blend_disposal_and_excludes_default_image() {
    for separate_default in [false, true] {
        let source = apng_fixture(separate_default);
        for mime in ["image/png", "image/apng"] {
            let display = decoded(mime, &source);
            assert_eq!((display.width, display.height, display.plays), (2, 1, 2));
            assert_eq!(display.frames.len(), 4);
            assert_eq!(display.frames[0].rgba, [255, 0, 0, 255, 255, 0, 0, 255]);
            assert_eq!(display.frames[1].rgba, [255, 0, 0, 255, 127, 0, 128, 255]);
            assert_eq!(display.frames[2].rgba, [0, 255, 0, 255, 255, 0, 0, 255]);
            assert_eq!(display.frames[3].rgba, [0, 0, 0, 0, 0, 0, 255, 255]);
            assert_eq!(display.frames[0].duration_ms, 100);
        }
        assert!(validate_raster_avatar("image/png", &source).is_err());
        assert!(crate::static_media::normalize_static_media("image/png", &source).is_err());
    }
}

fn alter_chunk(
    data: &[u8],
    wanted: &[u8],
    occurrence: usize,
    edit: impl FnOnce(&mut Vec<u8>),
) -> Vec<u8> {
    let mut result = data[..8].to_vec();
    let mut rest = &data[8..];
    let mut edit = Some(edit);
    let mut found = 0;
    while !rest.is_empty() {
        let size = u32::from_be_bytes(rest[..4].try_into().unwrap()) as usize;
        let kind = &rest[4..8];
        let mut body = rest[8..8 + size].to_vec();
        if kind == wanted {
            if found == occurrence {
                edit.take().unwrap()(&mut body);
            }
            found += 1;
        }
        result.extend_from_slice(&(body.len() as u32).to_be_bytes());
        result.extend_from_slice(kind);
        result.extend_from_slice(&body);
        let mut hash = crc32fast::Hasher::new();
        hash.update(kind);
        hash.update(&body);
        result.extend_from_slice(&hash.finalize().to_be_bytes());
        rest = &rest[size + 12..];
    }
    assert!(edit.is_none());
    result
}

#[test]
fn apng_rejects_all_prefixes_bad_sequences_geometry_counts_crc_and_zlib() {
    let source = apng_fixture(true);
    for end in 0..source.len() {
        assert!(
            prepare_avatar_for_display("image/apng", &source[..end]).is_err(),
            "prefix {end}"
        );
    }
    let mut trailing = source.clone();
    trailing.push(0);
    assert!(prepare_avatar_for_display("image/apng", &trailing).is_err());
    let bad = [
        alter_chunk(&source, b"fcTL", 1, |b| b[3] = 99),
        alter_chunk(&source, b"fcTL", 1, |b| {
            b[4..8].copy_from_slice(&3_u32.to_be_bytes())
        }),
        alter_chunk(&source, b"fcTL", 1, |b| {
            b[12..16].copy_from_slice(&u32::MAX.to_be_bytes())
        }),
        alter_chunk(&source, b"acTL", 0, |b| {
            b[..4].copy_from_slice(&3_u32.to_be_bytes())
        }),
        alter_chunk(&source, b"acTL", 0, |b| {
            b[..4].copy_from_slice(&129_u32.to_be_bytes())
        }),
        alter_chunk(&source, b"fdAT", 2, |b| {
            b.pop();
        }),
        alter_chunk(&source, b"fdAT", 2, |b| b.push(0)),
    ];
    for invalid in bad {
        assert!(prepare_avatar_for_display("image/apng", &invalid).is_err());
    }
    let mut crc = source;
    crc[40] ^= 1;
    assert!(prepare_avatar_for_display("image/apng", &crc).is_err());
}

#[test]
fn static_png_stays_borrowed_and_apng_mime_requires_animation() {
    let mut source = Vec::new();
    {
        let encoder = png::Encoder::new(&mut source, 1, 1);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[7]).unwrap();
    }
    let DisplayAvatar::Static {
        data,
        mime_type,
        width,
        height,
    } = prepare_avatar_for_display("image/png", &source).unwrap()
    else {
        panic!("expected static")
    };
    assert_eq!((mime_type, width, height), ("image/png", 1, 1));
    assert_eq!(data.as_ptr(), source.as_ptr());
    assert!(prepare_avatar_for_display("image/apng", &source).is_err());
}

#[test]
fn rejects_extra_apng_pixels_even_with_valid_zlib_and_crc() {
    use std::io::{Read, Write};
    let source = apng_fixture(false);
    let invalid = alter_chunk(&source, b"IDAT", 0, |body| {
        let mut raw = Vec::new();
        flate2::read::ZlibDecoder::new(body.as_slice())
            .read_to_end(&mut raw)
            .unwrap();
        raw.push(0);
        let mut encoder =
            flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(&raw).unwrap();
        *body = encoder.finish().unwrap();
    });
    assert!(prepare_avatar_for_display("image/apng", &invalid).is_err());
}

#[test]
fn gif_alternate_loop_extension_and_compressed_end_are_checked() {
    let mut source = animation(6);
    let offset = source
        .windows(11)
        .position(|p| p == b"NETSCAPE2.0")
        .unwrap();
    source[offset..offset + 11].copy_from_slice(b"ANIMEXTS1.0");
    assert_eq!(decoded("image/gif", &source).plays, 0);
    source[offset + 13..offset + 15].copy_from_slice(&2_u16.to_le_bytes());
    assert_eq!(decoded("image/gif", &source).plays, 3);
    // One red pixel: clear, pixel, end code; junk after the end is not padding.
    let mut tiny = b"GIF89a\x01\0\x01\0\x80\0\0\xff\0\0\0\0\0\
        \x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0\x3b"
        .to_vec();
    assert_eq!(decoded("image/gif", &tiny).frames[0].rgba, [255, 0, 0, 255]);
    let size_offset = tiny.len() - 5;
    tiny[size_offset] = 5;
    tiny.splice(tiny.len() - 2..tiny.len() - 2, [255, 255, 255]);
    assert!(prepare_avatar_for_display("image/gif", &tiny).is_err());
}

#[test]
fn restricted_jpeg_passes_through_without_relaxing_selection() {
    // Repository-generated gray-1x1-lookahead fixture from
    // rostra-jpeg-validate.
    let source = include_bytes!("fixtures/gray-1x1-lookahead.jpg");
    let DisplayAvatar::Static {
        data,
        mime_type,
        width,
        height,
    } = prepare_avatar_for_display("image/jpeg", source).unwrap()
    else {
        panic!("expected static JPEG")
    };
    assert_eq!((mime_type, width, height), ("image/jpeg", 1, 1));
    assert_eq!(data.as_ptr(), source.as_ptr());
    assert!(validate_raster_avatar("image/jpeg", source).is_err());
    assert!(crate::static_media::normalize_static_media("image/jpeg", source).is_err());
    assert!(prepare_avatar_for_display("image/jpeg", &source[..source.len() - 1]).is_err());
}

#[test]
fn gif_composites_local_palette_previous_and_background_disposal() {
    let mut source = Vec::new();
    {
        let mut encoder = gif::Encoder::new(&mut source, 2, 1, &[255, 0, 0, 0, 255, 0]).unwrap();
        for (index, (left, width, value, dispose)) in [
            (0, 2, 0, gif::DisposalMethod::Keep),
            (1, 1, 0, gif::DisposalMethod::Previous),
            (0, 1, 1, gif::DisposalMethod::Background),
            (1, 1, 0, gif::DisposalMethod::Keep),
        ]
        .into_iter()
        .enumerate()
        {
            encoder
                .write_frame(&gif::Frame {
                    width,
                    height: 1,
                    left,
                    dispose,
                    delay: if index == 0 { 0 } else { u16::MAX },
                    palette: if index == 1 || index == 3 {
                        Some(vec![0, 0, 255, 0, 0, 0])
                    } else {
                        None
                    },
                    buffer: Cow::Owned(vec![value; usize::from(width)]),
                    ..Default::default()
                })
                .unwrap();
        }
    }
    let result = decoded("image/gif", &source);
    assert_eq!(result.plays, 1);
    assert_eq!(result.frames[0].duration_ms, 20);
    assert_eq!(result.frames[1].duration_ms, 60_000);
    assert_eq!(result.frames[1].rgba, [255, 0, 0, 255, 0, 0, 255, 255]);
    assert_eq!(result.frames[2].rgba, [0, 255, 0, 255, 255, 0, 0, 255]);
    assert_eq!(result.frames[3].rgba, [0, 0, 0, 0, 0, 0, 255, 255]);
}

#[test]
fn apng_expands_packed_palettes_and_reduces_sixteen_bit_samples() {
    for indexed in [false, true] {
        let mut source = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut source, 2, 1);
            encoder.set_animated(2, 0).unwrap();
            if indexed {
                encoder.set_color(png::ColorType::Indexed);
                encoder.set_depth(png::BitDepth::One);
                encoder.set_palette(vec![255, 0, 0, 0, 0, 255]);
                encoder.set_trns(vec![255, 128]);
            } else {
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Sixteen);
            }
            let mut writer = encoder.write_header().unwrap();
            let bytes: &[u8] = if indexed {
                &[0b0100_0000]
            } else {
                &[
                    255, 255, 0, 0, 0, 0, 255, 255, 0, 0, 0, 0, 255, 255, 128, 128,
                ]
            };
            writer.write_image_data(bytes).unwrap();
            writer.write_image_data(bytes).unwrap();
            writer.finish().unwrap();
        }
        let result = decoded("image/apng", &source);
        assert_eq!(result.frames[0].rgba, [255, 0, 0, 255, 0, 0, 255, 128]);
        if indexed {
            let invalid = alter_chunk(&source, b"tRNS", 0, |b| b.push(255));
            assert!(prepare_avatar_for_display("image/apng", &invalid).is_err());
            let invalid = alter_chunk(&source, b"PLTE", 0, |b| {
                b.pop();
            });
            assert!(prepare_avatar_for_display("image/apng", &invalid).is_err());
        }
    }
}

#[test]
fn animation_output_budget_counts_full_canvases_not_small_patch_sizes() {
    // Source patches are small, but 62 complete256x256 output frames exceed4M.
    assert_eq!(
        prepare_avatar_for_display("image/gif", &animation(62)).unwrap_err(),
        AvatarDisplayError::LimitExceeded
    );
    let source = apng_fixture(false);
    let large = alter_chunk(&source, b"IHDR", 0, |b| {
        b[..4].copy_from_slice(&1024_u32.to_be_bytes());
        b[4..8].copy_from_slice(&1024_u32.to_be_bytes());
    });
    assert_eq!(
        prepare_avatar_for_display("image/apng", &large).unwrap_err(),
        AvatarDisplayError::LimitExceeded
    );
}
