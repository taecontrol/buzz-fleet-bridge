//! One agent's connection: sign in, follow its channels, claim and wake.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use buzz_ws_client::{NostrWsConnection, RelayMessage};
use nostr::{Event, EventBuilder, PublicKey, Tag, Timestamp};
use serde_json::json;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use crate::config::Agent;
use crate::health::Board;
use crate::wake::{self, tag, MESSAGE_KINDS};
use crate::webhook::{self, Payload};

/// The relay pings every 30 seconds. Silence this long means the connection is dead.
const SILENCE_LIMIT: Duration = Duration::from_secs(100);
/// How far before a "you were added" notice to look for the mention that caused it.
const INVITE_LOOKBACK_SECS: u64 = 5 * 60;
const MAX_BACKOFF_SECS: u64 = 60;
/// Waits before each attempt to read back a claim whose answer was lost.
const CONFIRM_WAITS: [u64; 5] = [2, 4, 8, 16, 32];

const CLAIM: &str = "👀";
const FAILED: &str = "⚠️";

/// What every agent connection shares.
pub struct Shared {
    pub http: reqwest::Client,
    pub fleet: HashSet<PublicKey>,
    pub catchup: Duration,
    pub board: Board,
    pub calls: TaskTracker,
}

/// Keeps the agent connected until `stop` fires, reconnecting with growing waits.
pub async fn run(agent: Agent, shared: Arc<Shared>, stop: CancellationToken) {
    let mut backoff = 1;
    loop {
        let started = Instant::now();
        let error = tokio::select! {
            result = session(&agent, &shared) => match result {
                Ok(()) => "connection ended".to_owned(),
                Err(err) => format!("{err:#}"),
            },
            () = stop.cancelled() => return,
        };
        tracing::warn!(agent = %agent.slug, %error, "disconnected");
        shared.board.disconnected(&agent.slug, error);
        if started.elapsed() > Duration::from_secs(MAX_BACKOFF_SECS) {
            backoff = 1;
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(backoff)) => {}
            () = stop.cancelled() => return,
        }
        backoff = (backoff * 2).min(MAX_BACKOFF_SECS);
    }
}

async fn session(agent: &Agent, shared: &Arc<Shared>) -> Result<()> {
    let live_mentions = relay_has_live_mentions(&shared.http, &agent.relay_url)
        .await
        .context("cannot read the relay's NIP-11 document")?;
    let mut conn = NostrWsConnection::connect_authenticated(
        &agent.relay_url,
        &agent.keys,
        Some(&agent.auth_tag),
    )
    .await
    .context("sign-in failed")?;
    shared.board.connected(&agent.slug);
    tracing::info!(agent = %agent.slug, live_mentions, "connected");

    let me = agent.pubkey().to_hex();
    let now = Timestamp::now().as_secs();
    let since = now.saturating_sub(shared.catchup.as_secs());

    conn.send_raw(&json!(["REQ", "members", {"kinds": [39002], "#p": [me], "limit": 1000}]))
        .await?;
    conn.send_raw(&json!(["REQ", "notices", {"kinds": [44100, 44101], "#p": [me], "since": now}]))
        .await?;

    let mut session = Session {
        agent,
        shared,
        channels: BTreeSet::new(),
        dms: BTreeSet::new(),
    };
    loop {
        match conn.next_event(SILENCE_LIMIT).await? {
            RelayMessage::Event {
                subscription_id,
                event,
            } => match subscription_id.as_str() {
                "members" => session.on_member_list(&event),
                "notices" => session.on_notice(&mut conn, &event).await?,
                _ => session.on_message(&mut conn, &event).await?,
            },
            // Live mentions start only once the DMs are known, so a mention
            // in a DM reaches the webhook as a DM.
            RelayMessage::Eose { subscription_id } if subscription_id == "members" => {
                conn.send_raw(&json!(["CLOSE", "members"])).await?;
                session.subscribe(&mut conn, since).await?;
                if live_mentions {
                    conn.send_raw(&json!(["REQ", "mentions", {
                        "kinds": [9], "#p": [me], "#t": ["buzz:mentions"], "since": since
                    }]))
                    .await?;
                }
            }
            // An empty reason answers a CLOSE the bridge sent itself. Any other
            // means the agent stopped hearing something, so a new connection
            // subscribes again and catches up.
            RelayMessage::Closed {
                subscription_id,
                message,
            } if !message.is_empty() => {
                anyhow::bail!("relay closed subscription {subscription_id}: {message}");
            }
            RelayMessage::Notice { message } => {
                tracing::info!(agent = %agent.slug, %message, "relay notice");
            }
            _ => {}
        }
    }
}

struct Session<'a> {
    agent: &'a Agent,
    shared: &'a Arc<Shared>,
    /// The channels and DMs the agent was in when it connected, followed by
    /// one subscription: one per channel would burst past the relay's quota.
    channels: BTreeSet<String>,
    dms: BTreeSet<String>,
}

