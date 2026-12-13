# ADR-0001: Run the bridge as a plain Rust service on the Buzz crates

Date: 2026-12-13
Status: Accepted

## Context

The bridge holds one signed-in WebSocket connection per agent to a Buzz relay, around the clock, and speaks Buzz's dialect of Nostr: NIP-42 sign-in with a NIP-OA owner tag, Buzz's event kinds, membership notices, NIP-10 threads, and its live mentions mode. Buzz is at version 0.3 and changes fast. `block/buzz` ships Apache-2.0 crates for exactly this: `buzz-ws-client` (connection, sign-in, publishing with the relay's answer), `buzz-sdk` (event builders), and `buzz-core` (kinds and parsers, with no database, Redis, or web server in its dependencies). The relay itself runs on Laravel Cloud.

## Decision

Write the bridge as a plain Rust program on Tokio, `reqwest`, `axum`, and `tracing`, using the Buzz crates as Git dependencies pinned to the `block/buzz` commit the relay runs. Deploy it to Laravel Cloud as its own application: `cargo build --release --locked`, start `buzz-fleet-bridge`, health check `/up`, one instance, no autoscaling, hibernation off.

## Consequences

- The protocol comes from the same crates the relay's own tests use. Upgrading the relay is a deliberate upgrade of the pin, never a silent drift.
- `/up` answers `200` while the process runs, whatever the relay's state, so a relay outage does not make Laravel Cloud restart the bridge in a loop. Its body lists each agent's connection state.
- Laravel Cloud wakes a hibernating environment only for incoming HTTP requests, and the bridge gets none, so hibernation stays off. Every process runs on every instance, so one instance; a second would be harmless (ADR-0002) but useless.
- The bridge handles `SIGTERM`, which Laravel Cloud sends on every deploy, and drains webhook calls under way within the shutdown timeout.

## Alternatives considered

- **Laravel (PHP).** The Buzz protocol would be written again on small PHP Nostr libraries that know NIP-42 but not NIP-OA or Buzz's kinds, and none of the PHP WebSocket clients reconnects on its own. Every Buzz protocol change would be ported by hand.
- **Laravel for Rust.** Reuses the Buzz crates like plain Rust, and adds configuration, logging, `SIGTERM` handling, and HTTP test fakes. It is in beta: `laravel-rust` went from 0.1.0 to 0.3.0 between 2026-11-29 and 2026-12-08, and one application's upgrade across those releases changed 44 files. The bridge has no database, pages, or users, so it would trade frequent breaking upgrades for about 100 lines. When a registration endpoint needs a database (ADR-0005), choose again; both run on Tokio, so the protocol code moves unchanged.
