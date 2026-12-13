use std::time::Duration;

use anyhow::{bail, Context, Result};
use nostr::{Keys, PublicKey, Tag};

/// One agent the bridge wakes.
#[derive(Clone)]
pub struct Agent {
    pub slug: String,
    pub keys: Keys,
    pub auth_tag: Tag,
    pub relay_url: String,
    pub webhook_url: reqwest::Url,
    pub webhook_secret: Option<String>,
}

impl Agent {
    pub fn pubkey(&self) -> PublicKey {
        self.keys.public_key()
    }
}

pub struct Config {
    pub agents: Vec<Agent>,
    pub catchup: Duration,
    pub port: u16,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let value = |name: &str| {
            get(name)
                .map(|v| v.trim().to_owned())
                .filter(|v| !v.is_empty())
        };
        let required = |name: &str| value(name).with_context(|| format!("{name} is not set"));

        let default_relay = value("BUZZ_RELAY_URL");
        let slugs = required("BRIDGE_AGENTS")?;

        let mut agents = Vec::new();
        for slug in slugs.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if !slug.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                bail!("agent slug {slug:?} may only hold letters, digits, and underscores");
            }
            let prefix = format!("AGENT_{}_", slug.to_ascii_uppercase());
            let var = |field: &str| format!("{prefix}{field}");

            let keys = Keys::parse(&required(&var("NSEC"))?)
                .with_context(|| format!("{} is not a valid key", var("NSEC")))?;
            let auth_tag = parse_auth_tag(&required(&var("AUTH_TAG"))?)
                .with_context(|| format!("{} is not a valid NIP-OA tag", var("AUTH_TAG")))?;
            let relay_url = value(&var("RELAY_URL"))
                .or_else(|| default_relay.clone())
                .with_context(|| format!("set {} or BUZZ_RELAY_URL", var("RELAY_URL")))?;
            let webhook_url = webhook_url(&required(&var("WEBHOOK_URL"))?)
                .with_context(|| format!("{} must be an http(s) URL", var("WEBHOOK_URL")))?;

            agents.push(Agent {
                slug: slug.to_ascii_lowercase(),
                keys,
                auth_tag,
                relay_url,
                webhook_url,
                webhook_secret: value(&var("WEBHOOK_SECRET")),
            });
        }
        if agents.is_empty() {
            bail!("BRIDGE_AGENTS names no agent");
        }

        let catchup_minutes = match value("BRIDGE_CATCHUP_MINUTES") {
            Some(v) => v
                .parse::<u64>()
                .context("BRIDGE_CATCHUP_MINUTES must be a whole number")?,
            None => 15,
        };
        let port = match value("PORT") {
            Some(v) => v.parse::<u16>().context("PORT must be a port number")?,
            None => 8080,
        };

        Ok(Self {
            agents,
            catchup: Duration::from_secs(catchup_minutes * 60),
            port,
        })
    }
}

/// Parses a webhook URL, so a bad one stops the bridge before it claims anything.
fn webhook_url(raw: &str) -> Result<reqwest::Url> {
    let url = reqwest::Url::parse(raw)?;
    anyhow::ensure!(
        matches!(url.scheme(), "http" | "https") && url.host().is_some(),
        "not an http(s) URL with a host"
    );
    Ok(url)
}

/// The NIP-OA tag as Buzz hands it out: a JSON array such as
/// `["auth","<owner pubkey>","<conditions>","<signature>"]`.
fn parse_auth_tag(raw: &str) -> Result<Tag> {
    let parts: Vec<String> = serde_json::from_str(raw)?;
    if parts.first().map(String::as_str) != Some("auth") || parts.len() != 4 {
        bail!("expected [\"auth\", owner, conditions, signature]");
    }
    Ok(Tag::parse(parts)?)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn env(pairs: &[(&str, String)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect();
        move |name| map.get(name).cloned()
    }

    fn agent_vars(slug: &str, keys: &Keys) -> Vec<(String, String)> {
        let up = slug.to_ascii_uppercase();
        vec![
            (
                format!("AGENT_{up}_NSEC"),
                keys.secret_key().to_secret_hex(),
            ),
            (
                format!("AGENT_{up}_AUTH_TAG"),
                format!(r#"["auth","{}","","{}"]"#, "a".repeat(64), "b".repeat(128)),
            ),
            (
                format!("AGENT_{up}_WEBHOOK_URL"),
                "https://hooks.example/run".into(),
            ),
        ]
    }

    #[test]
    fn reads_each_agent_and_falls_back_to_the_shared_relay() {
        let scout = Keys::generate();
        let scribe = Keys::generate();
        let mut vars: Vec<(String, String)> = vec![
            ("BRIDGE_AGENTS".into(), "scout, Scribe".into()),
            ("BUZZ_RELAY_URL".into(), "wss://relay.example".into()),
            (
                "AGENT_SCRIBE_RELAY_URL".into(),
                "wss://other.example".into(),
            ),
            ("AGENT_SCRIBE_WEBHOOK_SECRET".into(), "s3cret".into()),
        ];
        vars.extend(agent_vars("scout", &scout));
        vars.extend(agent_vars("scribe", &scribe));
        let pairs: Vec<(&str, String)> =
            vars.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();

        let config = Config::from_lookup(env(&pairs)).unwrap();

        assert_eq!(config.agents.len(), 2);
        assert_eq!(config.agents[0].slug, "scout");
        assert_eq!(config.agents[0].pubkey(), scout.public_key());
        assert_eq!(config.agents[0].relay_url, "wss://relay.example");
        assert_eq!(config.agents[0].webhook_secret, None);
        assert_eq!(config.agents[1].slug, "scribe");
        assert_eq!(config.agents[1].relay_url, "wss://other.example");
        assert_eq!(config.agents[1].webhook_secret.as_deref(), Some("s3cret"));
        assert_eq!(config.catchup, Duration::from_secs(15 * 60));
        assert_eq!(config.port, 8080);
    }

    #[test]
    fn names_the_missing_variable() {
        let keys = Keys::generate();
        let mut vars: Vec<(String, String)> = vec![("BRIDGE_AGENTS".into(), "scout".into())];
        vars.extend(agent_vars("scout", &keys));
        let pairs: Vec<(&str, String)> =
            vars.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();

        let err = Config::from_lookup(env(&pairs)).err().unwrap().to_string();

        assert!(
            err.contains("AGENT_SCOUT_RELAY_URL or BUZZ_RELAY_URL"),
            "{err}"
        );
    }

    #[test]
    fn accepts_any_http_url_with_a_host_and_nothing_else() {
        assert!(webhook_url("HTTPS://hooks.example/agent").is_ok());
        assert!(webhook_url("http://10.0.0.5:9000/run?token=x").is_ok());
        for bad in [
            "https://",
            "hooks.example/run",
            "ftp://hooks.example",
            "mailto:a@b.c",
        ] {
            assert!(webhook_url(bad).is_err(), "{bad}");
        }
    }
}