impl Session<'_> {
    /// A channel or DM the agent was already in when it connected.
    fn on_member_list(&mut self, event: &Event) {
        if let Some(channel) = tag(event, "d") {
            self.join(channel, tag(event, "t") == Some("dm"));
        }
    }

    /// The agent was added to (44100) or removed from (44101) a channel.
    /// A new channel gets its own subscription, so the one for the channels
    /// the agent connected with is never replaced and never misses a message.
    async fn on_notice(&mut self, conn: &mut NostrWsConnection, event: &Event) -> Result<()> {
        let Some(channel) = tag(event, "h") else {
            return Ok(());
        };
        match event.kind.as_u16() {
            44100 => {
                let is_dm = tag(event, "t") == Some("dm");
                self.join(channel, is_dm);
                // Look back for the mention that caused the invite.
                let since = event
                    .created_at
                    .as_secs()
                    .saturating_sub(INVITE_LOOKBACK_SECS);
                let filter = self.filter(&[channel], is_dm, since);
                conn.send_raw(&json!(["REQ", format!("c:{channel}"), filter]))
                    .await?;
            }
            // The relay drops the channel from every subscription itself.
            44101 => {
                self.channels.remove(channel);
                self.dms.remove(channel);
                conn.send_raw(&json!(["CLOSE", format!("c:{channel}")]))
                    .await?;
                tracing::info!(agent = %self.agent.slug, %channel, "left channel");
            }
            _ => {}
        }
        Ok(())
    }

    fn join(&mut self, channel: &str, is_dm: bool) {
        self.channels.insert(channel.to_owned());
        if is_dm {
            self.dms.insert(channel.to_owned());
        }
    }

    /// Follows the channels the agent connected with, from `since`.
    async fn subscribe(&self, conn: &mut NostrWsConnection, since: u64) -> Result<()> {
        let channels: Vec<&str> = self
            .channels
            .difference(&self.dms)
            .map(String::as_str)
            .collect();
        let dms: Vec<&str> = self.dms.iter().map(String::as_str).collect();
        let mut request = vec![json!("REQ"), json!("channels")];
        if !channels.is_empty() {
            request.push(self.filter(&channels, false, since));
        }
        if !dms.is_empty() {
            request.push(self.filter(&dms, true, since));
        }
        if request.len() > 2 {
            conn.send_raw(&json!(request)).await?;
        }
        tracing::debug!(agent = %self.agent.slug, channels = channels.len(), dms = dms.len(), "following channels");
        Ok(())
    }

    /// Asks only for messages that can wake the agent: in channels, those
    /// that mention it; in DMs, all of them. So plain channel traffic never
    /// fills the relay's history page before a message that wakes the agent.
    fn filter(&self, channels: &[&str], dms: bool, since: u64) -> serde_json::Value {
        if dms {
            json!({"kinds": MESSAGE_KINDS, "#h": channels, "since": since})
        } else {
            json!({
                "kinds": MESSAGE_KINDS, "#h": channels,
                "#p": [self.agent.pubkey().to_hex()], "since": since
            })
        }
    }

    async fn on_message(&mut self, conn: &mut NostrWsConnection, event: &Event) -> Result<()> {
        let in_dm = wake::channel_id(event).is_some_and(|c| self.dms.contains(c));
        let Some(wake) = wake::decide(event, &self.agent.pubkey(), in_dm, &self.shared.fleet)
        else {
            return Ok(());
        };

        // The claim is the only record that a message was handled. The relay
        // stores one identical reaction per author and message and answers
        // "duplicate" to the next, so a replay or a second bridge stops here.
        let claim = reaction(self.agent, event, CLAIM)?;
        let payload = Payload::new(self.agent, wake, event, claim.id.to_hex());
        let ok = match conn.send_event(claim.clone()).await {
            Ok(ok) => ok,
            Err(err) => {
                // The relay may have stored the 👀 before the connection
                // dropped. Its stored copy decides whether this claim won.
                self.wake(payload, event, Some(claim));
                return Err(err.into());
            }
        };
        if !ok.accepted {
            // A busy relay refuses for now: a new connection replays the
            // message and claims it again. Any other refusal is final.
            anyhow::ensure!(
                !is_temporary(&ok.message),
                "relay could not take the claim yet: {}",
                ok.message
            );
            if !ok.message.starts_with("duplicate") {
                tracing::warn!(agent = %self.agent.slug, message_id = %event.id, reason = %ok.message, "could not claim message");
            }
            return Ok(());
        }

        self.wake(payload, event, None);
        Ok(())
    }

    /// Calls the webhook in the background. `unconfirmed` is a claim whose
    /// answer was lost: the agent wakes only if the relay holds that very claim.
    fn wake(&self, payload: Payload, message: &Event, unconfirmed: Option<Event>) {
        let agent = self.agent.clone();
        let shared = Arc::clone(self.shared);
        let message = message.clone();
        self.shared.calls.spawn(async move {
            if let Some(claim) = unconfirmed {
                match relay_holds(&agent, &claim).await {
                    Ok(true) => {}
                    Ok(false) => return,
                    Err(err) => {
                        tracing::error!(agent = %agent.slug, message_id = %message.id, error = %format!("{err:#}"), "could not confirm the claim, so the agent may not wake");
                        return;
                    }
                }
            }
            tracing::info!(agent = %agent.slug, message_id = %message.id, wake = payload.event, "waking agent");
            match webhook::deliver(&shared.http, &agent, &payload).await {
                Ok(()) => tracing::info!(agent = %agent.slug, message_id = %message.id, "webhook accepted"),
                Err(failure) => {
                    tracing::error!(agent = %agent.slug, message_id = %message.id, %failure, "agent did not wake");
                    if let Err(err) = mark_failed(&agent, &message).await {
                        tracing::error!(agent = %agent.slug, error = %format!("{err:#}"), "could not add the failure reaction");
                    }
                }
            }
        });
    }
}

