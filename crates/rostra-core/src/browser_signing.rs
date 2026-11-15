//! Typed, versioned requests shared by the browser and its serving endpoint.

use serde::{Deserialize, Serialize};
use simple_dns::rdata::RData;
use simple_dns::{CLASS, Name, Packet, ResourceRecord};

/// Existing media accepts 200 MiB of data. Its CBOR byte array can use two
/// encoded bytes per data byte; reserve bounded overhead for MIME and map keys.
pub const MAX_EVENT_CONTENT_BYTES: usize = 400 * 1024 * 1024 + 1024;

/// Browser module ABI and socket framing compatibility version.
pub const BROWSER_IDENTITY_VERSION: u32 = 1;

use crate::ShortEventId;
use crate::event::{Event, EventContentRaw, IrohNodeId};
use crate::id::RostraId;

/// One bounded signing request; arbitrary byte signing is not exposed.
#[derive(Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SigningRequest {
    /// A public event with its exact committed content.
    Event {
        /// Immutable candidate header.
        event: Event,
        /// Exact content bytes, checked against the header.
        content: EventContentRaw,
    },
    /// Best-effort publication of this server's endpoint and current head.
    Discovery(Discovery),
}

impl SigningRequest {
    /// Bound interactive waits while allowing large existing media transfers.
    pub fn timeout(&self) -> std::time::Duration {
        let bytes = match self {
            Self::Event { content, .. } => content.as_ref().len(),
            Self::Discovery(_) => 0,
        };
        std::time::Duration::from_secs(10 + (bytes / (1024 * 1024)) as u64)
    }
}

/// Discovery fields from which both peers independently construct the packet.
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Discovery {
    /// Account whose DNS name is being updated.
    pub id: RostraId,
    /// Independent server transport identity approved at authentication.
    pub endpoint: IrohNodeId,
    /// Optional advertised DAG head.
    pub head: Option<ShortEventId>,
    /// Microsecond sequence timestamp, bounded by the browser's clock.
    pub timestamp: u64,
}

impl Discovery {
    /// Encode the existing pkarr DNS records, without any secret.
    pub fn packet(&self) -> Result<Vec<u8>, String> {
        let origin = self.id.to_unprefixed_z32_string();
        let ticket = data_encoding::BASE64URL_NOPAD.encode(self.endpoint.as_slice());
        let endpoint_name = format!("rostra-p2p.{origin}");
        let head_name = format!("rostra-head.{origin}");
        let mut packet = Packet::new_reply(0);
        packet.answers.push(ResourceRecord::new(
            Name::new(&endpoint_name).map_err(|_| "Invalid endpoint name")?,
            CLASS::IN,
            1081,
            RData::TXT(ticket.as_str().try_into().map_err(|_| "Invalid ticket")?),
        ));
        let head = self.head.map(|head| head.to_string());
        if let Some(head) = &head {
            packet.answers.push(ResourceRecord::new(
                Name::new(&head_name).map_err(|_| "Invalid head name")?,
                CLASS::IN,
                1081,
                RData::TXT(head.as_str().try_into().map_err(|_| "Invalid head")?),
            ));
        }
        packet
            .build_bytes_vec_compressed()
            .map_err(|_| "Invalid packet".into())
    }

    /// Construct the BEP44 signature preimage, preserving existing wire format.
    pub fn signable(&self) -> Result<Vec<u8>, String> {
        let packet = self.packet()?;
        let mut bytes = format!("3:seqi{}e1:v{}:", self.timestamp, packet.len()).into_bytes();
        bytes.extend(packet);
        Ok(bytes)
    }
}

/// Domain-separated proof binding an identity to this origin and challenge.
pub fn auth_message(id: RostraId, origin: &str, nonce: &str) -> Vec<u8> {
    format!("rostra-browser-auth-v1\n{origin}\n{id}\n{nonce}\n").into_bytes()
}
