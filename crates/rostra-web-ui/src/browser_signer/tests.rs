use super::*;

fn token(value: i128) -> SessionToken {
    SessionToken::from_session(&tower_sessions::Session::new(
        Some(tower_sessions_core::session::Id(value)),
        Arc::new(tower_sessions::MemoryStore::default()),
        None,
    ))
    .unwrap()
}

fn proposal(id: RostraId) -> SigningRequest {
    SigningRequest::Event {
        event: Event::builder_raw_content()
            .author(id)
            .kind(rostra_core::event::EventKind::NULL)
            .build(),
        content: EventContentRaw::new(Vec::new()),
    }
}

#[tokio::test]
async fn busy_admission_never_borrows_another_sessions_idle_signer() {
    let root = RostraIdSecretKey::from_bytes([7; 32]);
    let registry = BrowserSigners::default();
    let (first, mut pending) = BrowserSigner::new(root.id());
    let (other, mut other_pending) = BrowserSigner::new(root.id());
    assert!(registry.insert(token(1), first));
    assert!(registry.insert(token(2), other));
    let operation = registry.request(token(1), proposal(root.id()));
    tokio::pin!(operation);
    let admitted = tokio::select! {
        pending = pending.recv() => pending.unwrap(),
        _ = &mut operation => panic!("signature was not supplied"),
    };
    assert!(matches!(
        registry.request(token(1), proposal(root.id())).await,
        Err(PostError::SigningBusy)
    ));
    assert!(other_pending.try_recv().is_err());
    assert!(matches!(
        registry.request(token(3), proposal(root.id())).await,
        Err(PostError::SigningUnavailable)
    ));
    let SigningRequest::Event { event, .. } = admitted.request else {
        unreachable!()
    };
    admitted.reply.send(event.sign_by(root)).unwrap();
    assert!(operation.await.is_ok());
}

#[tokio::test]
async fn cancelled_or_expired_call_does_not_make_an_outstanding_exchange_idle() {
    let root = RostraIdSecretKey::from_bytes([7; 32]);
    for cancel in [true, false] {
        let (signer, mut pending) = BrowserSigner::new(root.id());
        let deadline = tokio::time::Instant::now() + Duration::from_millis(25);
        let owner = signer.clone();
        let operation = tokio::spawn(async move {
            let permit = owner.reserve().unwrap();
            owner.request(proposal(root.id()), deadline, permit).await
        });
        let admitted = pending.recv().await.unwrap();
        assert_eq!(admitted.deadline, deadline);
        if cancel {
            operation.abort();
            assert!(operation.await.unwrap_err().is_cancelled());
        } else {
            assert!(matches!(
                operation.await.unwrap(),
                Err(PostError::SigningUnavailable)
            ));
        }
        assert!(admitted.reply.is_closed());
        assert!(
            signer.reserve().is_none(),
            "wire operation still owns capacity"
        );
        drop(admitted);
        assert!(
            signer.reserve().is_some(),
            "capacity returns after transport finishes"
        );
    }
}
