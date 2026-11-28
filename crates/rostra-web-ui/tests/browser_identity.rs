//! Run in a loopback-only network namespace (SelfCI's Nix sandbox also isolates
//! networking). Test identities and encrypted fixtures are disposable.

mod common;

use common::{TestServer, UiDriver};
use futures_util::{SinkExt as _, StreamExt as _};
use reqwest::{StatusCode, header};
use rostra_browser_identity::{BrowserIdentity, WrappedIdentity};
use rostra_core::id::{RostraIdSecretKey, ToShort as _};
use serde_json::{Value, json};

async fn next_proposal(
    socket: &mut tokio_tungstenite::WebSocketStream<reqwest::Upgraded>,
) -> (Value, rostra_browser_identity::protocol::SigningRequest) {
    let header = socket.next().await.unwrap().unwrap();
    let proposal: Value = serde_json::from_str(header.to_text().unwrap()).unwrap();
    let request = if proposal["request"]["type"] == "event" {
        let content = socket.next().await.unwrap().unwrap();
        assert!(content.is_binary());
        assert_eq!(
            content.len() as u64,
            proposal["content_len"].as_u64().unwrap()
        );
        rostra_browser_identity::protocol::SigningRequest::Event {
            event: serde_json::from_value(proposal["request"]["event"].clone()).unwrap(),
            content: rostra_core::event::EventContentRaw::new(content.into_data().to_vec()),
        }
    } else {
        serde_json::from_value(proposal["request"].clone()).unwrap()
    };
    (proposal["number"].clone(), request)
}

