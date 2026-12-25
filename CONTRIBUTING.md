# Contributing to ARK

Thank you for your interest in contributing to **ARK**. To keep the codebase reliable, fast, and maintainable across platforms, please follow the workflow and engineering guidelines below.

---

## Git Branching & Merge Policy

1. **Base branch:** All development branches (`feature/*`, `fix/*`, `docs/*`, `refactor/*`) **must** be created from `develop`. Never commit directly to `main` or `develop`.
2. **Merge commits required (`--no-ff`):**
   - Feature and fix branches are merged into `develop` using an explicit merge commit (`git merge --no-ff <branch>`).
   - Verified releases flow from `develop` into `main` using an explicit merge commit (`git merge --no-ff develop`).
3. **Language:** All source code, comments, commit messages, pull requests, and repository documentation must be written in clear English.
4. **Repository hygiene:** Never commit datasets (`.zim`, `.pmtiles`, `.arkpack`), generated indexes, secrets, or local personal scratch/planning notes.

---

## Code Quality Checklist

Before opening a pull request or merging into `develop`, verify that all checks pass cleanly:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

If your changes touch `ark-micro`, ensure `#![no_std]` compatibility remains intact without pulling operating-system dependencies.

---

## Architectural Invariants

- **Never unpack whole archives eagerly:** Readers and adapters must operate via bounded, streaming, or offset-based reads (`ark-vfs`).
- **Keep `ark-core` UI-agnostic:** User interfaces talk to `ark-core` through clean APIs and custom zero-copy protocols; core crates must never depend on UI frameworks.
- **Preserve provenance:** Automatically inferred links or enrichments must always carry explicit origin metadata and never overwrite original source assertions.
- **Content is passive:** Data packages and document renderers must never execute untrusted scripts or binaries.
