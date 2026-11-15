//! Emit a public interoperability vector, never a real identity credential.
//! Regenerate with `cargo run -p rostra-browser-identity --release --example
//! media_signing_vector`.

use rostra_core::Event;
use rostra_core::event::{EventContentRaw, EventKind};
use rostra_core::id::RostraIdSecretKey;

fn main() {
    let data_len = 200_u32 * 1024 * 1024;
    // Existing SocialMedia CBOR uses an array of u8, not a byte string. Values
    // above 23 require two bytes, so this exercises the worst supported size.
    let mut bytes = vec![0xa2, 0x61, b'm', 0x78, 24];
    bytes.extend_from_slice(b"application/octet-stream");
    bytes.extend_from_slice(&[0x61, b'd', 0x9a]);
    bytes.extend_from_slice(&data_len.to_be_bytes());
    bytes.extend(std::iter::repeat_n([0x18, 0xff], data_len as usize).flatten());
    let content = EventContentRaw::new(bytes);
    let root = RostraIdSecretKey::from_bytes([7; 32]);
    let mut event = Event::builder_raw_content()
        .author(root.id())
        .kind(EventKind::SOCIAL_MEDIA)
        .content(&content)
        .build();
    event.timestamp = rostra_core::Timestamp::from(1_700_000_000).into();
    println!(
        "{}",
        serde_json::json!({
            "data_len": data_len, "event": event, "signature": event.sign_by(root),
        })
    );
}
