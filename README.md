# rage-ext

A single-player host for native RAGE plugins. RDR2 Story Mode is the first target. This repository currently builds an **offline-only** Rust library. There is no game loader or player install.

## First extraction

The streaming ledger tracks asset references across plugins. A model and animation dictionary with the same hash have different lifetimes. The host requests an asset for the first holder and releases it after the last holder leaves. This map-backed implementation belongs on the control path, outside real-time callbacks.

Run `cargo test --locked` and `cargo clippy --locked --all-targets -- -D warnings` on stable Rust. Tests cover shared requests, separate asset domains, observed readiness and repeated release after teardown.

## Boundaries and next changes

- [Sledgehammer](https://github.com/fallenclocks/sledgehammer) owns generic Windows runtime plumbing. Adopt tested releases behind explicit parity checks.
- This host owns game service lifetime, session and entity identity, single-player checks, frame scheduling, cross-plugin leases, world observations and capability negotiation. Refuse all game writes on unknown or unsafe sessions.
- [Backlot](https://github.com/fallenclocks/backlot) owns animation policy, rig calibration, contact, authored content, Studio and the game-specific animation adapter. The host must compile independently of Backlot.
- Fable uses its own host. Future game integrations must prove capabilities separately.

Next, replay a shared request, cancellation and teardown trace through both ledgers. Define session reset behavior for cached names, late readiness notifications and release with zero holders. Then prove a versioned host service against a dummy plugin before moving any live ownership. Keep the original path functional until RDR2 can reproduce the baseline through this host. Never require downstream public builds to access a private repository.

## Provenance

Imported from [Backlot 729b764](https://github.com/fallenclocks/backlot/tree/729b76498cf9a78541a61bf30f6daba5c5fe5486/crates/backlot-bridge/src) under its MIT OR Apache-2.0 terms. The ledger and its unit test come from `streaming.rs` (upstream blob `6b5b6c044404b281155716916dc6dc3f5e3b9f2a`). The status enum comes from `bridge.rs` and the tick alias from `types.rs`. Only import paths and formatting change in the ledger. Backlot remains the live owner during migration. Track discrepancies before accepting independent behavior changes.
