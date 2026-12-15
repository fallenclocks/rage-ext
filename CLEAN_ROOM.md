# Clean-room rules

rage-ext is built without any game's own code or files, as [Sledgehammer's policy](https://github.com/fallenclocks/sledgehammer/blob/main/CLEAN_ROOM.md) requires. This repository is private today and may be published later, so it follows the public rules now. A private repository on GitHub is still an upload.

## Never commit, upload or attach

To the repository, pull requests, issues, CI artifacts, CI logs or caches:

- Game executables, DLLs, archives, memory dumps, or any part of them.
- Game assets or data, packed or extracted, including localized text read from game files.
- Exports made by `rage-ext observations export`. They contain game text. They stay on the developer's PC, in a folder outside every checkout.
- Saved Sledgehammer projects, recordings, reports and pictures of the game.
- Keys, licence data, decompiled or disassembled code.

## Allowed

Addresses, hashes of game files, our own names and notes, small hand-written fixtures, and format descriptions in our own words.

## How the repository enforces it

- `scripts/content-guard.sh` runs in CI and fails on binary or game-format files, pictures, executable headers, files over 1 MiB, export or private folders, and any JSON whose schema marks it as a per-build artifact (its list lives in the script) outside `tests/fixtures/`. Run it before pushing.
- `.gitignore` excludes exports, recordings, projects and executables.
- `rage-ext observations export` refuses an output path inside the game installation or inside any directory tree that holds a `.git` entry.
- Real-game runs happen only on a maintainer's PC with a legally owned copy. Hosted CI never sees a game.
