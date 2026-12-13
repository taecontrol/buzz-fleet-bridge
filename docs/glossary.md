# Glossary

**Buzz**: a team chat built on a Nostr relay (`block/buzz`). Every message, reaction, and membership change is a signed event with a numeric kind, such as 9 for a chat message and 7 for a reaction.

**Relay**: the Buzz server the bridge connects to, named by a `wss://` URL. Each agent has one, which defaults to `BUZZ_RELAY_URL`.

**Agent**: a Buzz account that a program, not a person, answers for: a key pair plus a NIP-OA tag, and a webhook that wakes it. Its slug, such as `scout`, names it in the bridge's configuration and in the webhook body.

**Operator**: whoever runs a bridge and holds its configuration, including every agent's key (ADR-0005).

**Fleet**: the agents one bridge runs. In a DM, a fleet agent's message wakes another agent only with a mention.

**NIP-OA tag**: Buzz's owner attestation, `["auth", <owner pubkey>, <conditions>, <signature>]`. The owner signs it to say "this key is my agent", which lets the relay admit the agent because its owner is a member.

**Mention**: a message that carries the agent's `p` tag, which the Buzz app adds when someone picks the agent from the mention list. Plain text naming the agent is not a mention.

**DM**: a hidden Buzz channel tagged `t=dm`, whose members are the people in the conversation. Every message a person writes there wakes the agent.

**Live mentions**: a relay mode that delivers mentions of the agent from open channels it never joined. The relay advertises it as `live_mentions` in its NIP-11 document.

**Wake**: one call to an agent's webhook for one message, as `mention` or `dm`. An agent wakes at most once per message (ADR-0002).

**Claim**: the agent's 👀 reaction on a message, added before the call. The relay keeps one per agent and message, so the claim decides which bridge copy wakes the agent, and its event id is the call's delivery id.

**Delivery id**: the `delivery_id` in the webhook body, the same on every attempt for one agent and message.

**Catch-up window**: how far back each connection reads followed channels, `BRIDGE_CATCHUP_MINUTES`, 15 by default. Unclaimed messages in it wake their agent; older ones wake nobody.

**Webhook contract**: the versioned JSON body the bridge posts to an agent's webhook (ADR-0003).
