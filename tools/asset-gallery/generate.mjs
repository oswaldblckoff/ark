#!/usr/bin/env node
/**
 * ARK Asset Gallery & Spec Auditor
 *
 * Scans `assets/` (logo, icons, lotties, fonts), audits every file against
 * `assets/RULES.md`, and compiles a single self-contained offline HTML
 * gallery at `target/asset-gallery/index.html`.
 *
 * Usage:
 *   node tools/asset-gallery/generate.mjs          # Build single-file HTML
 *   node tools/asset-gallery/generate.mjs --open   # Build and open in browser
 *   node tools/asset-gallery/generate.mjs --check  # Fail non-zero on spec violations
 */

import { execFile } from "node:child_process";
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_ROOT = path.resolve(__dirname, "..", "..");
const ASSETS_DIR = path.join(REPO_ROOT, "assets");
const OUT_DIR = path.join(REPO_ROOT, "target", "asset-gallery");
const OUT_HTML = path.join(OUT_DIR, "index.html");

const LOTTIE_PLAYER_CANDIDATES = [
  path.join(
    REPO_ROOT,
    "apps",
    "ark-shell",
    "node_modules",
    "lottie-web",
    "build",
    "player",
    "lottie_light.min.js",
  ),
  path.join(
    REPO_ROOT,
    "apps",
    "ark-shell",
    "node_modules",
    "lottie-web",
    "build",
    "player",
    "lottie_svg.min.js",
  ),
];

const SUPPORTED_EXTS = new Set([".svg", ".json", ".png", ".woff2", ".ttf", ".otf"]);

function detectPrefixGroup(name, folder) {
  if (folder === "logo") return "brand";
  if (folder === "fonts") return "typography";
  const prefix = name.split("-")[0];
  if (["nav", "act", "src", "mode", "res", "status"].includes(prefix)) {
    return `${prefix}-*`;
  }
  if (["node", "edge", "mirror"].includes(prefix)) {
    return "graph & net";
  }
  return "other";
}

function parsePngHeader(buf) {
  // PNG signature: 89 50 4E 47 0D 0A 1A 0A, followed by IHDR chunk
  if (buf.length < 26 || buf[0] !== 0x89 || buf[1] !== 0x50 || buf[2] !== 0x4e || buf[3] !== 0x47) {
    return null;
  }
  const width = buf.readUInt32BE(16);
  const height = buf.readUInt32BE(20);
  const bitDepth = buf[24];
  const colorType = buf[25];
  const colorLabel =
    colorType === 6
      ? "RGBA"
      : colorType === 2
        ? "RGB"
        : colorType === 4
          ? "Gray+Alpha"
          : colorType === 3
            ? "Indexed"
            : "Gray";
  return { width, height, bitDepth, colorType, colorLabel };
}

function sanitizeInlineSvg(svgText) {
  return svgText
    .replace(/<\?xml[^>]*\?>/gi, "")
    .replace(/<!DOCTYPE[^>]*>/gi, "")
    .replace(/<script[\s\S]*?<\/script>/gi, "")
    .replace(/\son[a-z]+\s*=\s*["'][^"']*["']/gi, "")
    .trim();
}

function inspectLottieTree(nodes, stats) {
  if (!Array.isArray(nodes)) return;
  for (const node of nodes) {
    if (!node || typeof node !== "object") continue;
    if (node.ty === "mm") stats.hasMergePaths = true;
    if (node.ddd === 1) stats.has3d = true;
    if (Array.isArray(node.ef) && node.ef.length > 0) stats.hasEffects = true;
    for (const [k, v] of Object.entries(node)) {
      if (k === "x" && typeof v === "string" && v.trim().length > 0) {
        stats.hasExpressions = true;
      } else if (Array.isArray(v)) {
        inspectLottieTree(v, stats);
      } else if (v && typeof v === "object") {
        inspectLottieTree([v], stats);
      }
    }
  }
}

function auditAsset(item, rawText) {
  const checks = [];
  const pass = (label) => checks.push({ ok: true, label });
  const warn = (label) => checks.push({ ok: false, label });

  if (item.folder === "icons" && item.ext === "svg") {
    item.bytes <= 2048 ? pass("Size <= 2 KB") : warn(`Size ${item.bytes} B exceeds 2 KB`);
    item.viewBox === "0 0 24 24"
      ? pass('Grid viewBox="0 0 24 24"')
      : warn(`Unexpected viewBox "${item.viewBox || "missing"}"`);
    /currentColor/.test(rawText)
      ? pass("Uses currentColor")
      : warn("Missing stroke/fill currentColor");
    !/#[0-9a-fA-F]{3,8}\b/.test(rawText)
      ? pass("No hardcoded hex colors")
      : warn("Contains hardcoded hex color");
    !/<(text|image)\b/i.test(rawText)
      ? pass("Pure outlined vector (no <text>/<image>)")
      : warn("Contains <text> or <image> element");
  } else if (item.folder === "lotties" && item.ext === "json") {
    const maxBytes = item.name.startsWith("nav-") || item.name.startsWith("act-") ? 10240 : 40960;
    item.bytes <= maxBytes
      ? pass(`Size <= ${(maxBytes / 1024).toFixed(0)} KB`)
      : warn(`Size ${item.bytes} B exceeds ${(maxBytes / 1024).toFixed(0)} KB`);
    item.fps === 60 ? pass("Frame rate 60 FPS") : warn(`Frame rate is ${item.fps} FPS (expected 60)`);
    !item.lottieFlags.hasRasterAssets
      ? pass("Pure vector (0 embedded bitmaps)")
      : warn("Contains embedded raster assets");
    !item.lottieFlags.hasMergePaths
      ? pass("No Merge Paths (mm)")
      : warn("Uses expensive Merge Paths (mm)");
    !item.lottieFlags.hasEffects && !item.lottieFlags.has3d
      ? pass("No blur/shadow effects or 3D layers")
      : warn("Uses filter effects or 3D layers");
    !item.lottieFlags.hasExpressions
      ? pass("CSP-safe (no JS expressions)")
      : warn("Contains After Effects JS expressions");
  } else if (item.folder === "logo") {
    if (item.ext === "svg") {
      /currentColor/.test(rawText)
        ? pass("Uses currentColor")
        : warn("Logo SVG should use currentColor");
      !/<(text|image)\b/i.test(rawText)
        ? pass("Pure outlined vector")
        : warn("Contains <text> or <image>");
    } else if (item.ext === "png") {
      const limit = item.name === "tray-icon" ? 5120 : 409600;
      item.bytes <= limit
        ? pass(`Size within ${(limit / 1024).toFixed(0)} KB budget`)
        : warn(`Size ${item.bytes} B exceeds ${(limit / 1024).toFixed(0)} KB`);
      if (item.name === "tray-icon") {
        item.width === 64 && item.height === 64
          ? pass("Dimensions 64 x 64 px")
          : warn(`Expected 64 x 64 px, got ${item.width} x ${item.height}`);
      } else {
        item.width === 1024 && item.height === 1024
          ? pass("Dimensions 1024 x 1024 px")
          : warn(`Expected 1024 x 1024 px, got ${item.width} x ${item.height}`);
      }
    }
  } else if (item.folder === "fonts") {
    item.bytes <= 102400
      ? pass("Font <= 100 KB")
      : warn(`Font size ${(item.bytes / 1024).toFixed(1)} KB exceeds 100 KB`);
  }

  return {
    checks,
    specOk: checks.every((c) => c.ok),
  };
}

