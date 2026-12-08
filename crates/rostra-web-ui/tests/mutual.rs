mod common;

use std::collections::BTreeSet;

use common::TestServer;
use rostra_core::event::{PersonasTagsSelector, VerifiedEvent, VerifiedEventContent};
use rostra_core::id::RostraIdSecretKey;
use scraper::{Html, Selector};

#[test_log::test(tokio::test(flavor = "multi_thread"))]
async fn mutual_follow_timeline_shows_only_followees_who_follow_back() {
    let server = TestServer::start().await;
    let driver = server.driver();
    let (viewer_id, viewer_secret) = driver.login_new_identity().await;
    let viewer_client = server.client(viewer_id).await;

    // Synthetic identities
    let b_secret = RostraIdSecretKey::generate();
    let b_id = b_secret.id();
    let c_secret = RostraIdSecretKey::generate();
    let c_id = c_secret.id();
    let d_secret = RostraIdSecretKey::generate();
    let d_id = d_secret.id();

    // B and C follow viewer back (plant into viewer's DB). D does not.
    for secret in [&b_secret, &c_secret] {
        let author_client = server.client(secret.id()).await;
        let follow = author_client
            .follow(*secret, viewer_id, PersonasTagsSelector::default())
            .await
            .expect("publish follow-back");
        let content = author_client
            .db()
            .get_event_content(follow.event_id)
            .await
            .unwrap();
        let content = VerifiedEventContent::verify(follow, content).unwrap();
        viewer_client
            .store_event_with_content(content.event_id(), &content)
            .await
            .unwrap();
    }

    // Viewer follows B, C, D.
    for id in [b_id, c_id, d_id] {
        viewer_client
            .follow(viewer_secret, id, PersonasTagsSelector::default())
            .await
            .expect("viewer follows");
    }

    // Plant one social post from B, C, D into viewer's DB.
    for (secret, body) in [
        (b_secret, "post from mutual B"),
        (c_secret, "post from mutual C"),
        (d_secret, "post from non-mutual D"),
    ] {
        let author_client = server.client(secret.id()).await;
        let post: VerifiedEvent = author_client
            .social_post(secret, body.to_owned(), None, BTreeSet::new())
            .await
            .expect("publish post");
        let content = author_client
            .db()
            .get_event_content(post.event_id)
            .await
            .unwrap();
        let content = VerifiedEventContent::verify(post, content).unwrap();
        viewer_client
            .store_event_with_content(content.event_id(), &content)
            .await
            .unwrap();
    }

    let following = Html::parse_document(&driver.get("/following").await.text().await.unwrap());
    let mutual = Html::parse_document(&driver.get("/following/mutual").await.text().await.unwrap());

    let body_text = |doc: &Html| doc.root_element().text().collect::<String>();
    let following_text = body_text(&following);
    let mutual_text = body_text(&mutual);

    assert!(following_text.contains("post from mutual B"));
    assert!(following_text.contains("post from mutual C"));
    assert!(following_text.contains("post from non-mutual D"));

    assert!(mutual_text.contains("post from mutual B"));
    assert!(mutual_text.contains("post from mutual C"));
    assert!(
        !mutual_text.contains("post from non-mutual D"),
        "non-mutual followee must not appear on mutual timeline"
    );

    // sanity: destination exists and is nested/active in markup
    let selector = Selector::parse(
        ".o-appNav__item.-active.-nested[href='/following/mutual'][aria-current='page']",
    )
    .unwrap();
    assert!(mutual.select(&selector).next().is_some());
}
