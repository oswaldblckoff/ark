# ARK

**Preserve. Connect. Explore.**

ARK is a lightweight, modular, offline-first knowledge ecosystem built in Rust. It unifies encyclopaedias, books, technical references, vector maps, personal notes, interactive learning, and offline utilities into a single fast, low-resource environment across desktop, mobile, and embedded targets.

---

## Core Design Principles

- **Zero-Copy Archive Virtualization:** Read directly from compressed archives (`.zim`, `.pmtiles`, `.epub`, `.pdf`, `.arkpack`) by byte offset without unpacking gigabytes of files onto disk.
- **Hybrid Search & Knowledge Graph:** Combine per-package full-text indexes (`Tantivy` / `.arkidx`) with a unified concept catalog and provenance-aware cross-source links—distinguishing explicit source links from automatically discovered connections.
- **Everyday & Offline-First:** Use ARK daily as a personal Markdown vault, web clipper, spaced-repetition learning space, and offline engineering toolbox—with zero cloud dependency and seamless offline continuity.
- **Hardware-Adaptive & Portable:** Explicit storage, memory, and battery budgets let ARK scale from multi-terabyte workstations to smartphones and `#![no_std]` micro-packages (`.arkmicro`) for constrained devices.
- **Source-Aware & Safe:** Content packages are strictly passive data and never execute arbitrary code. Every document and relationship retains clear source provenance and licensing metadata.

---

## Repository Structure

```text
ark/
├── apps/
│   └── ark-shell/          # Cross-platform UI shell (Tauri v2 + Svelte 5)
├── assets/                 # Brand assets, icons, and Lottie animations
├── catalogs/               # External JSON mirror feeds imported into SQLite
├── crates/
│   ├── ark-types/          # Stable ark: identifiers, resource models, and errors
│   ├── ark-micro/          # #![no_std] binary specification for .arkmicro targets
│   ├── ark-vfs/            # Zero-copy virtual filesystem and offset readers
│   ├── ark-formats/        # Zero-copy ZIM, EPUB, PDF, Markdown, and HTML sanitizer adapters
│   ├── ark-packages/       # JSON+SQLite mirror registry, resumable downloader, and budget planner
│   ├── ark-search/         # Hybrid Tantivy .arkidx + SQLite WAL catalog and RRF ranking
│   ├── ark-graph/          # Persistent hybrid knowledge graph and auto-discovery
│   ├── ark-maps/           # Zero-copy PMTiles v3 offline vector maps and spatial geo-index
│   ├── ark-vault/          # Personal Markdown vault, backlinks, annotations, and Web Clipper
│   ├── ark-learn/          # FSRS spaced-repetition flashcards and offline courses/quizzes
│   ├── ark-toolbox/        # Offline scientific calculator, unit converter, and CyberChef tools
│   └── ark-core/           # Engine lifecycle, package registry, and resource governor
├── CONTRIBUTING.md
├── CODE_OF_CONDUCT.md
├── SECURITY.md
└── LICENSE
```

---

## Development Setup

### Prerequisites

- **Rust** (`stable`, edition 2024) with `rustfmt` and `clippy`
- **Node.js** (v22+) and `npm`
- Platform WebView dependencies required by **Tauri v2** (WebView2 on Windows, WebKit on macOS, WebKitGTK on Linux)

### Build & Test

```bash
# Run formatting, lints, and workspace unit tests
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# Install frontend dependencies and launch the desktop shell
cd apps/ark-shell
npm install
npm run tauri dev
```

---

## License

Licensed under the [MIT License](./LICENSE). Imported knowledge packages retain their respective publisher licenses and attribution metadata.
