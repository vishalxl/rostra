use rostra_client_db::Database;
use rostra_client_db::social_post_request::{SocialPostRequest, SocialPostRequestId};
use rostra_core::event::{Event, EventContentRaw, EventSignature};
use rostra_core::id::{RostraId, RostraIdSecretKey};
use tokio::sync::{mpsc, oneshot};

use crate::Client;
use crate::error::{PostError, PostResult};
use crate::event_signer::EventSigner;

struct RemoteSigner {
    /// Public identity, no root stored by this client-facing handle.
    id: RostraId,
    /// Test transport handing the candidate to an independent signer.
    requests: mpsc::Sender<(Event, oneshot::Sender<EventSignature>)>,
}

impl EventSigner for RemoteSigner {
    fn id(&self) -> RostraId {
        self.id
    }

    async fn sign_event(&self, event: Event, _: &EventContentRaw) -> PostResult<EventSignature> {
        let (send, receive) = oneshot::channel();
        self.requests
            .send((event, send))
            .await
            .map_err(|_| PostError::SigningUnavailable)?;
        receive.await.map_err(|_| PostError::SigningUnavailable)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn remote_signatures_preserve_admission_and_durable_receipts() -> anyhow::Result<()> {
    let root = RostraIdSecretKey::generate();
    let directory = tempfile::tempdir()?;
    let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
        .relay_mode(iroh::RelayMode::Disabled)
        .bind()
        .await?;
    let client = Client::builder(root.id())
        .db(Database::open(directory.path().join("client.redb"), root.id()).await?)
        .iroh_endpoint(endpoint.clone())
        .start_background_tasks(false)
        .start_request_handler(false)
        .build()
        .await?;
    let (send, mut receive) = mpsc::channel(1);
    let signer = RemoteSigner {
        id: root.id(),
        requests: send,
    };
    let request = SocialPostRequest {
        body: "async public operation".into(),
        reply_to: None,
        persona_tags: Default::default(),
    };
    let id = SocialPostRequestId([31; 16]);
    let (result, ()) = tokio::join!(
        client.social_post_idempotent(&signer, id, &request),
        async {
            let (event, reply) = receive.recv().await.unwrap();
            // No database transaction is held while waiting for the browser.
            assert!(client.db().get_heads_self().await.is_empty());
            let wrong_root = RostraIdSecretKey::generate();
            reply.send(event.sign_by(wrong_root)).unwrap();
        },
    );
    assert!(matches!(result, Err(PostError::SigningRejected)));
    assert!(client.db().get_heads_self().await.is_empty());

    let (result, ()) = tokio::join!(
        client.social_post_idempotent(&signer, id, &request),
        async {
            let (event, reply) = receive.recv().await.unwrap();
            reply.send(event.sign_by(root)).unwrap();
        },
    );
    let event = result?;
    drop(receive);
    // A lost acknowledgment is reconciled without requiring the signer again.
    assert_eq!(
        client
            .social_post_idempotent(&signer, id, &request)
            .await?
            .event_id,
        event.event_id
    );
    let changed_id = SocialPostRequestId([32; 16]);
    assert!(matches!(
        client
            .social_post_idempotent(&signer, changed_id, &request)
            .await,
        Err(PostError::SigningUnavailable)
    ));
    drop(client);
    endpoint.close().await;
    Ok(())
}
