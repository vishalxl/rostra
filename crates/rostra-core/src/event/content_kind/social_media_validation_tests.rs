use super::{EventContentKind, SocialMedia};
use crate::event::EventContentUnsized;

fn parity(bytes: &[u8]) -> bool {
    let owned = EventContentUnsized::from_slice(bytes)
        .deserialize_cbor::<SocialMedia>()
        .is_ok();
    assert_eq!(
        SocialMedia::validate_encoded(bytes).is_ok(),
        owned,
        "{bytes:?}"
    );
    owned
}

#[test]
fn borrowed_media_validation_preserves_decoder_acceptance() {
    let valid = SocialMedia {
        mime: "application/octet-stream".into(),
        data: vec![0, 24, 255],
    };
    let encoded = valid.serialize_cbor().unwrap();
    assert!(parity(encoded.as_ref()));
    for end in 0..encoded.len() {
        assert!(!parity(&encoded.as_ref()[..end]));
    }
    for bytes in [
        &b"\xa2\x61m\x60\x61d\x81\x00"[..], // Empty MIME is supported.
        &b"\xbf\x61d\x9f\x00\x18\xff\xff\x61m\x60\xff"[..], // Indefinite and reordered.
        &b"\x82\x60\x81\x00"[..],           // Struct sequence representation.
        &b"\xa3\x61m\x60\x61d\x81\x00\x61x\x82\x01\x02"[..], // Unknown field.
        &b"\xa2\x61m\x60\x61d\x41\x00"[..], // Byte string versus byte array.
        &b"\xa2\x61m\x60\x61d\x81\x19\x01\x00"[..], // Not a u8.
        &b"\xa2\x61m\x60\x61d\x81\x20"[..], // Negative.
        &b"\xa2\x61m\x60\x61d\x80"[..],     // Empty media.
        &b"\xa3\x61m\x60\x61m\x60\x61d\x81\x00"[..], // Duplicate.
        &b"\xa1\x61d\x81\x00"[..],          // Missing MIME.
        &b"\xa2\x61m\x60\x61d\x81\x00\x00"[..], // Trailing data.
        &b"\xa2\x61m\x61\xff\x61d\x81\x00"[..], // Invalid UTF-8.
    ] {
        parity(bytes);
    }
    for mime_len in [100, 101] {
        let media = SocialMedia {
            mime: "x".repeat(mime_len),
            data: vec![1],
        };
        let bytes = cbor4ii::serde::to_vec(Vec::new(), &media).unwrap();
        assert_eq!(parity(&bytes), mime_len == 100);
    }
    // Every possible one-byte mutation must agree, including type/length tags.
    for position in 0..encoded.len() {
        for value in 0..=255 {
            let mut mutated = encoded.as_ref().to_vec();
            mutated[position] = value;
            parity(&mutated);
        }
    }
}