function collectAssets(dir) {
  const results = [];

  function walk(currentDir) {
    const entries = fs.readdirSync(currentDir, { withFileTypes: true });
    for (const entry of entries) {
      if (entry.name.startsWith(".") || entry.name === "node_modules") continue;
      const fullPath = path.join(currentDir, entry.name);
      if (entry.isDirectory()) {
        walk(fullPath);
        continue;
      }
      const extWithDot = path.extname(entry.name).toLowerCase();
      if (!SUPPORTED_EXTS.has(extWithDot)) continue;

      const relFromAssets = path.relative(ASSETS_DIR, fullPath).split(path.sep).join("/");
      const relFromRepo = `assets/${relFromAssets}`;
      const folder = relFromAssets.includes("/") ? relFromAssets.split("/")[0] : "root";
      const ext = extWithDot.slice(1);
      const name = path.basename(entry.name, extWithDot);
      const bytesBuf = fs.readFileSync(fullPath);

      const item = {
        name,
        fileName: entry.name,
        path: relFromRepo,
        shortPath: relFromAssets,
        folder,
        group: detectPrefixGroup(name, folder),
        ext,
        kind:
          ext === "json"
            ? "lottie"
            : ext === "svg"
              ? "svg"
              : ext === "png"
                ? "png"
                : "font",
        bytes: bytesBuf.length,
      };

      let rawText = "";

      if (ext === "svg") {
        rawText = bytesBuf.toString("utf8");
        const tag = rawText.match(/<svg\b[^>]*>/i)?.[0] || "";
        const vbMatch = tag.match(/\bviewBox\s*=\s*["']([^"']+)["']/i);
        item.viewBox = vbMatch ? vbMatch[1].trim().replace(/\s+/g, " ") : "";
        const vbNums = item.viewBox ? item.viewBox.split(/[\s,]+/).map(Number) : [];
        const attrSize = (key) =>
          Number(tag.match(new RegExp(`\\b${key}\\s*=\\s*["']([\\d.]+)`, "i"))?.[1]) || 0;
        item.width = Math.round(attrSize("width") || vbNums[2] || 0);
        item.height = Math.round(attrSize("height") || vbNums[3] || 0);
        item.svgMarkup = sanitizeInlineSvg(rawText);
        item.rawSource = rawText;
      } else if (ext === "json") {
        rawText = bytesBuf.toString("utf8").replace(/^\uFEFF/, "");
        let parsed;
        try {
          parsed = JSON.parse(rawText);
        } catch {
          continue;
        }
        if (!Array.isArray(parsed.layers) || typeof parsed.fr !== "number") {
          continue;
        }
        const flags = {
          hasRasterAssets:
            Array.isArray(parsed.assets) &&
            parsed.assets.some((a) => Boolean(a && (a.p || a.e))),
          hasMergePaths: false,
          has3d: false,
          hasEffects: false,
          hasExpressions: false,
        };
        inspectLottieTree(parsed.layers, flags);
        if (Array.isArray(parsed.assets)) {
          for (const comp of parsed.assets) {
            if (comp && Array.isArray(comp.layers)) {
              inspectLottieTree(comp.layers, flags);
            }
          }
        }
        item.width = parsed.w || 0;
        item.height = parsed.h || 0;
        item.fps = parsed.fr;
        item.frames = Math.max(0, (parsed.op ?? 0) - (parsed.ip ?? 0));
        item.duration = item.fps > 0 ? item.frames / item.fps : 0;
        item.layers = parsed.layers.length;
        item.lottieVersion = parsed.v || "unknown";
        item.lottieFlags = flags;
        item.data = parsed;
      } else if (ext === "png") {
        const hdr = parsePngHeader(bytesBuf);
        item.width = hdr?.width || 0;
        item.height = hdr?.height || 0;
        item.colorMode = hdr ? `${hdr.bitDepth}-bit ${hdr.colorLabel}` : "PNG";
        item.dataUri = `data:image/png;base64,${bytesBuf.toString("base64")}`;
      } else {
        const mime =
          ext === "woff2"
            ? "font/woff2"
            : ext === "ttf"
              ? "font/ttf"
              : "font/otf";
        item.dataUri = `data:${mime};base64,${bytesBuf.toString("base64")}`;
      }

      const audit = auditAsset(item, rawText);
      item.checks = audit.checks;
      item.specOk = audit.specOk;

      if (item.lottieFlags) {
        delete item.lottieFlags;
      }

      results.push(item);
    }
  }

  walk(dir);
  results.sort((a, b) => a.shortPath.localeCompare(b.shortPath, "en"));
  return results;
}

