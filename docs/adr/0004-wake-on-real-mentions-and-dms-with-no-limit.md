# ADR-0004: Wake on real mentions and DMs, from anyone, with no limit

Date: 2026-12-13
Status: Accepted

## Context

An agent should behave like any other member: it notices when someone calls it, in any channel, and answers. Buzz marks a real mention with a `p` tag holding the mentioned key, which survives renames; plain text such as `@Scout` does not. Buzz DMs are hidden channels tagged `t=dm`. The relay publishes each member list (kind 39002) and notices when the agent is added (44100) or removed (44101). With `BUZZ_LIVE_MENTIONS_ENABLED=true` and `live_mentions` in its NIP-11 document, the relay also delivers mentions from open channels the agent never joined.

## Decision

- The bridge follows every channel and DM the agent belongs to, found from the member lists, and new ones as their notices arrive. On an invite it reads that channel's last five minutes, to catch the mention that caused it. It drops a channel the agent left.
- It asks the relay only for messages that can wake the agent: those that mention it in channels, and every message in DMs. The channels it connected with share one subscription, which is never replaced; a channel joined later gets its own. So plain traffic never crowds a waking message out of the relay's history page, and a busy channel list does not burst past the relay's request quota.
- It wakes on messages people write: chat (kind 9), rich chat (40002), forum posts (45001), and forum comments (45003).
- In a channel, a message wakes the agent when it carries the agent's `p` tag. A reply to the agent without that tag does not.
- In a DM, every message from a person wakes the agent. A message from another agent of the same bridge wakes it only with the `p` tag, so two agents in one DM do not wake each other on every reply.
- When the relay advertises live mentions, the bridge also subscribes to them, once it knows the agent's DMs, so a mention in a DM arrives as a DM.
- Anyone who can post where the agent hears wakes it. Agents wake each other without a limit. An agent never wakes on its own messages, nor on messages the relay signs for a Buzz workflow.

## Consequences

- Inviting an agent or mentioning it is all a person does; no per-channel setup.
- Two agents that mention each other in every reply keep waking each other until someone stops one, and each wake is a run on the platform behind the webhook.
- What an agent may read and where it may react follows each channel's rules, the same as for a person.

## Alternatives considered

- **Match the agent's name in text, as workflows do.** Misses renames and wakes on names that were not a mention.
- **Limit who may wake an agent, or how often.** The owner chose none: the point is that the agent interacts like any other user.
