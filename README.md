# rage-ext

A single-player host for native RAGE plugins. RDR2 Story Mode is the first target. This repository currently builds an **offline-only** Rust library and project checker. There is no game loader or player install.

Open this folder or [`sledgehammer.toml`](sledgehammer.toml) in Sledgehammer Desktop to set up the Story Mode profile. Choose `RDR2.exe` with the game closed and keep the generated `project.json` in a separate private folder. Opening the manifest reads metadata only. The optional Desktop check requires a trusted bundle with `checkers/rage-ext.exe` installed separately.

## Check an offline Story Mode project

Use a completed Sledgehammer offline run with both profiles below. From the checkout run

```sh
cargo run --locked --bin rage-ext -- check --game "<install folder>" --project "<project folder>" --json
```

The two arguments also accept the corresponding RDR2.exe and project.json files. Omit --json for a readable summary. When launching the binary from elsewhere, pass --framework "<rage-ext checkout>" to locate the profiles. The default is the working directory. Errors go to stderr with a nonzero exit and no success object.

The checker streams only the selected executable (up to 2 GiB), verifies the disk-v1 source digest and indexed executable occurrence, and follows the final report marker to a complete offline run with matching build, revision and profile hashes. Source lists are limited to 128 MiB and report manifests to 64 MiB. Use stable local folders without links. Checks detect ordinary changes during reads but provide no atomic filesystem snapshot or publisher authentication. A match establishes consistency between the disk index, executable build, framework profiles and active report. It cannot certify recording imports, determine the current game mode or establish live game support.

The separate `ledger_self_test` field records a synthetic shared request, one cancellation, final unload, reset, late completion and teardown. It replays a fixed trace and never reads the project, so it says nothing about the project and is not a required check in `sledgehammer.toml`. The simulator replaces the ledger on reset and filters old session events because the underlying ledger retains names on clear and accepts unsolicited status.

No project content is executed. No game process, controls, installation changes or project writes are involved. To roll back, stop using the checker and remove its binary. Backlot retains live ownership.

Backlot owns `engine-packs/rage.json` and `run-directions/rdr2-story.json`. The copies here are LF byte copies under MIT OR Apache-2.0. [`framework-pins.json`](framework-pins.json) records the [Backlot commit](https://github.com/fallenclocks/backlot/tree/ef3e186c755608692b4e7b55be85f77acc821649) they came from, with each file's Git blob and SHA-256. `tests/framework_pins.rs` fails when a copy changes without that record changing too, or when a copy gains a carriage return. To update, copy both files from one Backlot commit and edit the record in the same change.

The checker holds no digests of its own. It reads the digest of each file from the saved project's run record (`inputs_sha256`) and requires the file in the checkout to match it, and to be the RAGE pack and the RDR2 Story Mode directions.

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

The ledger is a **fork** of Backlot's, imported from [Backlot 729b764](https://github.com/fallenclocks/backlot/tree/729b76498cf9a78541a61bf30f6daba5c5fe5486/crates/backlot-bridge/src) under its MIT OR Apache-2.0 terms. The ledger and its unit test come from `streaming.rs` (upstream blob `6b5b6c044404b281155716916dc6dc3f5e3b9f2a`). The status enum comes from `bridge.rs` and the tick alias from `types.rs`. Only import paths and formatting change in the ledger.

It does **not** follow Backlot. Backlot [#97](https://github.com/fallenclocks/backlot/pull/97) changes when a release reaches the backend (only when the last owner releases) and counts unmatched releases. Until that is merged and this copy is deliberately updated or kept apart, this ledger keeps the old release behaviour, and the self-test trace describes it. Do not apply Backlot's ledger fixes here without first recording the choice in this section. Backlot remains the live owner during migration.

## Private Story Mode catalog export

Close the game and launcher before exporting. Use a stable local installation and an existing private output folder outside it and outside every checkout. Keep both paths free of links and parent traversal. On Windows the new file inherits the directory permissions. Keep the export, recordings, and project local and out of version control. The exporter refuses an output path inside the installation or inside any directory tree with a `.git` entry, and the content guard and `.gitignore` back that up (see [`CLEAN_ROOM.md`](CLEAN_ROOM.md)).

```sh
cargo run --locked --bin rage-ext -- observations export --game "<install folder>" --out "<private folder>/observations.json" --json
```

You can also select RDR2.exe. Omit `--json` for a readable count summary. The exporter hashes the executable and reads supported UTF-8 catalogs under `x64/data/errorcodes`. Each localized value produces one `display_text` observation with a language tag and source digest. Translator comments are excluded. These labels establish no gameplay, action, or handler behavior. This offline tool cannot detect whether the game is running or guarantee an atomic snapshot.

The output must be a fresh file. Missing coverage in some languages is allowed. No supported files, malformed or duplicate entries within a file, detected input changes, or exceeded limits fail the export. Limits are 2 GiB for the executable, 16 MiB per catalog and for the JSON, 4,096 bytes per field and 65,536 combined sources and records.

In Sledgehammer, create a new private **Custom** project. Choose **Full folder** for the same installation and select both framework files, `engine-packs/rage.json` and `run-directions/rdr2-story.json`. Under **Advanced**, select the export for observations and optionally attach matching recordings. Run the import. After a patch, export again to a fresh file and repeat with a new private project.

### Include static references from a previous import

Start with a completed Sledgehammer Disk + recordings report for the same build and framework profiles. Supply the previous private project and the original offline recordings folder. Choose a fresh file outside all input folders. The framework defaults to the current directory.

```sh
cargo run --locked --bin rage-ext -- observations export --game "<install folder>" --project "<previous project>" --recordings "<original recordings>" --framework "<rage-ext checkout>" --out "<private folder>/combined.json" --json
```

By default this adds static references to the catalog observations. Append `--calls-only` to omit catalogs and allow **EXE only** re-import. For combined results use **Full folder**. In either case use a new private Custom project with the same two framework files and select the new observations under Advanced. Keep the previous project and originals intact. Repeat the initial import and export after a build change.

The converter checks the pinned import summary and sessions list, hashes the named original trace and harvest files, and retains distinct static call pairs whose two locations appear in the report investigation. It ignores the merged project harvest. A reference indicates no observed invocation, routing, binding, or write. Counts cover distinct endpoints, links and verified paired harvests. Missing links or mismatched pairs fail the conversion. Limits include 65,536 investigation locations, 4,096 pairs of files, 2 GiB per trace, 128 MiB per harvest and 4 GiB of originals per verification pass. The 16 MiB output limit also applies after expanding document aliases.
