# Security Policy

## Security Philosophy

ARK processes archives, documents, and metadata acquired from public mirrors, removable media, and third-party publishers. All external packages and web-clipped documents are treated as **untrusted passive data**.

Core security boundaries enforced by ARK:

1. **No Code Execution in Content Packages:** Knowledge packages (`.zim`, `.arkpack`, `.epub`, `.pdf`, `.pmtiles`, and clipped pages) never execute scripts or native code.
2. **Safe Archive Access:** `ark-vfs` and format adapters enforce strict bounds checking, path normalization, decompression limits, and memory budgets to mitigate zip/decompression bombs and path traversal.
3. **Integrity & Provenance Separation:** Cryptographic digest verification (SHA-256 / BLAKE3), publisher signature verification, and factual source provenance are tracked and displayed as distinct states—never collapsed into a single "trusted truth" badge.
4. **Local-First Privacy:** Core reading, indexing, and search execute locally with zero telemetry and zero outbound network requests unless the user explicitly initiates a package download, mirror refresh, or web clip.

---

## Supported Versions

ARK is currently in active pre-1.0 foundation development. Security fixes are applied to the latest `develop` and `main` branches.

---

## Reporting a Vulnerability

Please **do not** open a public GitHub issue for suspected security vulnerabilities (such as parser memory-safety bugs, sandbox escapes, archive traversal, or XSS in the document viewer).

Instead, please report vulnerabilities privately through GitHub's **Private Vulnerability Reporting** tab on this repository (or contact the repository maintainer directly via their GitHub profile) with:

- Affected component or crate (e.g., `ark-vfs`, `ark-shell`, format adapter);
- Minimal reproduction steps or proof-of-concept input;
- Impact assessment.

We aim to acknowledge reports within 72 hours and coordinate a tested fix before public disclosure.
