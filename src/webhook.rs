//! The call to an agent's webhook.

use std::time::Duration;

use nostr::nips::nip19::ToBech32;
use nostr::Event;
use serde::Serialize;

use crate::config::Agent;
use crate::wake::{self, Wake};

/// Waits between attempts. At most seven attempts over about two minutes.
const RETRY_WAITS: [u64; 6] = [2, 4, 8, 16, 32, 64];
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// The webhook body, version 1. A new field never changes an old one.
#[derive(Debug, Serialize)]
pub struct Payload {
    pub version: u8,
    pub event: &'static str,
    pub agent: String,
    pub agent_pubkey: String,
    pub relay: String,
    pub channel_id: Option<String>,
    pub message_id: String,
    pub thread_root_id: Option<String>,
    pub author: String,
    pub author_npub: String,
    pub text: String,
    pub timestamp: u64,
    pub delivery_id: String,
}

impl Payload {
    /// `delivery_id` is the id of the agent's 👀 claim on the message: one
    /// per agent and message, the same on every attempt.
    pub fn new(agent: &Agent, wake: Wake, message: &Event, delivery_id: String) -> Self {
        Self {
            version: 1,
            event: wake.as_str(),
            agent: agent.slug.clone(),
            agent_pubkey: agent.pubkey().to_hex(),
            relay: agent.relay_url.clone(),
            channel_id: wake::channel_id(message).map(str::to_owned),
            message_id: message.id.to_hex(),
            thread_root_id: wake::thread_root(message),
            author: message.pubkey.to_hex(),
            author_npub: message.pubkey.to_bech32().unwrap_or_default(),
            text: message.content.clone(),
            timestamp: message.created_at.as_secs(),
            delivery_id,
        }
    }
}

