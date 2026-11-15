use serde::Deserialize;
use serde::de::{Deserializer, SeqAccess, Visitor};

use super::{ContentValidationError, ContentValidationResult, SocialMedia};

/// The same wire shape as SocialMedia, without retaining decoded media bytes.
#[derive(Deserialize)]
struct MediaShape {
    /// MIME declaration, governed by the existing media validation limits.
    #[serde(rename = "m")]
    mime: String,
    /// Number of validated u8 elements in the existing CBOR array
    /// representation.
    #[serde(rename = "d", deserialize_with = "count_bytes")]
    data_len: usize,
}

fn count_bytes<'de, D: Deserializer<'de>>(deserializer: D) -> Result<usize, D::Error> {
    deserializer.deserialize_seq(ByteCounter)
}

/// Consume and type-check each byte without building a second media buffer.
struct ByteCounter;

impl<'de> Visitor<'de> for ByteCounter {
    type Value = usize;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("an array of media bytes")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<usize, A::Error> {
        let mut length = 0;
        while seq.next_element::<u8>()?.is_some() {
            length += 1;
            if length > 200 * 1024 * 1024 {
                return Err(serde::de::Error::custom("File too large (max 200MB)"));
            }
        }
        Ok(length)
    }
}

impl SocialMedia {
    /// Validate encoded media with the normal decoder, without allocating its
    /// decoded data vector or altering the signed representation.
    pub fn validate_encoded(bytes: &[u8]) -> ContentValidationResult<()> {
        let shape: MediaShape =
            cbor4ii::serde::from_slice(bytes).map_err(|_| ContentValidationError {
                public_message: "Invalid public media content".into(),
            })?;
        Self::validate_lengths(shape.mime.len(), shape.data_len)
    }
}
