//! Challenge authentication and a same-origin, exact-session signing socket.

#[cfg(test)]
mod tests;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::ws::{Message, WebSocket};
use axum::extract::{Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use futures_util::SinkExt as _;
use rostra_browser_identity::protocol::auth_message;
use rostra_core::event::EventSignature;
use rostra_core::id::RostraId;
use serde::Deserialize;
use tower_sessions::Session;
use tower_sessions_core::session::Id;
use tower_sessions_core::session_store::SessionStore as _;

use super::unlock::session::{SESSION_KEY, UserSessionData};
use crate::browser_signer::{BrowserSigner, Challenge, PendingSignature};
use crate::{SessionToken, SharedState, UiState};

type BrowserResult<T> = Result<T, (StatusCode, &'static str)>;

fn failure() -> (StatusCode, &'static str) {
    (
        StatusCode::FORBIDDEN,
        "Browser authentication expired. Sign in again.",
    )
}

/// Reject cross-origin requests independently of cookies and CORS.
fn same_origin(state: &UiState, headers: &HeaderMap) -> BrowserResult<String> {
    if !state.recovery_transport_secure() {
        return Err(failure());
    }
    let origin = headers
        .get("origin")
        .and_then(|value| value.to_str().ok())
        .ok_or_else(failure)?;
    let expected = if let Some(origin) = &state.origin_url {
        origin.origin().ascii_serialization()
    } else {
        let host = headers
            .get("host")
            .and_then(|value| value.to_str().ok())
            .ok_or_else(failure)?;
        format!("http://{host}")
    };
    if origin != expected {
        return Err(failure());
    }
    Ok(expected)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ChallengeInput {
    /// Public identity only; root fields are explicitly unsupported.
    id: RostraId,
}

/// Issue one short-lived challenge, never accepting secret material.
pub(super) async fn challenge(
    State(state): State<SharedState>,
    session: Session,
    headers: HeaderMap,
    Json(input): Json<ChallengeInput>,
) -> BrowserResult<Response> {
    let origin = same_origin(&state, &headers)?;
    session
        .insert("browser_auth_pending", true)
        .await
        .map_err(|_| failure())?;
    session.save().await.map_err(|_| failure())?;
    let token = SessionToken::from_session(&session).ok_or_else(failure)?;
    let nonce = data_encoding::HEXLOWER.encode(&rand::random::<[u8; 32]>());
    state.load_client(input.id).await.map_err(|_| failure())?;
    let client = state.client(input.id).await.map_err(|_| failure())?;
    let client = client.client_ref().map_err(|_| failure())?;
    let endpoint = client.local_iroh_id();
    if !state.browser_signers.challenge(
        token,
        Challenge {
            id: input.id,
            nonce: nonce.clone(),
            origin: origin.clone(),
            created: Instant::now(),
        },
    ) {
        return Err((
            StatusCode::TOO_MANY_REQUESTS,
            "Too many sign-in attempts. Try again shortly.",
        ));
    }
    Ok(super::recovery::sensitive_response(Json(
        serde_json::json!({
            "nonce": nonce, "origin": origin, "endpoint": endpoint,
        }),
    )))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProofInput {
    /// Signature of the session-bound authentication challenge.
    signature: EventSignature,
}

/// Consume the proof, rotate the session identifier, and grant browser mode.
pub(super) async fn prove(
    State(state): State<SharedState>,
    session: Session,
    headers: HeaderMap,
    Json(input): Json<ProofInput>,
) -> BrowserResult<Response> {
    let origin = same_origin(&state, &headers)?;
    let old = SessionToken::from_session(&session).ok_or_else(failure)?;
    let challenge = state
        .browser_signers
        .take_challenge(old)
        .ok_or_else(failure)?;
    if origin != challenge.origin {
        return Err(failure());
    }
    rostra_core::Event::verify_signature_raw(
        &auth_message(challenge.id, &origin, &challenge.nonce),
        input.signature,
        challenge.id,
    )
    .map_err(|_| failure())?;
    state.set_session_secret(old, None);
    session.clear().await;
    session.cycle_id().await.map_err(|_| failure())?;
    session
        .insert(SESSION_KEY, UserSessionData::browser(challenge.id))
        .await
        .map_err(|_| failure())?;
    session.save().await.map_err(|_| failure())?;
    Ok(super::recovery::sensitive_response(Json(
        serde_json::json!({ "id": challenge.id }),
    )))
}

/// Retrieve only this proven session's wrapping material, never a root or blob.
pub(super) async fn wrapping_session(
    State(state): State<SharedState>,
    session: Session,
    headers: HeaderMap,
) -> BrowserResult<Response> {
    same_origin(&state, &headers)?;
    let data = session
        .get::<UserSessionData>(SESSION_KEY)
        .await
        .map_err(|_| failure())?
        .ok_or_else(failure)?;
    let (id, browser) = data.browser_session().ok_or_else(failure)?;
    state.load_client(id).await.map_err(|_| failure())?;
    let handle = state.client(id).await.map_err(|_| failure())?;
    let client = handle.client_ref().map_err(|_| failure())?;
    Ok(super::recovery::sensitive_response(Json(
        serde_json::json!({
            "id": id, "key": browser.key, "generation": browser.generation,
            "endpoint": client.local_iroh_id(),
        }),
    )))
}

/// Open a browser-only connection; trusted/read-only cookies cannot masquerade.
pub(super) async fn socket(
    State(state): State<SharedState>,
    session: Session,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
    Query(version): Query<std::collections::HashMap<String, String>>,
) -> BrowserResult<Response> {
    same_origin(&state, &headers)?;
    let compatible = version.get("v").is_some_and(|version| {
        version == &rostra_browser_identity::protocol::BROWSER_IDENTITY_VERSION.to_string()
    });
    let id = session
        .get::<UserSessionData>(SESSION_KEY)
        .await
        .map_err(|_| failure())?
        .and_then(|data| data.browser_id())
        .ok_or_else(failure)?;
    let token = SessionToken::from_session(&session).ok_or_else(failure)?;
    let handle = state.client(id).await.map_err(|_| failure())?;
    Ok(ws.max_message_size(4096).on_upgrade(move |mut socket| async move {
        if !compatible {
            let _ = socket.send(Message::Close(Some(axum::extract::ws::CloseFrame {
                code: 4009,
                reason: "Browser signing protocol changed; reload this page".into(),
            }))).await;
            return;
        }
        let Ok(client) = handle.client_ref() else { return; };
        let (signer, mut pending) = BrowserSigner::new(id);
        if !state.browser_signers.insert(token, signer.clone()) {
            let _ = socket.send(Message::Close(Some(axum::extract::ws::CloseFrame {
                code: 4008,
                reason: "Session signing connection capacity reached".into(),
            }))).await;
            return;
        }
        // The ready message prevents the UI from submitting before the
        // connection is installed in the session-authority map.
        let ready = serde_json::json!({"ready": true,
            "version": rostra_browser_identity::protocol::BROWSER_IDENTITY_VERSION});
        if socket.send(Message::Text(ready.to_string().into())).await.is_ok() {
            tokio::select! {
                _ = signer.closed() => {},
                _ = async {
                    // Only the oldest live tab runs maintenance. Other tabs
                    // remain available across navigation and take over locally.
                    loop {
                        let leader = state.browser_signers.get(token)
                            .is_some_and(|current| Arc::ptr_eq(&current, &signer));
                        if leader {
                            tokio::select! {
                                _ = client.run_browser_signer(&signer) => break,
                                _ = async {
                                    loop {
                                        tokio::time::sleep(Duration::from_secs(1)).await;
                                        if !state.browser_signers.get(token)
                                            .is_some_and(|current| Arc::ptr_eq(&current, &signer)) { break; }
                                    }
                                } => {},
                            }
                        } else {
                            tokio::time::sleep(Duration::from_secs(1)).await;
                        }
                    }
                } => {},
                _ = service_socket(&state, token, &mut socket, &mut pending) => {},
            }
        }
        state.browser_signers.disconnected(token, &signer);
        let _ = socket.close().await;
    }).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SocketResponse {
    /// Matches the currently outstanding proposal.
    number: u64,
    /// Signature over that exact proposal.
    signature: EventSignature,
}

async fn service_socket(
    state: &Arc<UiState>,
    token: SessionToken,
    socket: &mut WebSocket,
    pending: &mut tokio::sync::mpsc::Receiver<PendingSignature>,
) {
    let mut number = 0;
    let mut interval = tokio::time::interval(Duration::from_secs(5));
    loop {
        tokio::select! {
            _ = interval.tick() => {
                let Ok(Some(record)) = state.session_store.load(&Id(token.as_i128())).await else { break; };
                if record.expiry_date <= time::OffsetDateTime::now_utc() { break; }
            }
            message = socket.recv() => {
                match message {
                    Some(Ok(Message::Ping(_) | Message::Pong(_))) => {},
                    _ => break,
                }
            }
            request = pending.recv() => {
                let Some(mut request) = request else { break; };
                if request.reply.is_closed() || request.deadline <= tokio::time::Instant::now() { continue; }
                number += 1;
                let exchange = tokio::time::timeout_at(request.deadline, async {
                    use rostra_browser_identity::protocol::SigningRequest;
                    let (header, content) = match request.request {
                        SigningRequest::Event { event, content } => {
                            if content.as_ref().len() > rostra_browser_identity::protocol::MAX_EVENT_CONTENT_BYTES {
                                return None;
                            }
                            (serde_json::json!({
                                "number": number,
                                "request": { "type": "event", "event": event },
                                "content_len": content.as_ref().len(),
                            }), Some(content))
                        }
                        discovery @ SigningRequest::Discovery(_) =>
                            (serde_json::json!({ "number": number, "request": discovery }), None),
                    };
                    socket.send(Message::Text(header.to_string().into())).await.ok()?;
                    if let Some(content) = content {
                        // Share the existing acquired Arc rather than hex-encoding
                        // or cloning hundreds of MiB into a JSON envelope.
                        socket.send(Message::Binary(bytes::Bytes::from_owner(content))).await.ok()?;
                    }
                    loop {
                        match socket.recv().await {
                            Some(Ok(Message::Text(text))) => break serde_json::from_str::<SocketResponse>(&text).ok(),
                            Some(Ok(Message::Ping(_) | Message::Pong(_))) => {},
                            _ => break None,
                        }
                    }
                });
                let reply = tokio::select! {
                    reply = exchange => reply,
                    _ = request.reply.closed() => break,
                };
                let Ok(Some(reply)) = reply else { break; };
                if reply.number != number { break; }
                let Ok(Some(record)) = state.session_store.load(&Id(token.as_i128())).await else { break; };
                if record.expiry_date <= time::OffsetDateTime::now_utc() { break; }
                let _ = request.reply.send(reply.signature);
            }
        }
    }
}