/// The HTTP client for webhook calls. A redirect answers the POST with a page
/// that never saw the call (a login or maintenance page), so it is not followed
/// and counts as a failed call.
pub fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(concat!("buzz-fleet-bridge/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .build()
}

/// Posts `payload` and returns the failure when the agent did not wake.
///
/// It retries only when the webhook surely did not act on the call: the
/// connection never opened, or the webhook answered 429. Any other failure
/// may come after the agent woke, so retrying it could wake the agent twice:
/// a timeout, a dropped answer, or a 502, 503, or 504 that a proxy returns
/// when the webhook dropped its answer.
pub async fn deliver(
    client: &reqwest::Client,
    agent: &Agent,
    payload: &Payload,
) -> Result<(), String> {
    let mut waits = RETRY_WAITS.iter();
    loop {
        let failure = match post(client, agent, payload).await {
            Ok(status) if status.is_success() => return Ok(()),
            Ok(status) if not_processed(status) => format!("webhook answered {status}"),
            Ok(status) => return Err(format!("webhook refused the call with {status}")),
            // The URL may carry a credential, so errors are logged without it.
            Err(err) if err.is_connect() => format!("webhook unreachable: {}", err.without_url()),
            Err(err) => return Err(format!("webhook call failed: {}", err.without_url())),
        };
        let Some(wait) = waits.next() else {
            return Err(failure);
        };
        tracing::warn!(agent = %agent.slug, %failure, retry_in_secs = wait, "webhook call failed");
        tokio::time::sleep(Duration::from_secs(*wait)).await;
    }
}

async fn post(
    client: &reqwest::Client,
    agent: &Agent,
    payload: &Payload,
) -> reqwest::Result<reqwest::StatusCode> {
    let mut request = client
        .post(agent.webhook_url.clone())
        .timeout(REQUEST_TIMEOUT)
        .json(payload);
    if let Some(secret) = &agent.webhook_secret {
        request = request.bearer_auth(secret);
    }
    Ok(request.send().await?.status())
}

/// The one status that says the webhook did not process the call.
fn not_processed(status: reqwest::StatusCode) -> bool {
    status == reqwest::StatusCode::TOO_MANY_REQUESTS
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use nostr::{EventBuilder, Keys, Kind, Tag};

    use super::*;

    #[test]
    fn payload_keeps_the_pilot_fields_and_adds_text_and_thread() {
        let agent_keys = Keys::generate();
        let agent = Agent {
            slug: "scout".into(),
            keys: agent_keys.clone(),
            auth_tag: Tag::parse(["auth", "x", "", "y"]).unwrap(),
            relay_url: "wss://relay.example".into(),
            webhook_url: "https://hooks.example".parse().unwrap(),
            webhook_secret: None,
        };
        let author = Keys::generate();
        let root = "c".repeat(64);
        let message = EventBuilder::new(Kind::Custom(9), "@Scout \"quoted\"\nline")
            .tags([
                Tag::parse(["h", "chan"]).unwrap(),
                Tag::parse(["e", &root, "", "reply"]).unwrap(),
                Tag::parse(["p", &agent_keys.public_key().to_hex()]).unwrap(),
            ])
            .sign_with_keys(&author)
            .unwrap();

        let json = serde_json::to_value(Payload::new(&agent, Wake::Mention, &message, "d1".into()))
            .unwrap();

        assert_eq!(json["version"], 1);
        assert_eq!(json["event"], "mention");
        assert_eq!(json["agent"], "scout");
        assert_eq!(json["relay"], "wss://relay.example");
        assert_eq!(json["channel_id"], "chan");
        assert_eq!(json["message_id"], message.id.to_hex());
        assert_eq!(json["thread_root_id"], root);
        assert_eq!(json["author"], author.public_key().to_hex());
        assert!(json["author_npub"].as_str().unwrap().starts_with("npub1"));
        assert_eq!(json["text"], "@Scout \"quoted\"\nline");
        assert_eq!(json["timestamp"], message.created_at.as_secs());
        assert_eq!(json["delivery_id"], "d1");
    }

    /// A webhook that answers each POST with the next scripted reply, where
    /// `None` reads the whole request and then drops the connection unanswered.
    /// Returns its URL and the number of POSTs it received.
    async fn webhook(replies: Vec<Option<&'static str>>) -> (String, Arc<AtomicUsize>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/run", listener.local_addr().unwrap());
        let posts = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&posts);
        tokio::spawn(async move {
            for reply in replies {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                let mut buf = [0u8; 4096];
                while !String::from_utf8_lossy(&request).contains("\"delivery_id\"") {
                    let n = socket.read(&mut buf).await.unwrap();
                    request.extend_from_slice(&buf[..n]);
                }
                assert!(request.starts_with(b"POST "));
                seen.fetch_add(1, Ordering::SeqCst);
                if let Some(reply) = reply {
                    let response = format!(
                        "HTTP/1.1 {reply}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
                    );
                    socket.write_all(response.as_bytes()).await.unwrap();
                }
            }
        });
        (url, posts)
    }

    fn agent_with(url: &str) -> Agent {
        Agent {
            slug: "demo".into(),
            keys: Keys::generate(),
            auth_tag: Tag::parse(["auth", "x", "", "y"]).unwrap(),
            relay_url: "wss://relay.example".into(),
            webhook_url: url.parse().unwrap(),
            webhook_secret: None,
        }
    }

    fn payload(agent: &Agent) -> Payload {
        let message = EventBuilder::new(Kind::Custom(9), "hi")
            .sign_with_keys(&Keys::generate())
            .unwrap();
        Payload::new(agent, Wake::Mention, &message, "d1".into())
    }

    #[tokio::test]
    async fn a_call_whose_answer_is_lost_is_not_sent_again() {
        let (url, posts) = webhook(vec![None, Some("200 OK")]).await;
        let agent = agent_with(&url);

        let result = deliver(&client().unwrap(), &agent, &payload(&agent)).await;

        assert!(result.is_err(), "{result:?}");
        assert_eq!(posts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_503_is_not_sent_again() {
        let (url, posts) = webhook(vec![Some("503 Service Unavailable"), Some("200 OK")]).await;
        let agent = agent_with(&url);

        let result = deliver(&client().unwrap(), &agent, &payload(&agent)).await;

        assert!(result.unwrap_err().contains("503"));
        assert_eq!(posts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_redirect_is_a_failed_call() {
        let (url, posts) = webhook(vec![Some("302 Found\r\nlocation: /maintenance")]).await;
        let agent = agent_with(&url);

        let result = deliver(&client().unwrap(), &agent, &payload(&agent)).await;

        assert!(result.unwrap_err().contains("302"));
        assert_eq!(posts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_rate_limited_call_is_sent_again() {
        let (url, posts) = webhook(vec![Some("429 Too Many Requests"), Some("200 OK")]).await;
        let agent = agent_with(&url);

        let result = deliver(&client().unwrap(), &agent, &payload(&agent)).await;

        assert_eq!(result, Ok(()));
        assert_eq!(posts.load(Ordering::SeqCst), 2);
    }
}
