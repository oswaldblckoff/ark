# Changelog

All notable released changes to **ARK** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) (`MAJOR.MINOR.PATCH`) for the unified application and all 14 workspace Rust crates, paired with independent integer schema contracts for portable user data (`ark-workspace.json`, SQLite `PRAGMA user_version`, `.arkmicro`, and Porter bundles).

## [Unreleased]

## [0.4.0] - 2026-12-31

### Added & Changed
- **Organic Toolbox Windowing & Pinned Floating Windows (`ToolboxView`, `workspace.svelte.ts`, `FloatingWindowLayer`)**:
  - Toolbox Hub now acts as a clean launchpad (with search, categories, and live `Playing` / timer badges) opening each mini-app as its own dedicated tab instead of a nested switcher bar.
  - Floating mini-windows launch with tailored compact sizes per app, omit redundant inner headers, deduplicate existing floating instances, and add a **Pin across all workspaces** toggle so mini-apps stay visible when switching desktops.
- **Offline Audio & Music Player (`ark-toolbox::media`, `ark-core`, `AudioPlayerApp`, `ark://media/`)**:
  - Core UI-agnostic `AudioLibraryManager` lives inside `crates/ark-toolbox/src/media.rs` and is orchestrated by `ArkEngine` (`crates/ark-core`), keeping `src-tauri` strictly a thin IPC + streaming host layer.
  - Includes a zero-dependency native metadata parser for **FLAC VorbisComment** and **MP3 ID3v2.3/v2.4** (`TIT2`, `TPE1`, `TALB`, UTF-8/UTF-16/Latin-1), folder cover art auto-detection, safe import into portable `<ARK-DATA>/media/` (included in workspace migration), and bounded HTTP `206 Partial Content` byte-range streaming (`ark://media/<id>`).
  - Supports `.flac`, `.mp3`, `.ogg`, `.opus`, `.wav`, `.m4a`, `.aac`, and `.webm` from external folders or the internal library, shuffle/repeat, audiobook speed (`0.75×–2×`) with resume positions, OS hardware media-key (`MediaSession`) integration, 3 built-in pure-CSS skins (`Minimal`, `Vinyl`, `TUI`), touch-friendly mobile controls, and persistent background playback with a live `Waybar` mini-controller.
- **Global Focus Timer & Stopwatch (`FocusTimerApp`, `timer.svelte.ts`)**:
  - Background Pomodoro / custom countdown timer and stopwatch with laps, optional gentle WebAudio completion chime, and live `Waybar` countdown pill.
- **Command Palette**: added `:player` and `:timer` quick commands.

## [0.3.2] - 2026-12-31

### Added & Changed
- **Compact `.arkidx` Schema v2 (`ark-search`)**: stopped storing duplicate full article bodies inside Tantivy `.store` files (`body` is now indexed-only with full positions for phrase/BM25/fuzzy search; a compact 240-char `preview` powers highlighted snippets), cutting search index disk usage by ~3×–4× and reducing indexing write volume.
- **Automatic Obsolete v1 Index Cleanup (`ark-search`)**: `SearchCoordinator` automatically removes incompatible v1 `.arkidx` directories on startup and before re-indexing so existing bloated indexes migrate cleanly to compact v2.
- **Storage Breakdown & Maintenance UI (`ark-packages`, `ark-core`, `ark-shell`, `SettingsView`)**: added live per-folder usage (`packages`, `indexes`, `staging`, `vault/catalogs`), cloud-sync folder detection warning (OneDrive/Dropbox/iCloud/Google Drive), 1-click **`Clean Staging`** button to purge leftover `.part` downloads, and **`Rebuild Compact Indexes`** button.

## [0.3.1] - 2026-12-31

