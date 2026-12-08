use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use tower_service::Service as _;

use crate::{StaticAssetService, StaticAssets};

#[tokio::test]
async fn nested_assets_are_keyed_and_served_with_forward_slashes() {
    let temp_root = std::env::temp_dir().join(format!(
        "axum-dpc-static-assets-test-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&temp_root);
    let nested_dir = temp_root.join("libs").join("prismjs");
    std::fs::create_dir_all(&nested_dir).unwrap();
    std::fs::write(temp_root.join("style.css"), b"body {}").unwrap();
    std::fs::write(nested_dir.join("prism.min.css"), b".token {}").unwrap();

    let assets = Arc::new(StaticAssets::load(&temp_root).await.unwrap());
    let _ = std::fs::remove_dir_all(&temp_root);

    assert!(assets.get("style.css").is_some());
    assert!(assets.get("libs/prismjs/prism.min.css").is_some());

    let mut service = StaticAssetService::new(assets);
    let ok_resp = service
        .call(
            Request::builder()
                .uri("/libs/prismjs/prism.min.css")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(ok_resp.status(), StatusCode::OK);

    let missing_resp = service
        .call(
            Request::builder()
                .uri("/libs/prismjs/missing.css")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(missing_resp.status(), StatusCode::NOT_FOUND);
}