function loadLottieRuntime() {
  for (const candidate of LOTTIE_PLAYER_CANDIDATES) {
    if (fs.existsSync(candidate)) {
      return fs.readFileSync(candidate, "utf8");
    }
  }
  throw new Error(
    "lottie-web player not found. Run `npm install` inside `apps/ark-shell` first.",
  );
}

function escapeForInlineScript(str) {
  return str.replace(/<\//g, "<\\/");
}

function buildHtml(assets, lottieRuntimeJs) {
  const generatedAt = new Date().toISOString();
  const payloadJson = escapeForInlineScript(JSON.stringify(assets));
  const safeLottieRuntime = escapeForInlineScript(lottieRuntimeJs);

  return `<!doctype html>
<html lang="en" data-theme="parchment">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>ARK · Brand & UI Asset Library</title>
  <style>
    :root, [data-theme="parchment"] {
      color-scheme: light;
      --bg: #EFEBD8;
      --bg-elev: #F7F4E8;
      --bg-card: #FAF8F0;
      --bg-preview: #E7E2CA;
      --ink: #2A2428;
      --ink-muted: #6C6466;
      --line: #D8D1B8;
      --line-strong: #BFB697;
      --accent: #2A2428;
      --accent-fg: #EFEBD8;
      --accent-soft: #E3DEC7;
      --ok-bg: #DCEAD9;
      --ok-fg: #1F572A;
      --warn-bg: #F5DFC6;
      --warn-fg: #82420E;
      --shadow: 0 10px 28px rgba(42, 36, 40, 0.09);
    }
    [data-theme="graphite"] {
      color-scheme: dark;
      --bg: #1E1A1D;
      --bg-elev: #2A2428;
      --bg-card: #262124;
      --bg-preview: #322B30;
      --ink: #EFEBD8;
      --ink-muted: #A9A196;
      --line: #3D363A;
      --line-strong: #574D53;
      --accent: #EFEBD8;
      --accent-fg: #2A2428;
      --accent-soft: #383136;
      --ok-bg: #1F3826;
      --ok-fg: #A4DFB0;
      --warn-bg: #462D18;
      --warn-fg: #F5C396;
      --shadow: 0 12px 32px rgba(0, 0, 0, 0.36);
    }
    * { box-sizing: border-box; }
    body {
      margin: 0;
      background: var(--bg);
      color: var(--ink);
      font: 14px/1.5 -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, system-ui, sans-serif;
      transition: background-color 0.18s ease, color 0.18s ease;
    }
    main {
      max-width: 1420px;
      margin: 0 auto;
      padding: 36px clamp(18px, 4vw, 56px) 44px;
    }
    header {
      display: flex;
      justify-content: space-between;
      align-items: flex-start;
      gap: 20px;
      flex-wrap: wrap;
      padding-bottom: 24px;
      border-bottom: 1px solid var(--line);
    }
    .brand-row {
      display: flex;
      align-items: center;
      gap: 14px;
    }
    .brand-mark {
      width: 44px;
      height: 44px;
      border-radius: 12px;
      background: var(--accent);
      color: var(--accent-fg);
      display: grid;
      place-items: center;
      padding: 7px;
      flex-shrink: 0;
    }
    .brand-mark svg { width: 100%; height: 100%; display: block; }
    .eyebrow {
      font-size: 11px;
      font-weight: 700;
      letter-spacing: 0.14em;
      text-transform: uppercase;
      color: var(--ink-muted);
    }
    h1 {
      margin: 2px 0 0;
      font-size: clamp(24px, 3vw, 34px);
      letter-spacing: -0.03em;
      line-height: 1.15;
    }
    .subtitle {
      margin: 8px 0 0;
      color: var(--ink-muted);
      font-size: 14px;
    }
    .header-actions {
      display: flex;
      align-items: center;
      gap: 10px;
      flex-wrap: wrap;
    }
    .stats {
      display: flex;
      flex-wrap: wrap;
      gap: 8px;
      margin-top: 18px;
    }
    .stat {
      border: 1px solid var(--line);
      background: var(--bg-elev);
      border-radius: 999px;
      padding: 4px 12px;
      font-size: 12.5px;
      color: var(--ink-muted);
    }
    .stat b { color: var(--ink); font-weight: 650; }
    .stat.ok { background: var(--ok-bg); color: var(--ok-fg); border-color: transparent; }
    .stat.ok b { color: var(--ok-fg); }
    .stat.warn { background: var(--warn-bg); color: var(--warn-fg); border-color: transparent; }

    button, select, input {
      font: inherit;
      color: inherit;
    }
    button, select {
      cursor: pointer;
      border: 1px solid var(--line);
      border-radius: 10px;
      background: var(--bg-card);
      padding: 8px 12px;
      transition: border-color 0.14s, background-color 0.14s;
    }
    button:hover, select:hover { border-color: var(--line-strong); }
    .btn-primary {
      background: var(--accent);
      color: var(--accent-fg);
      border-color: var(--accent);
      font-weight: 600;
    }
    :focus-visible {
      outline: 2px solid var(--ink);
      outline-offset: 2px;
    }

    .toolbar {
      margin-top: 22px;
      padding: 12px;
      background: var(--bg-elev);
      border: 1px solid var(--line);
      border-radius: 14px;
      display: flex;
      flex-wrap: wrap;
      gap: 10px;
      align-items: center;
    }
    .search {
      display: flex;
      align-items: center;
      gap: 8px;
      flex: 1;
      min-width: 210px;
      border: 1px solid var(--line);
      border-radius: 10px;
      background: var(--bg-card);
      padding: 7px 12px;
    }
    .search input {
      border: 0;
      outline: 0;
      width: 100%;
      background: transparent;
    }

    .filter-bars {
      display: flex;
      justify-content: space-between;
      align-items: center;
      flex-wrap: wrap;
      gap: 10px;
      margin: 16px 0 14px;
    }
    .pill-group {
      display: flex;
      flex-wrap: wrap;
      gap: 6px;
    }
    .pill-group button {
      padding: 6px 12px;
      border-radius: 999px;
      font-size: 12.5px;
      background: transparent;
      border-color: var(--line);
      color: var(--ink-muted);
    }
    .pill-group button.active {
      background: var(--accent);
      color: var(--accent-fg);
      border-color: var(--accent);
      font-weight: 600;
    }
    #count {
      color: var(--ink-muted);
      font-size: 12.5px;
      font-variant-numeric: tabular-nums;
    }

    .grid {
      display: grid;
      grid-template-columns: repeat(auto-fill, minmax(195px, 1fr));
      gap: 14px;
    }
    .card {
      min-width: 0;
      text-align: left;
      padding: 0;
      border-radius: 14px;
      overflow: hidden;
      background: var(--bg-card);
      border: 1px solid var(--line);
      display: flex;
      flex-direction: column;
      transition: transform 0.15s ease, box-shadow 0.15s ease, border-color 0.15s ease;
    }
    .card:hover {
      transform: translateY(-2px);
      box-shadow: var(--shadow);
      border-color: var(--line-strong);
    }
    .preview {
      height: 138px;
      position: relative;
      display: grid;
      place-items: center;
      overflow: hidden;
      background: var(--bg-preview);
      color: var(--ink);
    }
    .preview.surface-parchment { background: #EFEBD8; color: #2A2428; }
    .preview.surface-graphite { background: #2A2428; color: #EFEBD8; }
    .preview.surface-white { background: #FFFFFF; color: #2A2428; }
    .preview.surface-checker {
      color: #2A2428;
      background-color: #FFFFFF;
      background-image: conic-gradient(#E5E2D9 25%, transparent 0 50%, #E5E2D9 0 75%, transparent 0);
      background-size: 18px 18px;
    }
    .svg-box {
      width: 44px;
      height: 44px;
      display: grid;
      place-items: center;
    }
    .card[data-folder="logo"] .svg-box {
      width: 78px;
      height: 78px;
    }
    .svg-box svg {
      width: 100%;
      height: 100%;
      display: block;
    }
    .png-img {
      max-width: 82px;
      max-height: 82px;
      object-fit: contain;
    }
    .lottie-box {
      width: 56px;
      height: 56px;
    }
    .font-box {
      padding: 10px 14px;
      font-size: 22px;
      text-align: center;
      line-height: 1.2;
    }
    .badge {
      position: absolute;
      top: 9px;
      left: 9px;
      border-radius: 6px;
      background: var(--bg-card);
      border: 1px solid var(--line);
      color: var(--ink-muted);
      font-size: 10px;
      letter-spacing: 0.08em;
      font-weight: 700;
      padding: 2px 6px;
      text-transform: uppercase;
    }
    .spec-dot {
      position: absolute;
      top: 10px;
      right: 10px;
      width: 8px;
      height: 8px;
      border-radius: 50%;
      background: var(--ok-fg);
    }
    .spec-dot.warn {
      background: var(--warn-fg);
      width: 10px;
      height: 10px;
    }
    .card-info {
      padding: 11px 13px 13px;
      border-top: 1px solid var(--line);
    }
    .card-name {
      display: block;
      font-weight: 640;
      font-size: 13.5px;
      overflow: hidden;
      text-overflow: ellipsis;
      white-space: nowrap;
    }
    .card-meta {
      display: flex;
      justify-content: space-between;
      gap: 6px;
      color: var(--ink-muted);
      font-size: 11.5px;
      margin-top: 3px;
      font-variant-numeric: tabular-nums;
    }

    footer {
      margin-top: 36px;
      padding-top: 16px;
      border-top: 1px solid var(--line);
      display: flex;
      justify-content: space-between;
      flex-wrap: wrap;
      gap: 10px;
      color: var(--ink-muted);
      font-size: 12px;
    }
    code {
      font-family: ui-monospace, "Cascadia Code", Consolas, monospace;
      font-size: 11.5px;
      background: var(--bg-elev);
      border: 1px solid var(--line);
      padding: 2px 6px;
      border-radius: 6px;
    }

    dialog {
      border: 1px solid var(--line-strong);
      border-radius: 18px;
      width: min(600px, calc(100% - 24px));
      max-height: 92vh;
      padding: 22px;
      background: var(--bg-card);
      color: var(--ink);
      box-shadow: 0 28px 90px rgba(0, 0, 0, 0.35);
    }
    dialog::backdrop {
      background: rgba(20, 17, 19, 0.62);
      backdrop-filter: blur(3px);
    }
    .dialog-head {
      display: flex;
      justify-content: space-between;
      align-items: flex-start;
      gap: 12px;
      margin-bottom: 14px;
    }
    .dialog-head h2 {
      margin: 3px 0 0;
      font-size: 22px;
      letter-spacing: -0.02em;
      overflow-wrap: anywhere;
    }
    #close {
      font-size: 20px;
      line-height: 1;
      padding: 6px 11px;
    }
    .stage {
      height: 260px;
      border: 1px solid var(--line);
      border-radius: 14px;
      display: grid;
      place-items: center;
      overflow: hidden;
      position: relative;
    }
    .stage.surface-parchment { background: #EFEBD8; color: #2A2428; }
    .stage.surface-graphite { background: #2A2428; color: #EFEBD8; }
    .stage.surface-white { background: #FFFFFF; color: #2A2428; }
    .stage.surface-checker {
      color: #2A2428;
      background-color: #FFFFFF;
      background-image: conic-gradient(#E5E2D9 25%, transparent 0 50%, #E5E2D9 0 75%, transparent 0);
      background-size: 20px 20px;
    }
    .stage .svg-stage {
      width: 128px;
      height: 128px;
      display: grid;
      place-items: center;
    }
    .stage .svg-stage svg { width: 100%; height: 100%; }
    .stage .png-stage {
      max-width: 72%;
      max-height: 78%;
      object-fit: contain;
    }
    .stage .lottie-stage {
      width: 144px;
      height: 144px;
    }
    .controls, .detail-tools {
      display: flex;
      align-items: center;
      gap: 8px;
      flex-wrap: wrap;
      margin-top: 12px;
    }
    .controls input[type="range"] {
      flex: 1;
      min-width: 100px;
      accent-color: var(--ink);
    }
    #time {
      font-size: 12px;
      color: var(--ink-muted);
      font-variant-numeric: tabular-nums;
      min-width: 105px;
      text-align: right;
    }
    .detail-tools { justify-content: space-between; }
    dl {
      display: grid;
      grid-template-columns: repeat(3, 1fr);
      gap: 9px;
      margin: 16px 0 12px;
    }
    dl div {
      background: var(--bg-elev);
      border: 1px solid var(--line);
      border-radius: 10px;
      padding: 8px 10px;
    }
    dt { font-size: 11px; color: var(--ink-muted); }
    dd { margin: 2px 0 0; font-weight: 620; font-size: 13px; }
    .audit-list {
      list-style: none;
      padding: 0;
      margin: 12px 0;
      display: flex;
      flex-wrap: wrap;
      gap: 6px;
    }
    .audit-list li {
      font-size: 11.5px;
      padding: 4px 9px;
      border-radius: 8px;
      font-weight: 550;
    }
    .audit-list li.ok { background: var(--ok-bg); color: var(--ok-fg); }
    .audit-list li.warn { background: var(--warn-bg); color: var(--warn-fg); }
    .path-bar {
      font-family: ui-monospace, "Cascadia Code", Consolas, monospace;
      font-size: 12px;
      color: var(--ink-muted);
      background: var(--bg-elev);
      border: 1px solid var(--line);
      border-radius: 8px;
      padding: 7px 10px;
      overflow-wrap: anywhere;
    }
    #empty {
      padding: 48px 20px;
      text-align: center;
      color: var(--ink-muted);
      border: 1px dashed var(--line-strong);
      border-radius: 14px;
    }
    [hidden] { display: none !important; }
    @media (max-width: 560px) {
      .grid { grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 10px; }
      dl { grid-template-columns: repeat(2, 1fr); }
    }
  </style>
</head>
<body>
  <main>
    <header>
      <div>
        <div class="brand-row">
          <div class="brand-mark" id="brand-mark" aria-hidden="true"></div>
          <div>
            <div class="eyebrow">ARK Design System · Local Asset Library</div>
            <h1>Brand &amp; UI Asset Overview</h1>
          </div>
        </div>
        <p class="subtitle">Offline vector icon, Lottie micro-animation, brand mark, and specification audit gallery.</p>
        <div class="stats" id="stats"></div>
      </div>
      <div class="header-actions">
        <label style="font-size:12.5px;color:var(--ink-muted)">
          Card Surface:
          <select id="card-surface" aria-label="Card Preview Surface">
            <option value="auto">Match UI Theme</option>
            <option value="surface-parchment">ARK Parchment (#EFEBD8)</option>
            <option value="surface-graphite">ARK Graphite (#2A2428)</option>
            <option value="surface-checker">Transparency Grid</option>
            <option value="surface-white">Pure White (#FFFFFF)</option>
          </select>
        </label>
        <button id="theme-toggle" type="button" class="btn-primary">Graphite Dark</button>
      </div>
    </header>

    <section class="toolbar" aria-label="Search and Sort">
      <label class="search">
        <span aria-hidden="true">⌕</span>
        <input id="search" type="search" placeholder="Filter by asset name, prefix, or path…" aria-label="Search assets">
      </label>
      <select id="group-filter" aria-label="Prefix Group">
        <option value="">All Functional Groups</option>
      </select>
      <select id="spec-filter" aria-label="Spec Compliance">
        <option value="">All Spec States</option>
        <option value="ok">Passing RULES.md</option>
        <option value="warn">Has Warnings</option>
      </select>
      <select id="sort" aria-label="Sort Order">
        <option value="path">Sort: Folder &amp; Name</option>
        <option value="name">Sort: Name (A–Z)</option>
        <option value="size">Sort: File Size</option>
        <option value="duration">Sort: Duration</option>
      </select>
    </section>

    <div class="filter-bars">
      <div class="pill-group" id="kind-tabs" role="tablist" aria-label="Asset Category">
        <button type="button" data-folder="" class="active">All Assets</button>
        <button type="button" data-folder="logo">Logos</button>
        <button type="button" data-folder="icons">SVG Icons</button>
        <button type="button" data-folder="lotties">Lotties</button>
        <button type="button" data-folder="fonts">Fonts</button>
      </div>
      <span id="count"></span>
    </div>

    <section id="grid" class="grid" aria-label="Asset Grid"></section>
    <div id="empty" hidden>No matching assets found. Try clearing your search or category filters.</div>

    <footer>
      <span>Generated locally from <code>assets/</code> (${generatedAt.slice(0, 19).replace("T", " ")} UTC) · Not tracked in Git</span>
      <span>Refresh anytime: <code>npm --prefix apps/ark-shell run gallery</code> or <code>node tools/asset-gallery/generate.mjs --open</code></span>
    </footer>
  </main>

  <dialog id="detail">
    <div class="dialog-head">
      <div>
        <div class="eyebrow" id="detail-type"></div>
        <h2 id="detail-name"></h2>
      </div>
      <button id="close" type="button" aria-label="Close">×</button>
    </div>
    <div class="stage surface-parchment" id="stage"></div>
    <div class="controls" id="controls" hidden>
      <button id="play" type="button">Pause</button>
      <input id="seek" type="range" min="0" max="100" value="0" aria-label="Animation Frame">
      <span id="time"></span>
      <select id="speed" aria-label="Playback Speed">
        <option value="0.25">0.25×</option>
        <option value="0.5">0.5×</option>
        <option value="1" selected>1×</option>
        <option value="2">2×</option>
      </select>
    </div>
    <div class="detail-tools">
      <select id="stage-surface" aria-label="Stage Background">
        <option value="surface-parchment">ARK Parchment (#EFEBD8)</option>
        <option value="surface-graphite">ARK Graphite (#2A2428)</option>
        <option value="surface-checker">Transparency Grid</option>
        <option value="surface-white">Pure White (#FFFFFF)</option>
      </select>
      <div style="display:flex;gap:8px">
        <button id="copy-raw" type="button" hidden>Copy Source</button>
        <button id="copy-path" type="button">Copy Path</button>
      </div>
    </div>
    <ul class="audit-list" id="audit-list"></ul>
    <dl id="metadata"></dl>
    <div id="path" class="path-bar"></div>
  </dialog>

  <script>${safeLottieRuntime}</script>
  <script>window.ARK_ASSETS = ${payloadJson};</script>
  <script>
    (() => {
      const $ = (id) => document.getElementById(id);
      const assets = window.ARK_ASSETS || [];
      const previews = new Map();
      let activeFolder = "";
      let currentItem = null;
      let modalPlayer = null;
      let observer = null;

      const PARCHMENT_RGB = [0.937, 0.922, 0.847];
      const GRAPHITE_RGB = [0.165, 0.141, 0.157];

      const fmtBytes = (n) => (n < 1024 ? n + " B" : (n / 1024).toFixed(1) + " KB");
      const fmtSec = (n) => Number(n || 0).toFixed(2) + " s";

      function el(tag, className, text) {
        const node = document.createElement(tag);
        if (className) node.className = className;
        if (text !== undefined) node.textContent = text;
        return node;
      }

      // Dynamically tint monochrome dark Lottie strokes/fills to match dark or light surfaces
      function prepareLottieData(raw, onDarkSurface) {
        const copy = JSON.parse(JSON.stringify(raw));
        const target = onDarkSurface ? PARCHMENT_RGB : GRAPHITE_RGB;
        function walk(obj) {
          if (!obj || typeof obj !== "object") return;
          if ( (obj.ty === "st" || obj.ty === "fl") && obj.c && obj.c.a === 0 && Array.isArray(obj.c.k) ) {
            const [r, g, b, a = 1] = obj.c.k;
            if (r < 0.28 && g < 0.28 && b < 0.28) {
              obj.c.k = [target[0], target[1], target[2], a];
            }
          }
          for (const val of Object.values(obj)) {
            if (Array.isArray(val)) val.forEach(walk);
            else if (val && typeof val === "object") walk(val);
          }
        }
        walk(copy);
        return copy;
      }

      function isDarkSurface(surfaceClass) {
        if (surfaceClass === "surface-graphite") return true;
        if (surfaceClass === "auto" || !surfaceClass) {
          return document.documentElement.dataset.theme === "graphite";
        }
        return false;
      }

      function effectiveCardSurface(item) {
        const chosen = $("card-surface").value;
        if (chosen !== "auto") return chosen;
        if (item.name === "tray-icon") return "surface-graphite";
        return document.documentElement.dataset.theme === "graphite"
          ? "surface-graphite"
          : "surface-parchment";
      }

      function mountLottie(container, item, autoplay, darkSurface) {
        if (typeof lottie === "undefined") return null;
        const anim = lottie.loadAnimation({
          container,
          renderer: "svg",
          loop: true,
          autoplay,
          animationData: prepareLottieData(item.data, darkSurface),
        });
        if (!autoplay) {
          anim.addEventListener("DOMLoaded", () => {
            anim.goToAndStop(Math.floor(item.frames * 0.35), true);
          });
        }
        return anim;
      }

      function destroyGridPlayers() {
        observer?.disconnect();
        for (const anim of previews.values()) anim?.destroy();
        previews.clear();
      }

      // Inject brand logo mark into header if available
      const logoMark = assets.find((a) => a.name === "logo-mark" && a.kind === "svg");
      if (logoMark) {
        $("brand-mark").innerHTML = logoMark.svgMarkup;
      } else {
        $("brand-mark").textContent = "A";
      }

      // Register @font-face rules for any fonts
      const fontStyles = document.createElement("style");
      assets
        .filter((a) => a.kind === "font")
        .forEach((f, idx) => {
          f.fontFamily = "ARKPreviewFont_" + idx;
          fontStyles.textContent += \`@font-face { font-family: "\${f.fontFamily}"; src: url("\${f.dataUri}"); }\n\`;
        });
      document.head.append(fontStyles);

      // Populate group filter
      for (const grp of [...new Set(assets.map((a) => a.group))].sort()) {
        const opt = el("option", "", grp);
        opt.value = grp;
        $("group-filter").append(opt);
      }

      // Header summary stats
      const totalBytes = assets.reduce((acc, a) => acc + a.bytes, 0);
      const passingCount = assets.filter((a) => a.specOk).length;
      const statDefs = [
        [assets.length, "total assets", ""],
        [assets.filter((a) => a.folder === "logo").length, "brand logos", ""],
        [assets.filter((a) => a.folder === "icons").length, "SVG icons", ""],
        [assets.filter((a) => a.folder === "lotties").length, "Lotties", ""],
        [fmtBytes(totalBytes), "footprint", ""],
        [
          \`\${passingCount}/\${assets.length}\`,
          "spec checks passing",
          passingCount === assets.length ? "ok" : "warn",
        ],
      ];
      for (const [val, label, cls] of statDefs) {
        const chip = el("span", "stat" + (cls ? " " + cls : ""));
        chip.append(el("b", "", String(val)), document.createTextNode(" " + label));
        $("stats").append(chip);
      }

      function renderGrid() {
        destroyGridPlayers();
        const q = $("search").value.trim().toLowerCase();
        const grp = $("group-filter").value;
        const specState = $("spec-filter").value;
        const sort = $("sort").value;

        const filtered = assets.filter((a) => {
          if (activeFolder && a.folder !== activeFolder) return false;
          if (grp && a.group !== grp) return false;
          if (specState === "ok" && !a.specOk) return false;
          if (specState === "warn" && a.specOk) return false;
          if (q && !\`\${a.path} \${a.name} \${a.group}\`.toLowerCase().includes(q)) return false;
          return true;
        });

        filtered.sort((a, b) => {
          if (sort === "size") return b.bytes - a.bytes;
          if (sort === "duration") return (b.duration || 0) - (a.duration || 0);
          if (sort === "name") return a.name.localeCompare(b.name, "en");
          return a.shortPath.localeCompare(b.shortPath, "en");
        });

        $("grid").replaceChildren();
        $("count").textContent = \`Showing \${filtered.length} of \${assets.length} assets\`;
        $("empty").hidden = filtered.length > 0;

        observer = new IntersectionObserver(
          (entries) => {
            for (const entry of entries) {
              const card = entry.target;
              const item = card._asset;
              if (entry.isIntersecting && !previews.has(card)) {
                const anim = mountLottie(
                  card.querySelector(".lottie-box"),
                  item,
                  false,
                  card._darkSurface,
                );
                if (anim) previews.set(card, anim);
              } else if (!entry.isIntersecting && previews.has(card)) {
                previews.get(card)?.destroy();
                previews.delete(card);
              }
            }
          },
          { rootMargin: "120px" },
        );

        for (const item of filtered) {
          const card = el("button", "card");
          card.type = "button";
          card.dataset.folder = item.folder;
          card._asset = item;

          const surface = effectiveCardSurface(item);
          const darkSurface = isDarkSurface(surface);
          card._darkSurface = darkSurface;

          const preview = el("div", "preview " + surface);
          if (item.kind === "svg") {
            const box = el("div", "svg-box");
            box.innerHTML = item.svgMarkup;
            preview.append(box);
          } else if (item.kind === "png") {
            const img = el("img", "png-img");
            img.src = item.dataUri;
            img.alt = item.name;
            preview.append(img);
          } else if (item.kind === "lottie") {
            preview.append(el("div", "lottie-box"));
          } else {
            const fb = el("div", "font-box", "Aa Яя 01");
            fb.style.fontFamily = \`"\${item.fontFamily}", sans-serif\`;
            preview.append(fb);
          }

          preview.append(el("span", "badge", item.kind));
          const dot = el("span", "spec-dot" + (item.specOk ? "" : " warn"));
          dot.title = item.specOk ? "Passes RULES.md" : "Has spec warnings";
          preview.append(dot);

          const info = el("div", "card-info");
          info.append(el("span", "card-name", item.name));
          const meta = el("span", "card-meta");
          const leftMeta =
            item.kind === "lottie"
              ? fmtSec(item.duration) + " · " + item.fps + "fps"
              : item.width && item.height
                ? item.width + "×" + item.height
                : item.folder;
          meta.append(el("span", "", leftMeta), el("span", "", fmtBytes(item.bytes)));
          info.append(meta);

          card.append(preview, info);
          card.addEventListener("click", () => openModal(item));
          card.addEventListener("pointerenter", () => previews.get(card)?.play());
          card.addEventListener("pointerleave", () => {
            const anim = previews.get(card);
            if (anim) anim.goToAndStop(Math.floor(item.frames * 0.35), true);
          });

          $("grid").append(card);
          if (item.kind === "lottie") observer.observe(card);
        }
      }

      function renderModalStage() {
        if (!currentItem) return;
        modalPlayer?.destroy();
        modalPlayer = null;

        const surface = $("stage-surface").value;
        $("stage").className = "stage " + surface;
        $("stage").replaceChildren();

        if (currentItem.kind === "svg") {
          const box = el("div", "svg-stage");
          box.innerHTML = currentItem.svgMarkup;
          $("stage").append(box);
        } else if (currentItem.kind === "png") {
          const img = el("img", "png-stage");
          img.src = currentItem.dataUri;
          img.alt = currentItem.name;
          $("stage").append(img);
        } else if (currentItem.kind === "font") {
          const specimen = el(
            "div",
            "font-box",
            "ARK Knowledge Ecosystem — АБВГДЕЖЗ 0123456789",
          );
          specimen.style.fontFamily = \`"\${currentItem.fontFamily}", sans-serif\`;
          $("stage").append(specimen);
        } else if (currentItem.kind === "lottie") {
          const box = el("div", "lottie-stage");
          $("stage").append(box);
          $("seek").max = String(Math.max(0, Math.ceil(currentItem.frames) - 1));
          $("seek").value = "0";
          $("play").textContent = "Pause";
          modalPlayer = mountLottie(box, currentItem, true, isDarkSurface(surface));
          modalPlayer?.setSpeed(Number($("speed").value));
          modalPlayer?.addEventListener("enterFrame", () => {
            if (!modalPlayer) return;
            const frame = Math.floor(modalPlayer.currentFrame);
            $("seek").value = String(frame);
            $("time").textContent =
              fmtSec(modalPlayer.currentFrame / currentItem.fps) +
              " / " +
              fmtSec(currentItem.duration);
          });
        }
      }

      function openModal(item) {
        currentItem = item;
        $("detail-type").textContent = \`\${item.folder.toUpperCase()} · \${item.kind.toUpperCase()}\`;
        $("detail-name").textContent = item.name;
        $("path").textContent = item.path;
        $("controls").hidden = item.kind !== "lottie";
        $("copy-raw").hidden = !(item.kind === "svg" || item.kind === "lottie");

        const defaultSurface =
          item.name === "tray-icon"
            ? "surface-graphite"
            : item.kind === "png"
              ? "surface-checker"
              : document.documentElement.dataset.theme === "graphite"
                ? "surface-graphite"
                : "surface-parchment";
        $("stage-surface").value = defaultSurface;
        $("speed").value = "1";

        $("audit-list").replaceChildren();
        for (const chk of item.checks || []) {
          $("audit-list").append(
            el("li", chk.ok ? "ok" : "warn", (chk.ok ? "✓ " : "⚠ ") + chk.label),
          );
        }

        $("metadata").replaceChildren();
        const rows = [
          ["File Size", fmtBytes(item.bytes)],
          ["Dimensions", item.width && item.height ? \`\${item.width} × \${item.height} px\` : "Scalable"],
          ["Group", item.group],
        ];
        if (item.viewBox) rows.push(["viewBox", item.viewBox]);
        if (item.colorMode) rows.push(["Color Format", item.colorMode]);
        if (item.kind === "lottie") {
          rows.push(
            ["Duration", \`\${fmtSec(item.duration)} (\${item.frames} fr)\`],
            ["Frame Rate", \`\${item.fps} FPS\`],
            ["Vector Layers", String(item.layers)],
          );
        }
        for (const [dt, dd] of rows) {
          const cell = el("div");
          cell.append(el("dt", "", dt), el("dd", "", dd));
          $("metadata").append(cell);
        }

        $("detail").showModal();
        renderModalStage();
      }

      async function copyText(text, btn, defaultLabel) {
        try {
          await navigator.clipboard.writeText(text);
          btn.textContent = "Copied!";
        } catch {
          const ta = el("textarea");
          ta.value = text;
          $("detail").append(ta);
          ta.select();
          document.execCommand("copy");
          ta.remove();
          btn.textContent = "Copied!";
        }
        setTimeout(() => {
          btn.textContent = defaultLabel;
        }, 1400);
      }

      $("play").onclick = () => {
        if (!modalPlayer) return;
        if (modalPlayer.isPaused) {
          modalPlayer.play();
          $("play").textContent = "Pause";
        } else {
          modalPlayer.pause();
          $("play").textContent = "Play";
        }
      };
      $("seek").oninput = () => {
        if (!modalPlayer) return;
        modalPlayer.pause();
        modalPlayer.goToAndStop(Number($("seek").value), true);
        $("play").textContent = "Play";
      };
      $("speed").onchange = () => modalPlayer?.setSpeed(Number($("speed").value));
      $("stage-surface").onchange = renderModalStage;
      $("close").onclick = () => $("detail").close();
      $("detail").addEventListener("click", (e) => {
        if (e.target === $("detail")) $("detail").close();
      });
      $("detail").addEventListener("close", () => {
        modalPlayer?.destroy();
        modalPlayer = null;
        currentItem = null;
        $("stage").replaceChildren();
      });
      $("copy-path").onclick = () => {
        if (currentItem) copyText(currentItem.path, $("copy-path"), "Copy Path");
      };
      $("copy-raw").onclick = () => {
        if (!currentItem) return;
        const raw =
          currentItem.kind === "svg"
            ? currentItem.rawSource
            : JSON.stringify(currentItem.data, null, 2);
        copyText(raw, $("copy-raw"), "Copy Source");
      };

      $("theme-toggle").onclick = () => {
        const root = document.documentElement;
        const next = root.dataset.theme === "graphite" ? "parchment" : "graphite";
        root.dataset.theme = next;
        $("theme-toggle").textContent =
          next === "graphite" ? "Parchment Light" : "Graphite Dark";
        renderGrid();
      };

      $("kind-tabs").addEventListener("click", (e) => {
        const btn = e.target.closest("button[data-folder]");
        if (!btn) return;
        activeFolder = btn.dataset.folder;
        for (const b of $("kind-tabs").querySelectorAll("button")) {
          b.classList.toggle("active", b === btn);
        }
        renderGrid();
      });

      $("search").addEventListener("input", renderGrid);
      $("group-filter").addEventListener("change", renderGrid);
      $("spec-filter").addEventListener("change", renderGrid);
      $("sort").addEventListener("change", renderGrid);
      $("card-surface").addEventListener("change", renderGrid);

      renderGrid();
    })();
  </script>
</body>
</html>
`;
}

function openInDefaultBrowser(filePath) {
  if (process.platform === "win32") {
    execFile("cmd", ["/c", "start", "", filePath]);
  } else if (process.platform === "darwin") {
    execFile("open", [filePath]);
  } else {
    execFile("xdg-open", [filePath]);
  }
}

const args = new Set(process.argv.slice(2));
const assets = collectAssets(ASSETS_DIR);
const warnings = assets.filter((a) => !a.specOk);

if (args.has("--check")) {
  for (const item of warnings) {
    const failed = item.checks.filter((c) => !c.ok).map((c) => c.label).join("; ");
    console.error(`[WARN] ${item.path}: ${failed}`);
  }
  console.log(
    `Audited ${assets.length} assets (${assets.length - warnings.length} passing, ${warnings.length} with warnings).`,
  );
  process.exit(warnings.length > 0 ? 1 : 0);
}

const lottieRuntime = loadLottieRuntime();
fs.mkdirSync(OUT_DIR, { recursive: true });
fs.writeFileSync(OUT_HTML, buildHtml(assets, lottieRuntime), "utf8");

console.log(
  `Built offline ARK Asset Gallery (${assets.length} assets, ${assets.length - warnings.length}/${assets.length} passing spec) -> ${path.relative(REPO_ROOT, OUT_HTML)}`,
);

if (args.has("--open")) {
  openInDefaultBrowser(OUT_HTML);
}