### Changed & Fixed
- **High-Throughput Background Indexing (`ark-search`, `ark-formats`, `ark-core`, `ark-shell`)**: replaced per-batch `IndexWriter` recreation + micro-commits with a single long-lived reusable writer session flushing every `1,500` docs (or immediately on completion, pause, workspace switch, and quit), skipped redundant `delete_term` tombstones during append-only indexing, increased batch sizes (`400` Balanced / `1,000` Performance), and replaced fixed `2.6s` polling with an adaptive chained scheduler.
- **Fast HTML Text Extraction for Indexing (`ark-formats`)**: added single-pass `extract_indexable_text_and_headings` skipping `<script>`, `<style>`, `<noscript>`, and `<svg>` subtrees without full sanitizer attribute parsing or link rewriting during batch indexing (full sanitization remains active when reading articles).
- **1-Click Background Indexing Pause / Resume (`Waybar`, `App.svelte`)**: added `flush_background_indexing` command and a `Pause` / `Resume` control inside the Resource Governor popover showing active indexed document count and percentage.
- **Dark-Theme MediaWiki Callout Readability (`ReaderView`)**: added `html[data-scheme="dark"]` normalization so inline-styled light wiki callout boxes (`Tip`, `Note`, `Warning`, infoboxes) render with crisp contrast while preserving links and highlights.

## [0.3.0] - 2026-12-31

### Added
- **Lock-Free Positioned VFS I/O (`ark-vfs`)**: replaced `Mutex<File>` + `seek` with zero-`unsafe` OS-native positioned reads (`FileExt::seek_read` on Windows, `pread`/`FileExt::read_at` on Unix) so article assets, ZIM indexes, and map tiles stream concurrently without contention.
- **RAM-Budgeted ZIM Cluster LRU Cache (`ark-formats`)**: added an in-memory decompressed LZMA2/Zstd cluster cache (`ClusterLruCache`) automatically scaled to the active power mode (`16 MiB` Eco / `64 MiB` Balanced / `256 MiB` Performance) with live budget eviction.
- **Cluster-Sequential ZIM Batch Indexing (`ark-formats`, `ark-search`, `ark-core`)**: `read_searchable_batch` sorts entries by `(cluster_num, blob_num)` so each solid compressed cluster decompresses once per batch instead of per article, and split background indexing (`next_background_index_job` / `commit_background_index_batch`) decodes batches completely outside engine locks.
- **Parallel Multi-Package Search & Query Operators (`ark-search`, `ark-core`)**: added scoped multi-threaded fan-out across mounted indexes and `O(log N)` ZIM title lookups, structured offline query operators (`"exact phrase"`, `-"excluded phrase"`, `-exclude`, `pkg:<slug>`, `in:<slug>`, `lang:<code>`, `#tag`), and upgraded Hybrid fuzzy typo tolerance (edit distance 2 on 7+ char titles, stemmed + lowercase matching, boosted ranking).
- **Fine-Grained `Arc<RwLock<ArkEngine>>` & Off-Thread Async Hot Commands (`ark-shell`)**: upgraded the Tauri host shell from a single global `Mutex<ArkEngine>` to concurrent `RwLock` read access with `spawn_blocking` off-UI-thread execution for background indexing, global search, document opening, and vector map viewport decoding.

## [0.2.1] - 2026-12-30

### Added
- **Random Article Discovery** (`pick_random_article`, `pick_random_article_cmd`): instant `O(1)` random sampling across mounted `.zim`, `.epub`, `.pdf`, and Markdown archives with buttons on Home Bridge and Library, `:random` in `Ctrl+K`, and `random` in Console.
- **Recent Documents & Recent Searches** in `Ctrl+K` Command Palette (persisted locally): opening the empty palette immediately surfaces recently opened articles/notes, recent search queries, and quick actions with unified keyboard navigation.
- **Clean Print / Save-to-PDF** (`@media print` stylesheet) and 1-click Print buttons in Reader and Vault Studio.
- **Reader Comfort**: estimated reading time (`~N min`), active scrolled heading breadcrumb in the toolbar, and floating `↑ Top` quick-return button on long articles.
- **Bilingual Settings Quick Search** matching English & Russian keywords (e.g., `tray/трей`, `font/шрифт`, `theme/тема`, `hotkeys/хоткеи`, `folder/папка`) to jump directly to any section.
- **Syntax-Highlighted Interactive Console**: real-time escaped token highlighting inside both the live prompt and scrollback (`verb`, `enum`, `package`, `number`, `string`, `error`), TUI header bar with `Copy Log` & `Clear (Ctrl+L)`, persistent command history, clickable `search` / `ls notes` result chips, and new commands (`random`, `capture`, `layout`, `tray`, `print`).

## [0.2.0] - 2026-12-30

