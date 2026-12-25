# ARK Asset Technical Guidelines

To preserve ARK's compact installer size and low battery/CPU footprint across desktop and mobile devices, all visual assets under `assets/` follow strict vector-first rules.

---

## 1. Brand & Application Icons (`assets/logo/`)

- **`app-icon-master.png`:** `1024 × 1024 px`, 32-bit RGBA PNG (`≤ 400 KB`). Source master used by `tauri icon` to generate Windows `.ico`, macOS `.icns`, Linux PNGs, and mobile launcher sets.
- **`app-icon-fg.png` / `app-icon-bg.png`:** `1024 × 1024 px` foreground/background layers for Android Adaptive Icons. The foreground mark must remain within the central `640 px` safe circle; the background layer must be fully opaque (`Alpha = 255`, no transparent corners).
- **`logo-mark.svg`:** Pure vector SVG centered in a square `1024 × 1024` `viewBox`, using `fill="currentColor"` with outlined paths (no `<text>` or `<image>` elements).
- **`tray-icon.png`:** `64 × 64 px` monochrome white-on-transparent PNG silhouette (`≤ 5 KB`) optimized for `16–24 px` OS system trays.

---

## 2. UI Icons (`assets/icons/`)

- **Format:** Pure vector `.svg` (`≤ 2 KB` per file).
- **Grid:** `viewBox="0 0 24 24"` with a `2 px` inner safe margin.
- **Stroke:** `stroke="currentColor"`, `fill="none"`, `stroke-width="1.5"`, `stroke-linecap="round"`, `stroke-linejoin="round"`.
- **Prohibited:** Hardcoded hex colors, embedded base64 rasters, or unoutlined `<text>` tags.

---

## 3. Micro-Animations (`assets/lotties/`)

- **Format:** Pure vector Lottie `.json` (or `.lottie`).
- **Micro-icon grid:** `48 × 48 px` (`stroke-width: 3`, matching `1.5 px` at `24 × 24 px`), `60 FPS`, `0.4–0.6 s` (`≤ 10 KB` per file).
- **Performance & Battery Rules:** Zero embedded raster images, zero `Gaussian Blur` / `Drop Shadow` effects, zero `Merge Paths` (`mm`), zero 3D layers, and zero JavaScript expressions. Stroke colors are dynamically mapped to theme colors at runtime.

---

## 4. Typography (`assets/fonts/`)

- Prefer system UI fonts or compact variable `.woff2` font files (`≤ 100 KB` per family) with Latin and Cyrillic coverage.

---

## 5. Interactive Preview (`assets/overview.html`)

- Open `assets/overview.html` in any browser and drop or select the `assets/` folder to preview all brand marks, SVG icons, Lottie micro-animations, and fonts live without build scripts.

---

## 6. Icon License & Attribution

UI icons under `assets/icons/` include glyphs adapted from [Lucide](https://lucide.dev) (`stroke-width="1.5"`), distributed under the **ISC License** (with portions derived from Feather under the **MIT License**):

```text
ISC License

Copyright (c) for portions of Lucide are held by Cole Bemis 2013-2023 as part of Feather (MIT).
All other copyright (c) for Lucide are held by Lucide Contributors 2025.

Permission to use, copy, modify, and/or distribute this software for any purpose with or without
fee is hereby granted, provided that the above copyright notice and this permission notice appear
in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS
SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE
AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT,
NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE
OF THIS SOFTWARE.
```