async fn authenticate(driver: &UiDriver, identity: &mut BrowserIdentity) {
    let response = driver
        .identity_post("/identity/challenge", &json!({"id": identity.id()}), false)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    let challenge: Value = response.json().await.unwrap();
    identity.set_endpoint(serde_json::from_value(challenge["endpoint"].clone()).unwrap());
    let proof = identity
        .authenticate(
            challenge["origin"].as_str().unwrap(),
            challenge["nonce"].as_str().unwrap(),
        )
        .unwrap();
    let response = driver
        .identity_post("/identity/prove", &json!({"signature": proof}), false)
        .await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn proof_session_wrapping_and_dm_authority_are_isolated() {
    let server = TestServer::start().await;
    let browser = server.driver();
    let stranger = server.driver();
    let root = RostraIdSecretKey::generate();
    let identity = BrowserIdentity::from_entropy(root.to_bytes());
    let response = stranger
        .identity_post("/identity/challenge", &json!({"id": root.id()}), true)
        .await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "no-store, private"
    );
    assert_eq!(response.headers()[header::CONTENT_ENCODING], "identity");
    assert_eq!(
        stranger
            .identity_post("/identity/session", &json!({}), false)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );

    let challenge: Value = browser
        .identity_post("/identity/challenge", &json!({"id": root.id()}), false)
        .await
        .json()
        .await
        .unwrap();
    let proof = identity
        .authenticate(
            challenge["origin"].as_str().unwrap(),
            challenge["nonce"].as_str().unwrap(),
        )
        .unwrap();
    assert_eq!(
        stranger
            .identity_post("/identity/prove", &json!({"signature": proof}), false)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        browser
            .identity_post("/identity/prove", &json!({"signature": proof}), false)
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        browser
            .identity_post("/identity/prove", &json!({"signature": proof}), false)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    let response = browser
        .identity_post("/identity/session", &json!({}), false)
        .await;
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "no-store, private"
    );
    let session: Value = response.json().await.unwrap();
    let key: [u8; 32] = serde_json::from_value(session["key"].clone()).unwrap();
    let generation = session["generation"].as_str().unwrap();
    let wrapped = identity
        .wrap(key, generation.to_owned(), rand::random())
        .unwrap();
    let stored = serde_json::to_string(&wrapped).unwrap();
    assert!(!stored.contains(&root.to_string()));
    let restored = BrowserIdentity::unwrap(
        key,
        root.id(),
        generation,
        serde_json::from_str::<WrappedIdentity>(&stored).unwrap(),
    )
    .unwrap();
    assert_eq!(restored.id(), root.id());
    let again: Value = browser
        .identity_post("/identity/session", &json!({}), false)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        again, session,
        "full navigation restores the same wrapping session"
    );
    let mut identity = identity;
    authenticate(&browser, &mut identity).await;
    let rotated: Value = browser
        .identity_post("/identity/session", &json!({}), false)
        .await
        .json()
        .await
        .unwrap();
    assert!(rotated["generation"] != session["generation"]);
    assert!(rotated["key"] != session["key"]);
    assert!(
        BrowserIdentity::unwrap(
            serde_json::from_value(rotated["key"].clone()).unwrap(),
            root.id(),
            rotated["generation"].as_str().unwrap(),
            serde_json::from_str(&stored).unwrap(),
        )
        .is_err()
    );

    // An explicitly trusted session for the same account cannot lend DM/root
    // authority to the browser cookie.
    let trusted = server.driver();
    trusted
        .login_with_secret(&root.id().to_string(), &root.to_string())
        .await;
    for path in ["/messages", "/settings/messages"] {
        assert_eq!(browser.get(path).await.status(), StatusCode::FORBIDDEN);
    }
    let page = browser
        .get("/settings/identity")
        .await
        .text()
        .await
        .unwrap();
    assert!(page.contains("data-browser-recovery"));
    assert!(!page.contains(&root.to_string()));
    assert_eq!(
        browser.post_form("/unlock/logout", &[]).await.status(),
        StatusCode::SEE_OTHER
    );
    assert_eq!(
        browser
            .identity_post("/identity/session", &json!({}), false)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        trusted
            .identity_post("/identity/session", &json!({}), false)
            .await
            .status(),
        StatusCode::FORBIDDEN
    );
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tabs_coexist_and_revocation_closes_every_connection() {
    let server = TestServer::start().await;
    let driver = server.driver();
    let mut identity = BrowserIdentity::from_entropy(rand::random());
    authenticate(&driver, &mut identity).await;
    let mut first = driver.identity_socket().await;
    let mut second = driver.identity_socket().await;
    for socket in [&mut first, &mut second] {
        let message = socket.next().await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(message.to_text().unwrap()).unwrap(),
            json!({"ready": true, "version": 1})
        );
    }
    // Serve the first tab's maintenance request, proving the second tab did not
    // revoke its predecessor. No public-network publication escapes this test.
    let (number, request) = next_proposal(&mut first).await;
    let signature = identity
        .sign(
            request,
            time::OffsetDateTime::now_utc().unix_timestamp() as u64,
        )
        .unwrap();
    first
        .send(tokio_tungstenite::tungstenite::Message::Text(
            json!({
                "number": number, "signature": signature,
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
    let response = tokio::time::timeout(std::time::Duration::from_secs(5), async {
        tokio::select! {
            response = driver.post_new("browser signed integration post") => response,
            _ = async {
                loop {
                    let (socket, (number, request)) = tokio::select! {
                        proposal = next_proposal(&mut first) => (&mut first, proposal),
                        proposal = next_proposal(&mut second) => (&mut second, proposal),
                    };
                    let signature = identity.sign(
                        request,
                        time::OffsetDateTime::now_utc().unix_timestamp() as u64,
                    ).unwrap();
                    socket.send(tokio_tungstenite::tungstenite::Message::Text(json!({
                        "number": number, "signature": signature,
                    }).to_string().into())).await.unwrap();
                }
            } => panic!("signer disconnected before posting"),
        }
    })
    .await
    .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let page = driver
        .get(&format!("/profile/{}", identity.id().to_short()))
        .await
        .text()
        .await
        .unwrap();
    assert!(page.contains("browser signed integration post"));
    driver.post_form("/unlock/logout", &[]).await;
    for socket in [&mut first, &mut second] {
        tokio::time::timeout(std::time::Duration::from_secs(3), async {
            while let Some(Ok(message)) = socket.next().await {
                if message.is_close() {
                    break;
                }
            }
        })
        .await
        .expect("logout must close every tab");
    }
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn ninth_tab_does_not_cancel_pending_write_and_frozen_leader_does_not_block_idle_tab() {
    let server = TestServer::start().await;
    let driver = server.driver();
    let mut identity = BrowserIdentity::from_entropy(rand::random());
    authenticate(&driver, &mut identity).await;
    let mut first = driver.identity_socket().await;
    assert!(first.next().await.unwrap().unwrap().is_text());
    // Leave the leader's maintenance signature outstanding, as with a frozen
    // tab.
    let _maintenance = next_proposal(&mut first).await;
    let mut second = driver.identity_socket().await;
    assert!(second.next().await.unwrap().unwrap().is_text());
    let posting = driver.post_new("capacity regression pending write");
    tokio::pin!(posting);
    let (number, request) = tokio::select! {
        proposal = next_proposal(&mut second) => proposal,
        response = &mut posting => panic!("write completed without signature: {}", response.status()),
        _ = tokio::time::sleep(std::time::Duration::from_secs(5)) => panic!("idle tab was not selected"),
    };
    let mut others = Vec::new();
    for _ in 0..6 {
        let mut socket = driver.identity_socket().await;
        let ready = socket.next().await.unwrap().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(ready.to_text().unwrap()).unwrap()["ready"],
            true
        );
        others.push(socket);
    }
    let mut excess = driver.identity_socket().await;
    let rejected = excess.next().await.unwrap().unwrap();
    assert!(
        matches!(rejected, tokio_tungstenite::tungstenite::Message::Close(Some(frame))
        if u16::from(frame.code) == 4008)
    );
    let signature = identity
        .sign(
            request,
            time::OffsetDateTime::now_utc().unix_timestamp() as u64,
        )
        .unwrap();
    second
        .send(tokio_tungstenite::tungstenite::Message::Text(
            json!({
                "number": number, "signature": signature,
            })
            .to_string()
            .into(),
        ))
        .await
        .unwrap();
    let response = tokio::time::timeout(std::time::Duration::from_secs(5), &mut posting)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    driver.post_form("/unlock/logout", &[]).await;
    drop(others);
    server.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn secrets_require_explicit_trust_and_browser_proofs_reject_extra_fields() {
    let server = TestServer::start().await;
    let driver = server.driver();
    let root = RostraIdSecretKey::generate();
    assert_eq!(
        driver
            .post_form(
                "/unlock",
                &[
                    ("username", &root.id().to_string()),
                    ("password", &root.to_string())
                ]
            )
            .await
            .status(),
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        driver
            .identity_post(
                "/identity/challenge",
                &json!({"id": root.id(), "password": "not accepted"}),
                false
            )
            .await
            .status(),
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let page = driver
        .get("/unlock?trust_server=true&redirect=%2Fmessages%3Fpeer%3Da%26other%3Db")
        .await
        .text()
        .await
        .unwrap();
    assert!(page.contains("name=\"password\""));
    let document = scraper::Html::parse_document(&page);
    assert!(
        document
            .select(&scraper::Selector::parse("input[type=checkbox][name=trust_server]").unwrap())
            .next()
            .is_none()
    );
    assert_eq!(
        document
            .select(
                &scraper::Selector::parse("input[type=hidden][name=trust_server][value=true]")
                    .unwrap()
            )
            .count(),
        1
    );
    assert_eq!(
        document
            .select(
                &scraper::Selector::parse(
                    "a[href='/unlock?redirect=%2Fmessages%3Fpeer%3Da%26other%3Db']"
                )
                .unwrap()
            )
            .count(),
        1
    );
    server.shutdown().await;
}