### Added
- Zero-index `O(log N)` OpenZIM binary title/redirect search (`ZimPackageReader::search_titles_fast`) fused directly into `ArkEngine::search` with live lead-paragraph previews, making multi-million-article `.zim` archives searchable at `0 ms` before full-text indexing completes.
- Gentle non-blocking background Tantivy full-text indexer (`step_background_indexing`, auto-pausing in `Eco` mode) and automatic startup remounting of persisted `indexes/*.arkidx` full-text indexes.
- Pure Rust zero-dependency Mapbox Vector Tile (MVT v2.1 Protobuf) geometry decoder (`ark-maps::mvt`) rendering street grids, highways, rivers, parks, building footprints, and collision-checked city labels from `.pmtiles` archives in Offline Maps.
- Markdown `#tag` and YAML frontmatter `tags:` parser (`extract_markdown_tags`), automatic `#tag` topic hub clustering in the Knowledge Graph, and 1-click `#tag` filter chips in Personal Vault.
- Automatic reading progress persistence (`reading_progress` table), **Continue Reading** shelf on the Home Bridge, and live inline yellow highlighter markers rendered directly inside Reader article bodies.
- Global **Quick Capture** modal (`Alt+Q`, System Tray, Context Menu, `:capture`) appending timestamped thoughts to today's Daily Log (`notes/daily/YYYY-MM-DD.md`) or standalone Inbox notes, plus 1-click `+ Card` vocabulary flashcard creation inside Reader Inline Lookup.
- Dynamic `import()` view code-splitting in `ViewRenderer.svelte`, cutting initial cold-start frontend JS bundle size by over 70%.

## [0.1.5] - 2026-12-30

### Added
- True mobile & narrow-viewport (`< 760px`) adaptive UX: single-pane auto-collapse, thumb-friendly bottom navigation bar with slide-up `More` modules sheet, compact mobile top bar, and slide-over overlay drawers across Library, Vault, Offline Maps, Reader, and Settings.
- Custom native-feel ARK Context Menu (`ContextMenu.svelte`) for desktop right-click and mobile/touch long-press (`460 ms`) across editable inputs, Markdown notes, selected text quotes, tabs, documents, and links.
- Native OS System Tray integration using the dedicated `assets/logo/tray-icon.png` silhouette with quick search, new note, power mode switching, and `Minimize to System Tray on Close`.
- Interactive Global Keyboard Shortcuts recorder (9 customizable bindings with conflict detection), Form Factor selector (`Auto`, `Desktop`, `Mobile`), and Tray/Context Menu controls in Settings.
- Knowledge Graph visual declutter controls (`Smart Titles` anti-overlap culling, `Dots Only` constellation view, `All Titles`, duplicate 1-link topic tag collapsing, node size, cluster spacing, and up to 500 visible nodes).
- Expanded seed mirror catalog (`default-mirrors.json` generation 5) to 26 verified packages, OS-safe user data directories, and manual two-channel updater (`Check for Major Updates` & `Update Mirrors`).
- Unified lockstep SemVer & independent data-schema contract system (`ark-types::version`, `ark-workspace.json` portable schema guard, SQLite `PRAGMA user_version` validation, compile-time Git SHA & channel telemetry, and `scripts/version.mjs`).
- Unified Vault Markdown Studio (`Edit | Split | Read` live preview, formatting toolbar, `[[WikiLink]]` picker, auto-save, `Ctrl+S`, word count, and clickable backlinks).
- Native OS folder & file browse dialogs (`Browse…`) across Portable Workspace Settings, Library, Offline Maps, and ARK Porter.
- Real offline Text-to-Speech (TTS) article & selection reader, inline cross-archive `Lookup`, and global `Bookmarks & Highlights` tab in Library and Home.
- Interactive Offline Course Player & Quiz Grader in ARK Learn with two built-in starter courses, inline flashcard editing, and keyboard FSRS shortcuts (`Space`, `1`–`4`).
- Offline continental basemap silhouette, `.pmtiles` coverage bounding-box overlays, and click-to-pin placement in Offline Maps.

### Fixed
- Persisted `Eco` (Battery), `Balanced`, `Performance`, and `Custom` power modes in portable `config/resource-budget.json` across restarts and workspace switches.
- Fixed Knowledge Graph search input auto-populating a single hub title and blocking Full Graph overview across all installed documents, and auto-enriched mounted archives on boot.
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
