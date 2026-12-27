use std::collections::BTreeSet;

use data_encoding::HEXLOWER;
use rostra_core::event::content_kind::{SocialMedia, SocialPost};
use rostra_core::event::{
    AccessClass, Event, EventContentKind as _, EventContentRaw, EventKind, SignedEvent,
    VerifiedEvent, VerifiedEventContent,
};
use rostra_core::id::{RostraIdSecretKey, ToShort as _};

use super::{MAX_MEDIA_BYTES, publish_payload};

#[test]
fn private_media_and_embed_post_round_trip_through_rest_publish_shape() {
    let secret = RostraIdSecretKey::generate();
    let media = SocialMedia {
        mime: "image/png".into(),
        data: vec![1, 2, 3, 4],
    };
    let media_raw = media.serialize_cbor().expect("media cbor");
    let mut media_event = Event::builder_raw_content()
        .author(secret.id())
        .kind(EventKind::SOCIAL_MEDIA)
        .singleton_aux_key(media.singleton_key_aux().unwrap_or_default())
        .content(&media_raw)
        .build();
    media_event.flags |= AccessClass::PRIVATE_OWN_ONLY_BITS;
    let signed_media = media_event.signed_by(secret);
    let media_id = signed_media.compute_id().to_short();

    let body = format!("photo.png\n\n![photo.png](rostra-media:{media_id})");
    let post = SocialPost::new(body.clone(), None, BTreeSet::new());
    let post_raw = post.serialize_cbor().expect("post cbor");
    let mut post_event = Event::builder_raw_content()
        .author(secret.id())
        .kind(EventKind::SOCIAL_POST)
        .parent_prev(media_id)
        .content(&post_raw)
        .build();
    post_event.flags |= AccessClass::PRIVATE_OWN_ONLY_BITS;
    let signed_post = post_event.signed_by(secret);

    for (signed, raw) in [(&signed_media, &media_raw), (&signed_post, &post_raw)] {
        let payload = publish_payload(signed, raw);
        let event: Event =
            serde_json::from_value(payload["event"].clone()).expect("Event deserializes from REST JSON");
        let sig_hex = payload["sig"].as_str().expect("sig hex");
        let sig_bytes = HEXLOWER.decode(sig_hex.as_bytes()).expect("valid hex sig");
        let content_hex = payload["content"].as_str().expect("content hex");
        let content = EventContentRaw::from(
            HEXLOWER.decode(content_hex.as_bytes()).expect("valid hex content"),
        );
        assert_eq!(event.access_class(), AccessClass::PrivateOwnOnly);
        let sig = rostra_core::event::EventSignature::from_bytes(
            sig_bytes.as_slice().try_into().expect("signature length"),
        );
        let verified = VerifiedEvent::verify_received_as_is(SignedEvent::unverified(event, sig))
            .expect("signature verifies");
        VerifiedEventContent::verify(verified, content).expect("content hash and length match");
    }

    assert!(body.contains("photo.png"));
    assert!(body.contains(&format!("rostra-media:{media_id}")));
    assert!(MAX_MEDIA_BYTES > media.data.len() as u64);
}
