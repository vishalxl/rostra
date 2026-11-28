use std::net::SocketAddr;
use std::sync::Arc;

use futures_util::{SinkExt as _, StreamExt as _};
use rostra_browser_identity::BrowserIdentity;
use rostra_client::Client;
use rostra_client::event_signer::EventSigner as _;
use rostra_client::multiclient::MultiClient;
use rostra_core::event::{Event, EventContentRaw, EventKind};
use serde_json::{Value, json};
use tower_sessions::Session;
use tower_sessions_core::session_store::SessionStore as _;

use super::super::unlock::session::{SESSION_KEY, UserSessionData};
use crate::{Opts, SessionToken, build_router, build_state_and_session};

fn opts(path: &std::path::Path) -> Opts {
    Opts::new(
        rostra_util_bind_addr::BindAddr::Tcp(SocketAddr::from(([127, 0, 0, 1], 0))),
        None,
        None,
        false,
        path.to_path_buf(),
        None,
        10,
        None,
    )
    .with_source_assets()
}

fn clients(path: &std::path::Path) -> MultiClient {
    MultiClient::new(
        path.to_path_buf(),
        10,
        false,
        Client::make_pkarr_client().unwrap(),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn missing_module_does_not_prevent_native_web_ui_startup() {
    let temp = tempfile::tempdir().unwrap();
    let mut options = opts(temp.path());
    options.serve_source_assets = false;
    options.assets_dir = temp.path().join("empty-assets");
    std::fs::create_dir(&options.assets_dir).unwrap();
    let (state, assets, layer) = build_state_and_session(&options, clients(temp.path()))
        .await
        .unwrap();
    assert!(!state.browser_identity_available);
    use tower::ServiceExt as _;
    let response = build_router(state.clone(), assets)
        .with_state(state)
        .layer(layer)
        .oneshot(
            axum::http::Request::builder()
                .uri("/unlock")
                .body(axum::body::Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), axum::http::StatusCode::OK);
    let page = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let document = scraper::Html::parse_document(std::str::from_utf8(&page).unwrap());
    let create_account = scraper::Selector::parse("button.o-unlockScreen__generateButton").unwrap();
    let create_account = document.select(&create_account).next().unwrap();
    assert!(create_account.value().attr("disabled").is_some());
}

#[tokio::test(flavor = "multi_thread")]
async fn persisted_wrapping_session_restores_after_state_restart() {
    let temp = tempfile::tempdir().unwrap();
    let options = opts(temp.path());
    let identity = BrowserIdentity::from_entropy([7; 32]);
    let (id, wrapped) = {
        let (state, _, layer) = build_state_and_session(&options, clients(temp.path()))
            .await
            .unwrap();
        let data = UserSessionData::browser(identity.id());
        let (_, browser) = data.browser_session().unwrap();
        let wrapped = identity
            .wrap(browser.key, browser.generation.clone(), [3; 24])
            .unwrap();
        let session = Session::new(None, Arc::new(state.session_store.clone()), None);
        session.insert(SESSION_KEY, data).await.unwrap();
        session.save().await.unwrap();
        let id = session.id().unwrap();
        drop(session);
        drop(layer);
        drop(state);
        (id, wrapped)
    };
    let (state, _, _) = build_state_and_session(&options, clients(temp.path()))
        .await
        .unwrap();
    let session = Session::new(Some(id), Arc::new(state.session_store.clone()), None);
    let data = session
        .get::<UserSessionData>(SESSION_KEY)
        .await
        .unwrap()
        .unwrap();
    let (account, browser) = data.browser_session().unwrap();
    let restored =
        BrowserIdentity::unwrap(browser.key, account, &browser.generation, wrapped).unwrap();
    assert_eq!(restored.id(), identity.id());
    assert!(
        state
            .browser_signers
            .get(SessionToken::from_session(&session).unwrap())
            .is_none()
    );
}

async fn connect(
    origin: &str,
    cookie: &str,
) -> tokio_tungstenite::WebSocketStream<reqwest::Upgraded> {
    let response = rostra_client::http::mozilla_root_client_builder()
        .unwrap()
        .build()
        .unwrap()
        .get(format!("{origin}/identity/socket?v=1"))
        .header("Cookie", cookie)
        .header("Origin", origin)
        .header("Connection", "Upgrade")
        .header("Upgrade", "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), reqwest::StatusCode::SWITCHING_PROTOCOLS);
    let mut socket = tokio_tungstenite::WebSocketStream::from_raw_socket(
        response.upgrade().await.unwrap(),
        tokio_tungstenite::tungstenite::protocol::Role::Client,
        None,
    )
    .await;
    let ready = socket.next().await.unwrap().unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(ready.to_text().unwrap()).unwrap()["ready"],
        true
    );
    socket
}

#[tokio::test(flavor = "multi_thread")]
async fn persisted_expiry_rejects_a_signature_already_awaited_on_the_socket() {
    let temp = tempfile::tempdir().unwrap();
    let (state, assets, layer) = build_state_and_session(&opts(temp.path()), clients(temp.path()))
        .await
        .unwrap();
    let root = rostra_core::id::RostraIdSecretKey::from_bytes([7; 32]);
    state.load_client(root.id()).await.unwrap();
    let session = Session::new(None, Arc::new(state.session_store.clone()), None);
    session
        .insert(SESSION_KEY, UserSessionData::browser(root.id()))
        .await
        .unwrap();
    session.save().await.unwrap();
    let token = SessionToken::from_session(&session).unwrap();
    let cookie = format!("rostra_session={}", session.id().unwrap());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let app = build_router(state.clone(), assets)
        .with_state(state.clone())
        .layer(layer);
    let server = tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    let mut leader = connect(&origin, &cookie).await;
    // Freeze maintenance on the leader so the foreground request uses tab two.
    assert!(leader.next().await.unwrap().unwrap().is_text());
    let mut socket = connect(&origin, &cookie).await;
    let event = Event::builder_raw_content()
        .author(root.id())
        .kind(EventKind::NULL)
        .build();
    let signer = state.signer(token).unwrap();
    let content = EventContentRaw::new(Vec::new());
    let signing = signer.sign_event(event, &content);
    tokio::pin!(signing);
    let header = tokio::select! {
        header = socket.next() => header.unwrap().unwrap(),
        _ = &mut signing => panic!("signature not supplied"),
    };
    let number =
        serde_json::from_str::<Value>(header.to_text().unwrap()).unwrap()["number"].clone();
    assert!(socket.next().await.unwrap().unwrap().is_binary());
    let mut record = state
        .session_store
        .load(&session.id().unwrap())
        .await
        .unwrap()
        .unwrap();
    record.expiry_date = time::OffsetDateTime::now_utc() - time::Duration::seconds(1);
    state.session_store.save(&record).await.unwrap();
    socket
        .send(tokio_tungstenite::tungstenite::Message::Text(
            json!({
                "number": number, "signature": event.sign_by(root),
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(2), signing)
            .await
            .unwrap()
            .is_err()
    );
    assert!(
        state
            .session_store
            .load(&session.id().unwrap())
            .await
            .unwrap()
            .is_none()
    );
    server.abort();
    let _ = server.await;
}
