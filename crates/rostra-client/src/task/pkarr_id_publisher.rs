use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use pkarr::SignedPacket;
use rand::RngExt as _;
use rostra_client_db::CurrentState;
use rostra_core::ShortEventId;
use rostra_core::browser_signing::Discovery;
use rostra_core::id::{RostraId, ToShort as _};
use rostra_util_error::BoxedErrorResult;
use rostra_util_fmt::AsFmtOption as _;
use snafu::ResultExt as _;
use tracing::{debug, info, instrument, trace, warn};

use crate::client::Client;
use crate::error::{IdPublishError, IdPublishResult, PkarrPublishSnafu};
use crate::event_signer::EventSigner;
use crate::id::{CompactTicket, IdPublishedData};
use crate::pkarr_client::PkarrClient;
const LOG_TARGET: &str = "rostra::id-publish";

pub fn publishing_interval() -> Duration {
    Duration::from_secs(360)
}

pub struct PkarrIdPublisher<S> {
    client: crate::client::ClientHandle,
    pkarr_client: Arc<PkarrClient>,
    signer: S,
    self_head: CurrentState<Option<ShortEventId>>,
}

impl<S: EventSigner> PkarrIdPublisher<S> {
    fn self_id(&self) -> RostraId {
        self.signer.id()
    }
}

impl<S: EventSigner> PkarrIdPublisher<S> {
    pub fn new(client: &Client, id_secret: S) -> Self {
        debug!(target: LOG_TARGET, pkarr_id = %id_secret.id().to_unprefixed_z32_string(), "Starting ID publishing task" );
        Self {
            client: client.handle(),
            signer: id_secret,
            pkarr_client: client.pkarr_client(),
            self_head: client.self_head_subscribe(),
        }
    }

    /// Run the thread
    #[instrument(target = LOG_TARGET, name = "pkarr-id-publisher", skip(self), fields(self_id = %self.self_id().fmt_short()), ret)]
    pub async fn run(mut self) {
        info!(target: LOG_TARGET, "Starting pkarr id publisher");
        let mut interval = tokio::time::interval(publishing_interval());
        let mut attempt = 0u64;
        loop {
            tokio::select! {
                // either periodically
                _ = interval.tick() => (),
                // or when our head changes
                res = self.self_head.changed() => {
                    debug!(target: LOG_TARGET, "Publishing updated after our head changed");
                    if res.is_err() {
                        break;
                    }
                }
            }
            trace!(target: LOG_TARGET, "Woke up");

            let leader_wait_started_at = Instant::now();
            self.wait_for_your_turn().await;
            log_publisher_transition(leader_wait_started_at.elapsed());

            let (addr, head) = {
                let Some(app) = self.client.app_ref_opt() else {
                    debug!(target: LOG_TARGET, "Client gone, quitting");
                    break;
                };
                (
                    app.iroh_address()
                        .await
                        .inspect_err(|err| {
                            warn!(target: LOG_TARGET, %err, "No iroh addresses to publish yet");
                        })
                        .ok(),
                    app.events_head().await,
                )
            };

            let ticket = addr.map(CompactTicket::from);

            let id_data = IdPublishedData { ticket, head };
            attempt = attempt.saturating_add(1);

            if let Err(err) = publish_attempt(attempt, head, self.publish(id_data)).await {
                warn!(target: LOG_TARGET, %err, "Failed to publish to pkarr");
            }
        }
    }

    /// Publish current state
    async fn publish(&self, data: IdPublishedData) -> IdPublishResult<()> {
        trace!(
            target: LOG_TARGET,
            id = %self.self_id().to_short(),
            ticket = ?data.ticket,
            head = %data.head.fmt_option(),
            "Publishing RostraId"
        );
        let instant = Instant::now();

        let Some(ticket) = &data.ticket else {
            return Ok(());
        };
        let discovery = Discovery {
            id: self.self_id(),
            endpoint: ticket.to_iroh_node_id(),
            head: data.head,
            timestamp: u64::try_from(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_micros(),
            )
            .unwrap_or(u64::MAX),
        };
        let signature = self
            .signer
            .sign_discovery(discovery.clone())
            .await
            .map_err(|source| IdPublishError::DiscoverySigning { source })?;
        let mut payload = signature.as_slice().to_vec();
        payload.extend(discovery.timestamp.to_be_bytes());
        payload.extend(
            discovery
                .packet()
                .map_err(|_| IdPublishError::InvalidDiscovery)?,
        );
        let public_key = self
            .self_id()
            .try_into()
            .map_err(|_| IdPublishError::InvalidDiscovery)?;
        let packet = SignedPacket::from_relay_payload(&public_key, &payload.into())
            .map_err(|_| IdPublishError::InvalidDiscovery)?;

        self.pkarr_client
            .publish(&packet)
            .await
            .context(PkarrPublishSnafu)?;

        debug!(
            target: LOG_TARGET,
            time_ms = instant.elapsed().as_millis(),
            id = %self.self_id().to_short(),
            head = %data.head.fmt_option(),
            "Published RostraId"
        );

        Ok(())
    }

    async fn wait_for_your_turn(&self) {
        let mut failures_count = 0;

        debug!(
            target: LOG_TARGET,
            "Checking for other alive peers"
        );
        loop {
            if 3 < failures_count {
                break;
            }
            if self.connect_self().await.is_err() {
                failures_count += 1;
            } else {
                trace!(target: LOG_TARGET, "Detect other peer alive, waiting");
                failures_count = 0;
            }
            let secs = rand::rng().random_range(1..10);
            tokio::time::sleep(Duration::from_secs(secs)).await;
        }
    }

    async fn connect_self(&self) -> BoxedErrorResult<()> {
        let client = self.client.client_ref()?;
        let conn = client.connect_by_pkarr_resolution(self.self_id()).await?;

        conn.ping(3).await?;

        Ok(())
    }
}

async fn publish_attempt<F>(attempt: u64, head: Option<ShortEventId>, publish: F) -> F::Output
where
    F: Future,
    F::Output: PublishAttemptResult,
{
    let started_at = Instant::now();
    let result = publish.await;
    let outcome = if result.is_success() {
        "success"
    } else {
        "failure"
    };
    debug!(
        target: LOG_TARGET,
        parent: None,
        attempt,
        head = %head.fmt_option(),
        elapsed_ms = started_at.elapsed().as_millis(),
        outcome,
        "Pkarr publish attempt completed"
    );
    result
}

trait PublishAttemptResult {
    fn is_success(&self) -> bool;
}

impl<T, E> PublishAttemptResult for Result<T, E> {
    fn is_success(&self) -> bool {
        self.is_ok()
    }
}

fn log_publisher_transition(elapsed: Duration) {
    debug!(
        target: LOG_TARGET,
        parent: None,
        elapsed_ms = elapsed.as_millis(),
        "Leader wait completed; assuming Pkarr publisher role"
    );
}

#[cfg(test)]
mod tests;