/// Whether the relay stored this exact claim. Two bridge copies can sign the
/// same claim id in the same second, so the signature tells whose it is.
async fn relay_holds(agent: &Agent, claim: &Event) -> Result<bool> {
    // An empty read is not an answer yet: the write may still be committing.
    let mut last = Ok(None);
    for wait in CONFIRM_WAITS {
        tokio::time::sleep(Duration::from_secs(wait)).await;
        last = stored_signature(agent, claim).await;
        if let Ok(Some(signature)) = &last {
            return Ok(*signature == claim.sig);
        }
    }
    // Never stored: the reconnect's replay claims the message again.
    last.map(|_| false)
}

async fn stored_signature(
    agent: &Agent,
    claim: &Event,
) -> Result<Option<nostr::secp256k1::schnorr::Signature>> {
    let mut conn = NostrWsConnection::connect_authenticated(
        &agent.relay_url,
        &agent.keys,
        Some(&agent.auth_tag),
    )
    .await?;
    conn.send_raw(&json!(["REQ", "claim", {"ids": [claim.id.to_hex()]}]))
        .await?;
    let mut stored = None;
    loop {
        match conn.next_event(Duration::from_secs(15)).await? {
            RelayMessage::Event { event, .. } if event.id == claim.id => stored = Some(event.sig),
            RelayMessage::Eose { .. } => break,
            RelayMessage::Closed { message, .. } => {
                anyhow::bail!("relay refused the read: {message}")
            }
            _ => {}
        }
    }
    let _ = conn.disconnect().await;
    Ok(stored)
}

/// Adds the ⚠️ reaction on a short-lived connection of its own.
async fn mark_failed(agent: &Agent, message: &Event) -> Result<()> {
    let mut conn = NostrWsConnection::connect_authenticated(
        &agent.relay_url,
        &agent.keys,
        Some(&agent.auth_tag),
    )
    .await?;
    let ok = conn.send_event(reaction(agent, message, FAILED)?).await?;
    let _ = conn.disconnect().await;
    anyhow::ensure!(
        ok.accepted || ok.message.starts_with("duplicate"),
        "relay refused: {}",
        ok.message
    );
    Ok(())
}

fn reaction(agent: &Agent, message: &Event, emoji: &str) -> Result<Event> {
    let mut builder: EventBuilder = buzz_sdk::build_reaction(message.id, emoji)?;
    if let Some(channel) = wake::channel_id(message) {
        builder = builder.tag(Tag::parse(["h", channel])?);
    }
    Ok(builder.sign_with_keys(&agent.keys)?)
}

/// NIP-01 refusals that mean "not now" rather than "never".
fn is_temporary(refusal: &str) -> bool {
    refusal.starts_with("rate-limited:") || refusal.starts_with("error:")
}

/// Whether the relay advertises live mention subscriptions in its NIP-11 document.
async fn relay_has_live_mentions(http: &reqwest::Client, relay_url: &str) -> Result<bool> {
    let info_url = relay_url
        .replacen("wss://", "https://", 1)
        .replacen("ws://", "http://", 1);
    let response = http
        .get(&info_url)
        .header("Accept", "application/nostr+json")
        .timeout(Duration::from_secs(10))
        .send()
        .await?;
    // The HTTP client follows no redirects, so a 3xx is a failure too.
    anyhow::ensure!(
        response.status().is_success(),
        "answered {}",
        response.status()
    );
    let info: serde_json::Value = response.json().await?;
    Ok(info.get("live_mentions").is_some_and(|v| !v.is_null()))
}
