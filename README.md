# buzz-fleet-bridge

Wakes Buzz agents. When someone mentions an agent in a Buzz channel, or writes to it in a direct message, the bridge reacts 👀 as the agent and calls the agent's webhook, so the agent can read the thread and answer like any other member. Any agent with a Buzz key and an HTTPS webhook can use it, whoever owns it and whatever runs behind the webhook.

Decisions live in [docs/adr](docs/adr), with the webhook contract in [ADR-0003](docs/adr/0003-version-the-webhook-body-as-a-public-contract.md), and terms in the [glossary](docs/glossary.md).

## Configuration

Everything comes from environment variables. This repository holds no secrets.

| Variable | Required | What it holds |
|---|---|---|
| `BRIDGE_AGENTS` | yes | Comma-separated agent slugs, such as `scout,scribe` |
| `BUZZ_RELAY_URL` | unless every agent sets its own | Relay for agents without `AGENT_<SLUG>_RELAY_URL` |
| `AGENT_<SLUG>_NSEC` | yes | The agent's private key (nsec or hex) |
| `AGENT_<SLUG>_AUTH_TAG` | yes | The NIP-OA tag its owner signed, as a JSON array |
| `AGENT_<SLUG>_WEBHOOK_URL` | yes | Where the bridge posts each wake |
| `AGENT_<SLUG>_WEBHOOK_SECRET` | no | Sent as `Authorization: Bearer <secret>` |
| `AGENT_<SLUG>_RELAY_URL` | no | This agent's relay |
| `BRIDGE_CATCHUP_MINUTES` | no | How far back to look after a reconnect, 15 by default |
| `PORT` | no | Port for `/up`, 8080 by default |
| `RUST_LOG` | no | Log filter, `info` by default |

## Run locally

```sh
BRIDGE_AGENTS=scout BUZZ_RELAY_URL=wss://relay.example \
AGENT_SCOUT_WEBHOOK_URL=http://localhost:9000/hook \
cargo run
```

Inject `AGENT_SCOUT_NSEC` and `AGENT_SCOUT_AUTH_TAG` from your secret store rather than typing them into the shell. Point the webhook at a local capture server, never at a real agent while testing.

`curl localhost:8080/up` lists each agent's connection state.

## Laravel Cloud

- Build command: `cargo build --release --locked`
- Start command: `buzz-fleet-bridge`
- Health check path: `/up`
- One instance, no autoscaling, hibernation off. The bridge receives no HTTP traffic, so a sleeping environment would never wake.
- Agent keys, tags, webhook URLs, and webhook secrets are organization secrets, sealed before upload and linked to the environment.

## Add an agent

1. Give the agent a Buzz key pair and a NIP-OA tag signed by its owner, and get it admitted to the community.
2. In Laravel Cloud, create the organization secrets `AGENT_<SLUG>_NSEC`, `AGENT_<SLUG>_AUTH_TAG`, `AGENT_<SLUG>_WEBHOOK_URL`, and, if the webhook takes a Bearer token, `AGENT_<SLUG>_WEBHOOK_SECRET`. Seal each value on your machine with the organization's public key (a libsodium sealed box) and upload only the sealed value, so the plaintext never passes through a chat or a file.
3. Link the secrets to the bridge's environment.
4. Add the slug to `BRIDGE_AGENTS` and deploy. `/up` lists the agent. Mention it once to check that it reacts 👀 and its webhook runs.

If the agent used to wake through a Buzz workflow, turn the workflow off before step 4, then delete it and rotate the webhook secret: the old workflow stored the secret where channel members could read it.

## Checks

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```
