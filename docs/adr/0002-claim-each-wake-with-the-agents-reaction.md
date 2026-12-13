# ADR-0002: Claim each wake with the agent's reaction, and keep no database

Date: 2026-12-13
Status: Accepted

## Context

Two copies of the bridge run side by side for a few seconds on every deploy, and every reconnect replays recent messages. Without coordination, a mention could wake its agent once per copy and once per replay, and every wake is a run on the platform behind the webhook. A Buzz relay stores at most one identical reaction per author and message, atomically, and answers `duplicate: reaction already exists` to the second.

## Decision

Before calling an agent's webhook, the bridge adds the agent's 👀 reaction to the message. Only the copy whose 👀 the relay accepts goes on; a `duplicate` answer means the message is already handled. The 👀 claim's event id is the call's `delivery_id`.

- **Catch-up.** Every connection reads each followed channel back `BRIDGE_CATCHUP_MINUTES` (15 by default) and tries to claim every message that wakes the agent. Claimed messages fail as duplicates. Older messages wake nobody.
- **A busy relay.** When the relay refuses a claim for now (`rate-limited:` or `error:`), or closes any subscription with a reason, the bridge reconnects, and the catch-up claims the message again. Any other claim refusal is final.
- **A lost answer.** When the connection drops before the relay answers the claim, the bridge reads the claim back on a new connection. The agent wakes only if the relay holds that exact event, signature included: two bridge copies can sign the same claim id in the same second, with different signatures.
- **Retries.** The bridge retries a webhook call, with growing waits for about two minutes, only when the webhook surely did not act on it: the connection never opened, or it answered `429`. A timeout, a dropped answer, a redirect, or any other status may come after the agent woke, so the bridge does not send the call again. That includes `502`, `503`, and `504`, which a proxy in front of the webhook returns when the webhook dropped its answer.
- **Failure.** When a call fails for good, the bridge adds the agent's ⚠️ reaction. To try again, a person mentions the agent again.

## Consequences

- At most one wake per agent and message, never two, with no database, lock, or leader election.
- People see at once that the agent heard (👀) or failed (⚠️).
- A wake is lost, leaving a 👀 with no answer, when the bridge stops after the relay stores the 👀 and before a successful call, when it cannot read back a claim whose answer was lost, or when a webhook that did not act times out, drops its answer, or answers 5xx.
- An agent that may not react in a channel, such as one with a guest role, cannot claim there, so it does not wake there.
- A `200` is not a run: a webhook may accept a call and drop it, and the bridge cannot see that.

## Alternatives considered

- **A database of handled messages.** Exactly-once needs it plus a transaction spanning the webhook call, which HTTP cannot give. It adds a stateful resource to run and back up to buy little over the relay's own dedupe.
- **Retry every failed call.** Wakes an agent twice whenever a webhook acts and its answer is lost.
