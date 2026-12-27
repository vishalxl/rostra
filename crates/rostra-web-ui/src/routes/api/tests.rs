use rostra_core::event::{AccessClass, Event, EventContentRaw, EventKind};
use rostra_core::id::RostraIdSecretKey;

use super::private_body_allowed;

#[test]
fn private_body_requires_matching_secret_and_private_class() {
    let own = RostraIdSecretKey::generate();
    let other = RostraIdSecretKey::generate();
    let raw = EventContentRaw::new(vec![1, 2, 3]);
    let mut private = Event::builder_raw_content()
        .author(own.id())
        .kind(EventKind::NULL)
        .content(&raw)
        .build();
    private.flags |= AccessClass::PRIVATE_OWN_ONLY_BITS;

    assert!(private_body_allowed(&own, own.id(), Some(&private)));
    assert!(!private_body_allowed(&other, own.id(), Some(&private)));
    assert!(!private_body_allowed(&own, other.id(), Some(&private)));
    assert!(!private_body_allowed(&own, own.id(), None::<&Event>));

    let mut public = private;
    public.flags = 0;
    assert!(!private_body_allowed(&own, own.id(), Some(&public)));

    let mut reserved = private;
    reserved.flags |= 0b0000_1000;
    assert!(!private_body_allowed(&own, own.id(), Some(&reserved)));
}
