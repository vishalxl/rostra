//! Exact-session signing connections; never an account-global authority cache.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rostra_browser_identity::protocol::{Discovery, SigningRequest};
use rostra_client::error::{PostError, PostResult};
use rostra_client::event_signer::EventSigner;
use rostra_core::event::{Event, EventContentRaw, EventSignature};
use rostra_core::id::{RostraId, RostraIdSecretKey};
use tokio::sync::{Notify, mpsc, oneshot};

use crate::SessionToken;

/// A pending proof scoped to a pre-authentication session and origin.
pub(crate) struct Challenge {
    /// Identity requested by the browser, not authenticated yet.
    pub id: RostraId,
    /// Random, single-use challenge.
    pub nonce: String,
    /// Exact expected origin.
    pub origin: String,
    /// Short in-process lifetime.
    pub created: Instant,
}

/// Bounded, revocable authority and challenge storage.
#[derive(Default)]
pub(crate) struct BrowserSigners {
    /// Only connected signers can be used by ordinary mutation handlers.
    signers: Mutex<HashMap<SessionToken, Vec<Arc<BrowserSigner>>>>,
    /// At most one proof in flight per session.
    challenges: Mutex<HashMap<SessionToken, Challenge>>,
}

impl BrowserSigners {
    /// Insert one challenge while bounding unauthenticated memory.
    pub fn challenge(&self, token: SessionToken, challenge: Challenge) -> bool {
        let mut challenges = self.challenges.lock().unwrap();
        challenges.retain(|_, item| item.created.elapsed() < Duration::from_secs(60));
        if challenges.len() >= 1024 && !challenges.contains_key(&token) {
            return false;
        }
        challenges.insert(token, challenge);
        true
    }

    /// Consume a challenge exactly once, including on a failed proof.
    pub fn take_challenge(&self, token: SessionToken) -> Option<Challenge> {
        self.challenges
            .lock()
            .unwrap()
            .remove(&token)
            .filter(|item| item.created.elapsed() < Duration::from_secs(60))
    }

    /// Get only this session's currently connected authority.
    pub fn get(&self, token: SessionToken) -> Option<Arc<BrowserSigner>> {
        self.signers
            .lock()
            .unwrap()
            .get(&token)?
            .iter()
            .find(|signer| signer.active.load(Ordering::SeqCst))
            .cloned()
    }

    /// Keep a bounded set of tabs alive without replacing their authority.
    pub fn insert(&self, token: SessionToken, signer: Arc<BrowserSigner>) {
        let mut sessions = self.signers.lock().unwrap();
        let connections = sessions.entry(token).or_default();
        connections.retain(|signer| signer.active.load(Ordering::SeqCst));
        if connections.len() >= 8 {
            connections.remove(0).revoke();
        }
        connections.push(signer);
    }

    /// Immediately revoke authority on logout or any account/mode change.
    pub fn remove(&self, token: SessionToken) {
        if let Some(old) = self.signers.lock().unwrap().remove(&token) {
            for signer in old {
                signer.revoke();
            }
        }
        self.challenges.lock().unwrap().remove(&token);
    }

    /// Remove only the connection that is ending, never its replacement.
    pub fn disconnected(&self, token: SessionToken, signer: &Arc<BrowserSigner>) {
        signer.revoke();
        let mut signers = self.signers.lock().unwrap();
        if let Some(connections) = signers.get_mut(&token) {
            connections.retain(|current| !Arc::ptr_eq(current, signer));
            if connections.is_empty() {
                signers.remove(&token);
            }
        }
    }
}

/// One bounded operation awaiting its exact signature.
pub(crate) struct PendingSignature {
    /// Typed public signing proposal.
    pub request: SigningRequest,
    /// One-use reply path, dropped on cancellation.
    pub reply: oneshot::Sender<EventSignature>,
}

/// An authenticated browser connection, revocable even while handlers hold it.
pub(crate) struct BrowserSigner {
    /// Account authenticated for this session.
    id: RostraId,
    /// Small queue; overload fails instead of growing memory indefinitely.
    send: mpsc::Sender<PendingSignature>,
    /// Revocation checked before and after every signature.
    active: AtomicBool,
    /// Wake queued operations promptly on logout/disconnection.
    revoked: Notify,
}

impl BrowserSigner {
    /// Create an account-scoped channel; the socket owns the receiver.
    pub fn new(id: RostraId) -> (Arc<Self>, mpsc::Receiver<PendingSignature>) {
        let (send, receive) = mpsc::channel(4);
        (
            Arc::new(Self {
                id,
                send,
                active: AtomicBool::new(true),
                revoked: Notify::new(),
            }),
            receive,
        )
    }

    /// Revoke all current and future uses of this connection.
    pub fn revoke(&self) {
        self.active.store(false, Ordering::SeqCst);
        self.revoked.notify_waiters();
    }

    /// Wait for revocation without losing a concurrent notification.
    pub async fn closed(&self) {
        loop {
            let notified = self.revoked.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if !self.active.load(Ordering::SeqCst) {
                return;
            }
            notified.await;
        }
    }

    async fn request(&self, request: SigningRequest) -> PostResult<EventSignature> {
        let timeout = request.timeout();
        if !self.active.load(Ordering::SeqCst) {
            return Err(PostError::SigningUnavailable);
        }
        let (reply, receive) = oneshot::channel();
        self.send
            .try_send(PendingSignature { request, reply })
            .map_err(|_| PostError::SigningUnavailable)?;
        let signature = tokio::select! {
            _ = self.closed() => return Err(PostError::SigningUnavailable),
            result = tokio::time::timeout(timeout, receive) =>
                result.map_err(|_| PostError::SigningUnavailable)?
                    .map_err(|_| PostError::SigningUnavailable)?,
        };
        if !self.active.load(Ordering::SeqCst) {
            return Err(PostError::SigningUnavailable);
        }
        Ok(signature)
    }
}

impl EventSigner for BrowserSigner {
    fn id(&self) -> RostraId {
        self.id
    }

    async fn sign_event(
        &self,
        event: Event,
        content: &EventContentRaw,
    ) -> PostResult<EventSignature> {
        self.request(SigningRequest::Event {
            event,
            content: content.clone(),
        })
        .await
    }

    async fn sign_discovery(&self, discovery: Discovery) -> PostResult<EventSignature> {
        self.request(SigningRequest::Discovery(discovery)).await
    }
}

/// Public-operation authority, selected only by the requesting session.
#[derive(Clone)]
pub(crate) enum SessionSigner {
    /// Explicit, supported server-trusted mode.
    Trusted(RostraIdSecretKey),
    /// Browser signing mode; confers no server-side DM or root-recovery access.
    Browser(Arc<BrowserSigner>),
}

impl EventSigner for SessionSigner {
    fn id(&self) -> RostraId {
        match self {
            Self::Trusted(secret) => secret.id(),
            Self::Browser(signer) => signer.id(),
        }
    }

    async fn sign_event(
        &self,
        event: Event,
        content: &EventContentRaw,
    ) -> PostResult<EventSignature> {
        match self {
            Self::Trusted(secret) => secret.sign_event(event, content).await,
            Self::Browser(signer) => signer.sign_event(event, content).await,
        }
    }
}
