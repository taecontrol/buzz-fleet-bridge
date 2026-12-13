# Buzz fleet bridge

The bridge wakes Buzz agents. When someone mentions an agent in a channel or writes to it in a DM, the bridge calls that agent's webhook within seconds, at any hour, and the agent answers through Buzz under its own identity, like any other member. It serves any owner's agents on any platform that accepts an HTTPS webhook, not only the operator's own bots. It needs no change to Buzz, so a relay running a fork of `block/buzz` keeps merging from upstream.

The repository may become public. Anyone should be able to run their own bridge. Keep every installation-specific value (relay URLs, agent slugs, keys, webhook URLs, channel ids) in configuration, never in code, tests, docs, or commit messages.

## How to decide

- Start from the simplest thing that works, and be ambitious about where it goes. Add no pieces, caps, or security rules that the agreed behavior does not need. An agent is a member like any other: anyone who can post in a channel can wake it, and agents wake each other without a limit.
- The relay is the source of truth. The bridge keeps no database: the agent's 👀 reaction is the claim on a message (ADR-0002). Recover from failures by reconnecting and re-reading the relay, not by keeping local state.
- Take the Buzz protocol from the Buzz crates (`buzz-ws-client`, `buzz-sdk`, `buzz-core`), pinned to the commit the relay runs. Reuse their parsers and builders instead of writing a second copy that can drift from the relay (ADR-0001).
- The webhook body is a public contract with agents the operator does not control. Never change the meaning of a field of a published version; add fields or a new version instead (ADR-0003).

## Obligations on every change

- Secret values never enter a log line, an error message, the repository, or a model's context. Secrets are agent keys, NIP-OA tags, webhook secrets, and webhook URLs, which may carry a credential. Inject them from the operator's secret store at run time.
- No personal data or private names in the repository: no real people, bots, domains, organizations, channel ids, or keys. Use placeholders such as `scout`, `scribe`, and `wss://relay.example`.
- At most one wake per agent and message, never two. Retry a webhook call only when the webhook surely did not act on it. A lost wake is the accepted price; a double wake is a bug (ADR-0002).
- The only documentation is ADRs in `docs/adr/`, the glossary in `docs/glossary.md`, and a short README that says what the bridge is and how to run and configure it. Record a consequential decision in an ADR, update the glossary when you name a domain concept, and leave everything the code already says to the code.

## Development phase

The bridge has no users besides the owner. Write no backward compatibility or migration paths, except for the webhook contract above.

Work in small pull requests that merge fast. Issues live in this repository's GitHub tracker.

## Proof

Unit tests are not proof. Run the bridge as a real deployment would: signed in to a real Buzz relay with test agent keys, calling a local webhook capture server, and drive every case you defined with real messages. Put the decisive log lines or captured calls for each case in the pull request description. Never point a test at a real agent's webhook.

## Merging

The most sensitive thing a pull request touches sets its tier. When in doubt, take the higher tier.

1. Merge yourself once checks are green: tests, the glossary and README, refactors with no behavior change, tooling and CI that add or tighten checks, minor and patch dependency updates.
2. Merge after the owner approves the proof: new or changed wake behavior, a new field in the webhook body, new dependencies and major updates, a new Buzz commit pin.
3. Wait for the owner to approve the change itself: secret and key handling, a new webhook contract version or a changed field, deployment configuration and deploys, loosening, skipping, or removing a check, new or changed ADRs.

## Language

Write everything in this repository in English: code, docs, issues, and pull requests. Talk to the owner in Spanish.
