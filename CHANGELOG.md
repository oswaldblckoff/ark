# Changelog

All notable released changes to **ARK** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) (`MAJOR.MINOR.PATCH`) for the unified application and all 14 workspace Rust crates, paired with independent integer schema contracts for portable user data (`ark-workspace.json`, SQLite `PRAGMA user_version`, `.arkmicro`, and Porter bundles).

## [Unreleased]

### Added
- Unified lockstep SemVer & independent data-schema contract system (`ark-types::version`, `ark-workspace.json` portable schema guard, SQLite `PRAGMA user_version` validation, compile-time Git SHA & channel telemetry, and `scripts/version.mjs`).
- Unified Vault Markdown Studio (`Edit | Split | Read` live preview, formatting toolbar, `[[WikiLink]]` picker, auto-save, `Ctrl+S`, word count, and clickable backlinks).
- Native OS folder & file browse dialogs (`Browse…`) across Portable Workspace Settings, Library, Offline Maps, and ARK Porter.
- Real offline Text-to-Speech (TTS) article & selection reader, inline cross-archive `Lookup`, and global `Bookmarks & Highlights` tab in Library and Home.
- Interactive Offline Course Player & Quiz Grader in ARK Learn with two built-in starter courses, inline flashcard editing, and keyboard FSRS shortcuts (`Space`, `1`–`4`).
- Offline continental basemap silhouette, `.pmtiles` coverage bounding-box overlays, and click-to-pin placement in Offline Maps.

### Fixed
- Fixed `Ctrl+K` / `Ctrl+P` Command Palette and Console `search` IPC parameter mismatch (`text`) restoring instant global search.
- Fixed ARK Porter search-index checkbox reactivity in the storage budget bar.

## [0.1.0] - 2026-12-29

### Added
- Portable external workspace directory support (`workspace-pointer.json`), nested Vault folders, and Recycle Bin recovery.
- Live streaming package download progress with speed, ETA, SHA-256 verification, automatic mirror failover, and HTTP `206` pause/resume.
- Standalone Offline Maps (`MapsView`) for `.pmtiles` v3 archives and spring-physics Knowledge Graph companion tab in Library.
- Pointer-driven tiling tab reordering, split-edge docking, floating inner windows, and 6 tactile Lottie state animations.

## [0.1.0-alpha.1] - 2026-12-27

### Added
- Initial 14-crate Rust workspace (`ark-types`, `ark-micro`, `ark-vfs`, `ark-formats`, `ark-packages`, `ark-search`, `ark-graph`, `ark-maps`, `ark-vault`, `ark-learn`, `ark-toolbox`, `ark-porter`, `ark-core`, `ark-shell`).
- Zero-copy `.zim`, `.epub`, `.pdf`, `.pmtiles`, and Markdown readers with Tantivy + SQLite WAL hybrid RRF search and `#![no_std]` ESP32 `.arkmicro` compilation.
