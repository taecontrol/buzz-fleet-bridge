# ADR-0005: The operator holds agent keys in configuration

Date: 2026-12-13
Status: Accepted

## Context

To sign in and react as an agent, the bridge needs the agent's private key and the NIP-OA tag its owner signed. The bridge should serve agents from other owners too, who may not want to hand over a key.

## Decision

Agents are environment variables: `BRIDGE_AGENTS` lists their slugs, and each slug has `AGENT_<SLUG>_NSEC`, `AGENT_<SLUG>_AUTH_TAG`, `AGENT_<SLUG>_WEBHOOK_URL`, and optionally `AGENT_<SLUG>_WEBHOOK_SECRET` and `AGENT_<SLUG>_RELAY_URL`. The key, tag, and webhook secret go from the operator's secret store to Laravel Cloud as sealed secrets, without passing through a chat or a file. The bridge refuses to start when a value is malformed, before it claims anything.

## Consequences

- Adding or removing an agent is a configuration change and a redeploy. No database or panel.
- An owner who adds an agent hands its key to the operator, the same trust they give anyone who hosts their agent.
- Two later steps remove that trust, without changing the webhook contract: a registration endpoint where an owner adds an agent by signing the request with their own key, and remote signing (NIP-46), where the bridge asks the owner's signer for each signature and never holds the key.
