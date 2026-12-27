//! Event signing without requiring the caller to surrender its identity secret.

use std::future::Future;
use std::sync::Arc;

use ed25519_dalek::Signer as _;
use rostra_core::browser_signing::Discovery;
use rostra_core::event::{Event, EventContentRaw, EventSignature, SignedEvent};
use rostra_core::id::{RostraId, RostraIdSecretKey};

use crate::error::{PostError, PostResult};

/// An account-scoped signer, including a browser that may disconnect at any
/// time.
///
/// Implementations must bound their wait and must not persist root credentials.
/// The content accompanies the immutable header so remote signers can validate
/// the proposed operation. A signature is not admission: callers still perform
/// their normal storage, ordering and receipt checks after this returns.
pub trait EventSigner: Send + Sync {
    /// Return the account whose signatures this signer supplies.
    fn id(&self) -> RostraId;

    /// Sign this exact event, or fail without granting any publication
    /// authority.
    fn sign_event(
        &self,
        event: Event,
        content: &EventContentRaw,
    ) -> impl Future<Output = PostResult<EventSignature>> + Send;

    /// Sign a typed discovery update, or defer it while the signer is absent.
    fn sign_discovery(
        &self,
        _discovery: Discovery,
    ) -> impl Future<Output = PostResult<EventSignature>> + Send {
        async { Err(PostError::SigningUnavailable) }
    }
}

impl EventSigner for RostraIdSecretKey {
    fn id(&self) -> RostraId {
        (*self).id()
    }

    async fn sign_event(
        &self,
        event: Event,
        _content: &EventContentRaw,
    ) -> PostResult<EventSignature> {
        if event.author != self.id() {
            return Err(PostError::SigningRejected);
        }
        Ok(event.sign_by(*self))
    }

    async fn sign_discovery(&self, discovery: Discovery) -> PostResult<EventSignature> {
        if discovery.id != self.id() {
            return Err(PostError::SigningRejected);
        }
        Ok(ed25519_dalek::SigningKey::from(*self)
            .sign(
                &discovery
                    .signable()
                    .map_err(|_| PostError::SigningRejected)?,
            )
            .into())
    }
}

impl<T: EventSigner + ?Sized> EventSigner for &T {
    fn id(&self) -> RostraId {
        T::id(self)
    }

    async fn sign_event(
        &self,
        event: Event,
        content: &EventContentRaw,
    ) -> PostResult<EventSignature> {
        T::sign_event(self, event, content).await
    }

    async fn sign_discovery(&self, discovery: Discovery) -> PostResult<EventSignature> {
        T::sign_discovery(self, discovery).await
    }
}

impl<T: EventSigner + ?Sized> EventSigner for Arc<T> {
    fn id(&self) -> RostraId {
        T::id(self)
    }

    async fn sign_event(
        &self,
        event: Event,
        content: &EventContentRaw,
    ) -> PostResult<EventSignature> {
        T::sign_event(self, event, content).await
    }

    async fn sign_discovery(&self, discovery: Discovery) -> PostResult<EventSignature> {
        T::sign_discovery(self, discovery).await
    }
}

/// Capability to sign own-identity authentication challenges without exposing
/// the underlying secret key to consumers.
pub trait OwnIdentityAuthSigner:
    rostra_p2p::connection::OwnIdentitySigner + Send + Sync
{
}

impl OwnIdentityAuthSigner for RostraIdSecretKey {}

/// Obtain and verify a signature over an unchanged candidate before admission.
pub(crate) async fn sign(
    signer: &impl EventSigner,
    event: Event,
    content: &EventContentRaw,
) -> PostResult<SignedEvent> {
    if signer.id() != event.author {
        return Err(PostError::SigningRejected);
    }
    let signature = signer.sign_event(event, content).await?;
    event
        .verify_signature(signature)
        .map_err(|_| PostError::SigningRejected)?;
    Ok(SignedEvent::unverified(event, signature))
}
