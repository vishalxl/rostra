use std::sync::Arc;

use rostra_client::Client;
use rostra_client_db::Database;
use rostra_core::event::{
    AccessClass, Event, EventContentRaw, EventExt as _, EventKind, VerifiedEvent,
    VerifiedEventContent,
};
use rostra_core::id::{RostraIdSecretKey, ToShort as _};
use rostra_p2p::connection::{
    Connection, GetEventContentRequest, GetEventContentResponse, GetEventRequest,
    GetEventResponse, GetPrivateContentRequest, GetPrivateContentResponse,
    RETURN_CODE_AUTH_DENIED, RETURN_CODE_CONTENT_DENIED, RpcId,
};
use rostra_p2p_api::ROSTRA_P2P_V0_ALPN;

async fn fixture() -> (RostraIdSecretKey, Arc<Client>, iroh::Endpoint, iroh::PublicKey) {
    let secret = RostraIdSecretKey::from_bytes([73; 32]);
    let lookup = iroh::address_lookup::memory::MemoryLookup::new();
    let server_endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(iroh::RelayMode::Disabled)
        .alpns(vec![ROSTRA_P2P_V0_ALPN.to_vec()])
        .address_lookup(lookup.clone())
        .bind()
        .await
        .expect("server endpoint");
    let server_id = server_endpoint.id();
    lookup.add_endpoint_info(server_endpoint.addr());
    let server = Client::builder(secret.id())
        .db(Database::new_in_memory(secret.id()).await.expect("server db"))
        .iroh_endpoint(server_endpoint)
        .start_background_tasks(false)
        .build()
        .await
        .expect("server client");
    let caller = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(iroh::RelayMode::Disabled)
        .alpns(vec![ROSTRA_P2P_V0_ALPN.to_vec()])
        .address_lookup(lookup)
        .bind()
        .await
        .expect("caller endpoint");
    (secret, server, caller, server_id)
}

fn make_event(author: RostraIdSecretKey, private: bool, bytes: Vec<u8>) -> VerifiedEvent {
    let raw = EventContentRaw::new(bytes);
    let mut event = Event::builder_raw_content()
        .author(author.id())
        .kind(EventKind::NULL)
        .content(&raw)
        .build();
    if private {
        event.flags |= AccessClass::PRIVATE_OWN_ONLY_BITS;
    }
    VerifiedEvent::verify_signed(author.id(), event.signed_by(author)).expect("valid event")
}

async fn connect(caller: &iroh::Endpoint, server_id: iroh::PublicKey) -> Connection {
    Connection::from(
        caller
            .connect(server_id, ROSTRA_P2P_V0_ALPN)
            .await
            .expect("connect"),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn private_headers_are_public_but_bodies_require_own_identity_auth() {
    let (secret, server, caller, server_id) = fixture().await;
    let public = make_event(secret, false, vec![1; 64]);
    let private = make_event(secret, true, vec![2; 64]);
    assert_eq!(private.access_class(), AccessClass::PrivateOwnOnly);
    for (event, bytes) in [(public, vec![1; 64]), (private, vec![2; 64])] {
        let raw = EventContentRaw::new(bytes);
        let verified = VerifiedEventContent::verify(event, raw).expect("content matches");
        server
            .db()
            .try_process_event_with_content(&verified)
            .await
            .expect("ingest");
    }

    let conn = connect(&caller, server_id).await;

    // Header of a private event propagates to all peers.
    let header = conn
        .make_rpc(&GetEventRequest(private.event_id.to_short()))
        .await
        .expect("get event rpc");
    assert!(matches!(header, GetEventResponse(Some(_))));

    // Public body is served without authentication.
    let (public_body, _) = conn
        .get_event_content_with_guard(public, ())
        .await
        .expect("public content rpc")
        .expect("public content available");
    assert_eq!(
        public_body.content.expect("content").as_ref(),
        &[1; 64]
    );

    // Private body is denied through both legacy and dedicated RPCs.
    assert!(conn
        .get_event_content_with_guard(private, ())
        .await
        .is_err());
    assert!(conn
        .get_private_content_with_guard(private, ())
        .await
        .is_err());

    // Wrong identity cannot authenticate.
    let wrong = RostraIdSecretKey::generate();
    assert!(conn.ensure_own_identity_auth(&wrong).await.is_err());
    assert!(conn
        .get_private_content_with_guard(private, ())
        .await
        .is_err());

    // Own identity authenticates and receives only the Bao body.
    conn.ensure_own_identity_auth(&secret)
        .await
        .expect("own identity auth");
    let (body, _) = conn
        .get_private_content_with_guard(private, ())
        .await
        .expect("private content rpc")
        .expect("private content available");
    assert_eq!(body.content.expect("content").as_ref(), &[2; 64]);
}

#[tokio::test(flavor = "multi_thread")]
async fn auth_rejects_replayed_challenge() {
    let (secret, _server, caller, server_id) = fixture().await;
    let conn = connect(&caller, server_id).await;
    let challenge = conn.get_auth_challenge().await.expect("challenge");
    let server_bytes = *server_id.as_bytes();
    let bytes = rostra_p2p::connection::own_identity_auth_bytes(&server_bytes, &challenge);
    let signed = rostra_core::event::sign_raw(secret, &bytes);
    let request = rostra_p2p::connection::AuthOwnIdentityRequest {
        signer: secret.id(),
        challenge,
        sig: signed,
    };
    conn.make_rpc(&request).await.expect("first auth succeeds");
    conn.make_rpc(&request).await.expect_err("replay denied");
}

#[tokio::test(flavor = "multi_thread")]
async fn unauthenticated_feed_event_does_not_ingest_private_body() {
    let (secret, server, caller, server_id) = fixture().await;
    let private = make_event(secret, true, vec![9; 32]);
    let conn = connect(&caller, server_id).await;
    let result = conn.feed_event(private.into(), EventContentRaw::new(vec![9; 32])).await;
    assert!(result.is_err(), "body refusal is a non-zero return code");
    assert!(server.db().get_event(private.event_id.to_short()).await.is_some());
    assert!(server.db().get_event_content(private.event_id.to_short()).await.is_none());
}

#[test]
fn rpc_ids_and_return_codes_are_distinct() {
    assert_ne!(RpcId::GET_AUTH_CHALLENGE, RpcId::GET_PRIVATE_CONTENT);
    assert_ne!(RETURN_CODE_AUTH_DENIED, RETURN_CODE_CONTENT_DENIED);
    let _ = (
        GetEventContentRequest(rostra_core::ShortEventId::ZERO),
        GetPrivateContentRequest(rostra_core::ShortEventId::ZERO),
        GetEventContentResponse(false),
        GetPrivateContentResponse(false),
    );
}
