//! Sign and publish a private media event and a private post embedding it via
//! the Web UI REST API. Invoked by `scripts/post-private-media.sh`.

#[cfg(test)]
#[path = "post_private_media/tests.rs"]
mod tests;

use std::collections::BTreeSet;
use std::io::Read as _;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use data_encoding::HEXLOWER;
use rostra_core::ShortEventId;
use rostra_core::event::content_kind::{SocialMedia, SocialPost};
use rostra_core::event::{
    AccessClass, Event, EventContentKind as _, EventContentRaw, EventKind, SignedEvent,
};
use rostra_core::id::{RostraIdSecretKey, ToShort as _};
use serde_json::json;

/// `/publish` caps the JSON body at 2 MiB; hex encoding doubles content bytes.
const MAX_MEDIA_BYTES: u64 = 900_000;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if !(4..=5).contains(&args.len()) {
        eprintln!(
            "usage: post_private_media <base_url> <file> <mime> [expected_rostra_id] (mnemonic on stdin)"
        );
        std::process::exit(2);
    }
    let base = args[1].trim_end_matches('/');
    let file_path = &args[2];
    let mime = &args[3];
    let expected_id = args.get(4).map(String::as_str);

    let mut mnemonic = String::new();
    std::io::stdin()
        .read_to_string(&mut mnemonic)
        .context("reading BIP39 mnemonic from stdin")?;
    let secret: RostraIdSecretKey = mnemonic
        .trim()
        .parse()
        .context("invalid 24-word BIP39 mnemonic")?;

    let metadata = std::fs::metadata(file_path)
        .with_context(|| format!("cannot stat {file_path}"))?;
    if metadata.len() > MAX_MEDIA_BYTES {
        bail!(
            "file is {} bytes; REST /publish supports at most {MAX_MEDIA_BYTES} bytes for media",
            metadata.len()
        );
    }

    let rostra_id = secret.id();
    if let Some(expected) = expected_id {
        let expected: rostra_core::id::RostraId = expected
            .trim()
            .parse()
            .context("invalid expected RostraId")?;
        if expected != rostra_id {
            bail!(
                "expected RostraId {expected} does not match the secret's identity {rostra_id}"
            );
        }
    }
    let api = format!("{base}/api/{rostra_id}");
    let client = reqwest::Client::new();

    let heads_body = client
        .get(format!("{api}/heads"))
        .header("X-Rostra-Api-Version", "0")
        .send()
        .await
        .context("GET /heads failed")?
        .error_for_status()
        .context("GET /heads returned an error")?
        .text()
        .await?;
    let heads: serde_json::Value = serde_json::from_str(&heads_body).context("invalid /heads JSON")?;
    let head = heads
        .get("heads")
        .and_then(|heads| heads.as_array())
        .and_then(|heads| heads.first())
        .and_then(|head| head.as_str())
        .map(str::to_owned);
    let parent_prev = head
        .as_deref()
        .map(str::parse::<ShortEventId>)
        .transpose()
        .context("invalid head event ID")?;

    let media = SocialMedia {
        mime: mime.clone(),
        data: std::fs::read(file_path).with_context(|| format!("cannot read {file_path}"))?,
    };
    let media_raw = media.serialize_cbor().context("media CBOR encoding failed")?;
    let mut media_event = Event::builder_raw_content()
        .author(rostra_id)
        .kind(EventKind::SOCIAL_MEDIA)
        .singleton_aux_key(media.singleton_key_aux().unwrap_or_default())
        .parent_prev(parent_prev.unwrap_or_default())
        .content(&media_raw)
        .build();
    media_event.flags |= AccessClass::PRIVATE_OWN_ONLY_BITS;
    let signed_media = media_event.signed_by(secret);
    publish(&client, &api, &signed_media, &media_raw).await?;
    let media_id = signed_media.compute_id().to_short();

    let filename = Path::new(file_path)
        .file_name()
        .and_then(|name| name.to_str())
        .context("file name is not valid UTF-8")?;
    let body = format!("{filename}\n\n![{filename}](rostra-media:{media_id})");
    let post = SocialPost::new(body, None, BTreeSet::new());
    let post_raw = post.serialize_cbor().context("post CBOR encoding failed")?;
    let mut post_event = Event::builder_raw_content()
        .author(rostra_id)
        .kind(EventKind::SOCIAL_POST)
        .parent_prev(media_id)
        .content(&post_raw)
        .build();
    post_event.flags |= AccessClass::PRIVATE_OWN_ONLY_BITS;
    let signed_post = post_event.signed_by(secret);
    publish(&client, &api, &signed_post, &post_raw).await?;

    println!("media_event_id={media_id}");
    println!("post_event_id={}", signed_post.compute_id().to_short());
    Ok(())
}

fn publish_payload(signed: &SignedEvent, content: &EventContentRaw) -> serde_json::Value {
    json!({
        "event": signed.event,
        "sig": HEXLOWER.encode(signed.sig.as_slice()),
        "content": HEXLOWER.encode(content.as_ref()),
    })
}

async fn publish(
    client: &reqwest::Client,
    api: &str,
    signed: &SignedEvent,
    content: &EventContentRaw,
) -> Result<()> {
    let request = publish_payload(signed, content);
    let response = client
        .post(format!("{api}/publish"))
        .header("X-Rostra-Api-Version", "0")
        .header("Content-Type", "application/json")
        .body(request.to_string())
        .send()
        .await
        .context("POST /publish failed")?;
    let status = response.status();
    let body = response.text().await?;
    if !status.is_success() {
        bail!("POST /publish returned {status}: {body}");
    }
    Ok(())
}
