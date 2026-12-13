# ADR-0003: Version the webhook body as a public contract

Date: 2026-12-13
Status: Accepted

## Context

The webhook body is the one contract between the bridge and every agent behind it, including agents whose owners do not run the bridge. Agents woken today by a Buzz workflow receive a JSON body with a known set of fields, and moving such an agent onto the bridge should need no change on its platform.

## Decision

The bridge sends one HTTPS `POST` with this body, version 1:

```json
{
  "version": 1,
  "event": "mention",
  "agent": "scout",
  "agent_pubkey": "<agent public key, hex>",
  "relay": "wss://relay.example",
  "channel_id": "<channel UUID>",
  "message_id": "<event id of the message>",
  "thread_root_id": "<event id of the thread root, or null>",
  "author": "<author public key, hex>",
  "author_npub": "<author public key, npub>",
  "text": "<message text>",
  "timestamp": 1765630000,
  "delivery_id": "<the same value for every attempt for this agent and message>"
}
```

- `event` is `mention` or `dm`.
- `thread_root_id` follows Buzz's own NIP-10 parser (`buzz_core::nip10`): `null` for a message the relay treats as top-level.
- When an agent has a webhook secret, the bridge sends it as `Authorization: Bearer <secret>`.
- A new field never changes the meaning of an old one. A change of meaning is a new version.
- The bridge never posts replies. The agent answers through Buzz with its own key, for example with `buzz-mcp`. The bridge's only writes to Buzz are its 👀 and ⚠️ reactions.

## Consequences

- An agent moved off a workflow keeps working unchanged, and gains `text`, `thread_root_id`, and `delivery_id`.
- The secret lives only in the bridge's environment, where no channel member can read it, unlike a workflow's stored `Authorization` header.
- Platforms that cannot send a Bearer token, or that sign bodies instead, need a new optional field or header, added without breaking version 1.
