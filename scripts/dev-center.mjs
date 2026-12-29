#!/usr/bin/env node
import http from "node:http";
import fs from "node:fs";
import path from "node:path";
import { execFileSync, spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");

const CARGO_TOML = path.join(ROOT, "Cargo.toml");
const PACKAGE_JSON = path.join(ROOT, "apps", "ark-shell", "package.json");
const TAURI_CONF = path.join(ROOT, "apps", "ark-shell", "src-tauri", "tauri.conf.json");
const VERSION_RS = path.join(ROOT, "crates", "ark-types", "src", "version.rs");
const MICRO_RS = path.join(ROOT, "crates", "ark-micro", "src", "lib.rs");
const CHANGELOG_MD = path.join(ROOT, "CHANGELOG.md");
const VERSION_SCRIPT = path.join(ROOT, "scripts", "version.mjs");
const ASSETS_OVERVIEW = path.join(ROOT, "assets", "overview.html");

const IS_WIN = process.platform === "win32";
const NPM_BIN = IS_WIN ? "npm.cmd" : "npm";

function safeExec(bin, args, cwd = ROOT) {
  try {
    return execFileSync(bin, args, {
      cwd,
      encoding: "utf8",
      stdio: ["ignore", "pipe", "pipe"],
      windowsHide: true,
    }).trim();
  } catch {
    return "";
  }
}

function readVersions() {
  const cargoRaw = fs.readFileSync(CARGO_TOML, "utf8");
  const wsMatch = cargoRaw.match(/\[workspace\.package\][\s\S]*?\nversion\s*=\s*"([^"]+)"/);
  const cargoToml = wsMatch ? wsMatch[1] : "unknown";
  const packageJson = JSON.parse(fs.readFileSync(PACKAGE_JSON, "utf8")).version ?? "unknown";
  const tauriConf = JSON.parse(fs.readFileSync(TAURI_CONF, "utf8")).version ?? "unknown";
  const aligned = cargoToml === packageJson && cargoToml === tauriConf;
  return { cargoToml, packageJson, tauriConf, aligned };
}

function readWorkspaceCrates(workspaceVersion) {
  const cargoRaw = fs.readFileSync(CARGO_TOML, "utf8");
  const membersMatch = cargoRaw.match(/members\s*=\s*\[([\s\S]*?)\]/);
  if (!membersMatch) return [];
  const members = Array.from(membersMatch[1].matchAll(/"([^"]+)"/g)).map((m) => m[1]);
  return members.map((relPath) => {
    const manifestPath = path.join(ROOT, relPath, "Cargo.toml");
    let name = path.basename(relPath);
    let description = "";
    let version = workspaceVersion;
    if (fs.existsSync(manifestPath)) {
      const raw = fs.readFileSync(manifestPath, "utf8");
      const n = raw.match(/\n?name\s*=\s*"([^"]+)"/);
      const d = raw.match(/\ndescription\s*=\s*"([^"]+)"/);
      const v = raw.match(/\nversion\s*=\s*"([^"]+)"/);
      if (n) name = n[1];
      if (d) description = d[1];
      if (v) version = v[1];
    }
    return { name, relPath, version, description };
  });
}

function readSchemaContracts() {
  const schemas = [];
  if (fs.existsSync(VERSION_RS)) {
    const raw = fs.readFileSync(VERSION_RS, "utf8");
    const matches = raw.matchAll(/pub const ([A-Z0-9_]+):\s*(u\d+)\s*=\s*(\d+);/g);
    for (const m of matches) {
      schemas.push({ name: m[1], type: m[2], version: Number(m[3]), source: "crates/ark-types/src/version.rs" });
    }
  }
  if (fs.existsSync(MICRO_RS)) {
    const raw = fs.readFileSync(MICRO_RS, "utf8");
    const m = raw.match(/pub const MICRO_FORMAT_VERSION:\s*(u\d+)\s*=\s*(\d+);/);
    if (m) {
      schemas.push({ name: "MICRO_FORMAT_VERSION", type: m[1], version: Number(m[2]), source: "crates/ark-micro/src/lib.rs" });
    }
  }
  return schemas;
}

function readGitState() {
  const branch = safeExec("git", ["rev-parse", "--abbrev-ref", "HEAD"]) || "unknown";
  const commit = safeExec("git", ["rev-parse", "--short=7", "HEAD"]) || "unknown";
  const statusShort = safeExec("git", ["status", "-sb"]);
  const statusLines = statusShort ? statusShort.split(/\r?\n/) : [];
  const trackingLine = statusLines[0] ?? "";
  const dirtyFiles = statusLines.slice(1).filter(Boolean);
  const branches = safeExec("git", ["branch", "--format=%(refname:short)"])
    .split(/\r?\n/)
    .filter(Boolean);
  const tags = safeExec("git", ["tag", "--sort=-creatordate"])
    .split(/\r?\n/)
    .filter(Boolean)
    .slice(0, 12);
  const recentCommits = safeExec("git", ["log", "-12", "--pretty=format:%h\t%ad\t%s", "--date=short"])
    .split(/\r?\n/)
    .filter(Boolean)
    .map((line) => {
      const [hash, date, ...msg] = line.split("\t");
      return { hash, date, message: msg.join("\t") };
    });

  return { branch, commit, trackingLine, dirtyFiles, branches, tags, recentCommits };
}

let cachedToolchain = null;
function readToolchain() {
  if (cachedToolchain) return cachedToolchain;
  cachedToolchain = {
    rustc: safeExec("rustc", ["--version"]) || "not found",
    cargo: safeExec("cargo", ["--version"]) || "not found",
    node: process.version,
    npm: safeExec(NPM_BIN, ["--version"]) || "not found",
  };
  return cachedToolchain;
}

// --- Whitelisted Task Runner (Live Streaming Output) ---

const TASKS = {
  version_check: {
    id: "version_check",
    label: "Version Lockstep Check",
    steps: [{ bin: process.execPath, args: [VERSION_SCRIPT, "status"], cwd: ROOT }],
  },
  svelte_check: {
    id: "svelte_check",
    label: "Svelte & TypeScript Check",
    steps: [{ bin: NPM_BIN, args: ["--prefix", "apps/ark-shell", "run", "check"], cwd: ROOT }],
  },
  vite_build: {
    id: "vite_build",
    label: "Vite Production Build",
    steps: [{ bin: NPM_BIN, args: ["--prefix", "apps/ark-shell", "run", "build"], cwd: ROOT }],
  },
  cargo_fmt: {
    id: "cargo_fmt",
    label: "Cargo Format Check",
    steps: [{ bin: "cargo", args: ["fmt", "--all", "--", "--check"], cwd: ROOT }],
  },
  cargo_clippy: {
    id: "cargo_clippy",
    label: "Cargo Clippy (-D warnings)",
    steps: [{ bin: "cargo", args: ["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"], cwd: ROOT }],
  },
  cargo_test: {
    id: "cargo_test",
    label: "Cargo Test (Workspace)",
    steps: [{ bin: "cargo", args: ["test", "--workspace"], cwd: ROOT }],
  },
  full_gate: {
    id: "full_gate",
    label: "Full Pre-Release Gate",
    steps: [
      { bin: process.execPath, args: [VERSION_SCRIPT, "status"], cwd: ROOT },
      { bin: NPM_BIN, args: ["--prefix", "apps/ark-shell", "run", "check"], cwd: ROOT },
      { bin: NPM_BIN, args: ["--prefix", "apps/ark-shell", "run", "build"], cwd: ROOT },
      { bin: "cargo", args: ["clippy", "--workspace", "--all-targets", "--", "-D", "warnings"], cwd: ROOT },
      { bin: "cargo", args: ["test", "--workspace"], cwd: ROOT },
    ],
  },
};

let activeProc = null;
const jobState = {
  running: false,
  taskId: null,
  label: null,
  startedAt: null,
  finishedAt: null,
  exitCode: null,
  output: "",
  history: [],
};

function appendJobLog(chunk) {
  jobState.output += chunk;
  if (jobState.output.length > 120_000) {
    jobState.output = jobState.output.slice(-100_000);
  }
}

function runTaskSteps(taskDef, stepIndex = 0) {
  if (stepIndex >= taskDef.steps.length) {
    finishJob(0);
    return;
  }
  const step = taskDef.steps[stepIndex];
  appendJobLog(`\n$ ${step.bin} ${step.args.join(" ")}\n`);

  const child = spawn(step.bin, step.args, {
    cwd: step.cwd,
    shell: IS_WIN && step.bin.endsWith(".cmd"),
    windowsHide: true,
    env: { ...process.env, FORCE_COLOR: "0" },
  });
  activeProc = child;

  child.stdout?.on("data", (d) => appendJobLog(d.toString("utf8")));
  child.stderr?.on("data", (d) => appendJobLog(d.toString("utf8")));
  child.on("error", (err) => {
    appendJobLog(`\n[spawn error] ${err.message}\n`);
    finishJob(1);
  });
  child.on("close", (code) => {
    activeProc = null;
    if (!jobState.running) return;
    if (code === 0) {
      runTaskSteps(taskDef, stepIndex + 1);
    } else {
      finishJob(code ?? 1);
    }
  });
}

function finishJob(exitCode) {
  jobState.running = false;
  jobState.exitCode = exitCode;
  jobState.finishedAt = Date.now();
  const durationSec = jobState.startedAt
    ? ((jobState.finishedAt - jobState.startedAt) / 1000).toFixed(1)
    : "0.0";
  jobState.history.unshift({
    taskId: jobState.taskId,
    label: jobState.label,
    exitCode,
    durationSec,
    at: new Date().toLocaleTimeString(),
  });
  jobState.history = jobState.history.slice(0, 12);
}

function startTask(taskId) {
  const def = TASKS[taskId];
  if (!def) throw new Error(`Unknown task "${taskId}"`);
  if (jobState.running) throw new Error(`Task "${jobState.label}" is already running. Stop it first.`);
  jobState.running = true;
  jobState.taskId = def.id;
  jobState.label = def.label;
  jobState.startedAt = Date.now();
  jobState.finishedAt = null;
  jobState.exitCode = null;
  jobState.output = `=== ${def.label} (${new Date().toLocaleTimeString()}) ===\n`;
  runTaskSteps(def, 0);
}

function stopActiveTask() {
  if (activeProc) {
    try {
      activeProc.kill();
    } catch {}
    activeProc = null;
  }
  if (jobState.running) {
    appendJobLog("\n[stopped by developer]\n");
    finishJob(130);
  }
}

function addChangelogEntry(section, entryText) {
  const validSections = new Set(["Added", "Changed", "Fixed", "Removed"]);
  if (!validSections.has(section)) throw new Error(`Invalid changelog section "${section}"`);
  const cleanEntry = String(entryText ?? "").trim().replace(/^-+\s*/, "");
  if (!cleanEntry) throw new Error("Changelog entry cannot be empty.");

  const raw = fs.readFileSync(CHANGELOG_MD, "utf8");
  const unIdx = raw.indexOf("## [Unreleased]");
  if (unIdx === -1) throw new Error("Missing ## [Unreleased] header in CHANGELOG.md");

  const nextReleaseIdx = raw.indexOf("\n## [", unIdx + 15);
  const unreleasedBlock =
    nextReleaseIdx === -1 ? raw.slice(unIdx) : raw.slice(unIdx, nextReleaseIdx);
  const rest = nextReleaseIdx === -1 ? "" : raw.slice(nextReleaseIdx);

  const secHeading = `### ${section}`;
  let nextBlock;
  if (unreleasedBlock.includes(secHeading)) {
    nextBlock = unreleasedBlock.replace(secHeading, `${secHeading}\n- ${cleanEntry}`);
  } else {
    nextBlock = unreleasedBlock.replace(
      "## [Unreleased]",
      `## [Unreleased]\n\n${secHeading}\n- ${cleanEntry}`,
    );
  }

  fs.writeFileSync(CHANGELOG_MD, `${nextBlock}${rest}`, "utf8");
}

function collectState() {
  const versions = readVersions();
  return {
    root: ROOT,
    versions,
    crates: readWorkspaceCrates(versions.cargoToml),
    schemas: readSchemaContracts(),
    git: readGitState(),
    changelog: fs.existsSync(CHANGELOG_MD) ? fs.readFileSync(CHANGELOG_MD, "utf8") : "",
    hasAssetsOverview: fs.existsSync(ASSETS_OVERVIEW),
    toolchain: readToolchain(),
    tasks: Object.values(TASKS).map((t) => ({ id: t.id, label: t.label })),
    job: {
      running: jobState.running,
      taskId: jobState.taskId,
      label: jobState.label,
      startedAt: jobState.startedAt,
      finishedAt: jobState.finishedAt,
      exitCode: jobState.exitCode,
      output: jobState.output,
      history: jobState.history,
    },
  };
}

function readJsonBody(req) {
  return new Promise((resolve, reject) => {
    let raw = "";
    req.on("data", (chunk) => {
      raw += chunk;
      if (raw.length > 1_000_000) reject(new Error("Payload too large"));
    });
    req.on("end", () => {
      try {
        resolve(raw ? JSON.parse(raw) : {});
      } catch (err) {
        reject(err);
      }
    });
    req.on("error", reject);
  });
}

function sendJson(res, status, payload) {
  const body = JSON.stringify(payload);
  res.writeHead(status, {
    "Content-Type": "application/json; charset=utf-8",
    "Cache-Control": "no-store",
  });
  res.end(body);
}

const DASHBOARD_HTML = `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>ARK · Developer Command Center</title>
  <style>
    :root {
      --bg: #151417;
      --elev: #1D1B20;
      --card: #242228;
      --ink: #F2EEE3;
      --muted: #A49E95;
      --line: #34313A;
      --line-strong: #4A4652;
      --accent: #EFEBD8;
      --accent-fg: #18161A;
      --ok: #4ADE80;
      --warn: #FBBF24;
      --err: #F87171;
      --mono: "JetBrains Mono", "Cascadia Code", Consolas, ui-monospace, monospace;
      --sans: -apple-system, BlinkMacSystemFont, "Segoe UI", Inter, system-ui, sans-serif;
    }
    [data-theme="paper"] {
      --bg: #EFEBD8;
      --elev: #F6F3E4;
      --card: #FAF8F0;
      --ink: #2A2428;
      --muted: #6E6568;
      --line: #D9D2B9;
      --line-strong: #BDB496;
      --accent: #2A2428;
      --accent-fg: #EFEBD8;
      --ok: #1F7A3A;
      --warn: #B45309;
      --err: #B91C1C;
    }
    * { box-sizing: border-box; }
    body {
      margin: 0;
      background: var(--bg);
      color: var(--ink);
      font: 13.5px/1.48 var(--sans);
      min-height: 100vh;
    }
    .topbar {
      position: sticky;
      top: 0;
      z-index: 20;
      display: flex;
      align-items: center;
      justify-content: space-between;
      gap: 12px;
      flex-wrap: wrap;
      padding: 12px 20px;
      background: var(--elev);
      border-bottom: 1px solid var(--line);
    }
    .brand { display: flex; align-items: center; gap: 11px; }
    .mark {
      width: 32px; height: 32px; border-radius: 8px;
      background: var(--accent); color: var(--accent-fg);
      display: grid; place-items: center; font-weight: 800; letter-spacing: .06em;
    }
    .brand h1 { margin: 0; font-size: 15px; letter-spacing: .04em; }
    .brand small { display: block; color: var(--muted); font-size: 11.5px; }
    .top-actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
    .shell {
      max-width: 1360px;
      margin: 0 auto;
      padding: 18px 20px 44px;
      display: grid;
      gap: 16px;
    }
    .kpi-grid {
      display: grid;
      grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
      gap: 12px;
    }
    .kpi {
      background: var(--elev);
      border: 1px solid var(--line);
      border-radius: 12px;
      padding: 14px 16px;
      display: grid;
      gap: 4px;
    }
    .kpi .lbl { font-size: 11px; text-transform: uppercase; letter-spacing: .08em; color: var(--muted); font-weight: 700; }
    .kpi .val { font-size: 20px; font-weight: 750; font-family: var(--mono); }
    .kpi .sub { font-size: 11.5px; color: var(--muted); }
    .main-grid {
      display: grid;
      grid-template-columns: 1.1fr 0.9fr;
      gap: 16px;
      align-items: start;
    }
    @media (max-width: 980px) { .main-grid { grid-template-columns: 1fr; } }
    .card {
      background: var(--elev);
      border: 1px solid var(--line);
      border-radius: 12px;
      padding: 16px 18px;
      display: grid;
      gap: 12px;
    }
    .card-head {
      display: flex; justify-content: space-between; align-items: center; gap: 10px; flex-wrap: wrap;
      border-bottom: 1px solid var(--line);
      padding-bottom: 9px;
    }
    .card-head h2 { margin: 0; font-size: 14.5px; letter-spacing: .01em; }
    .badge {
      display: inline-flex; align-items: center; gap: 5px;
      padding: 2px 8px; border-radius: 99px; font-size: 11px; font-weight: 700; font-family: var(--mono);
      border: 1px solid var(--line-strong); background: var(--card);
    }
    .badge.ok { color: var(--ok); border-color: var(--ok); }
    .badge.err { color: var(--err); border-color: var(--err); }
    .badge.warn { color: var(--warn); border-color: var(--warn); }
    button, input, select, textarea {
      font: inherit; color: inherit;
    }
    button {
      cursor: pointer;
      border: 1px solid var(--line-strong);
      background: var(--card);
      border-radius: 8px;
      padding: 6px 12px;
      font-weight: 600;
      font-size: 12.5px;
      transition: opacity .12s ease, border-color .12s ease;
    }
    button:hover:not(:disabled) { border-color: var(--ink); }
    button:disabled { opacity: .45; cursor: not-allowed; }
    button.primary { background: var(--accent); color: var(--accent-fg); border-color: var(--accent); }
    button.danger { color: var(--err); border-color: var(--err); }
    input, select, textarea {
      background: var(--card);
      border: 1px solid var(--line);
      border-radius: 8px;
      padding: 6px 10px;
      outline: none;
    }
    input:focus, select:focus, textarea:focus { border-color: var(--accent); }
    .row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
    .mono { font-family: var(--mono); }
    .manifest-table {
      width: 100%; border-collapse: collapse; font-size: 12.5px;
    }
    .manifest-table th, .manifest-table td {
      text-align: left; padding: 6px 8px; border-bottom: 1px solid var(--line);
    }
    .manifest-table th { color: var(--muted); font-size: 11px; text-transform: uppercase; letter-spacing: .06em; }
    .terminal {
      background: #0E0D10;
      color: #E7E3D8;
      border: 1px solid var(--line-strong);
      border-radius: 9px;
      padding: 12px;
      font-family: var(--mono);
      font-size: 12px;
      line-height: 1.5;
      height: 290px;
      overflow-y: auto;
      white-space: pre-wrap;
      word-break: break-word;
    }
    .pill-list { display: flex; flex-wrap: wrap; gap: 6px; }
    .commit-row {
      display: grid; grid-template-columns: 64px 86px 1fr; gap: 8px;
      font-size: 12px; padding: 4px 0; border-bottom: 1px dashed var(--line);
    }
    .crate-grid {
      display: grid; grid-template-columns: repeat(auto-fill, minmax(175px, 1fr)); gap: 7px;
    }
    .crate-chip {
      padding: 7px 9px; background: var(--card); border: 1px solid var(--line); border-radius: 8px;
      display: grid; gap: 2px;
    }
    .crate-chip strong { font-family: var(--mono); font-size: 12px; }
    .crate-chip span { font-size: 11px; color: var(--muted); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
    .toast {
      position: fixed; right: 20px; bottom: 18px;
      background: var(--accent); color: var(--accent-fg);
      padding: 9px 14px; border-radius: 8px; font-weight: 650; font-size: 12.5px;
      box-shadow: 0 12px 30px rgba(0,0,0,.35);
      display: none; z-index: 40;
    }
  </style>
</head>
<body>
  <header class="topbar">
    <div class="brand">
      <div class="mark">ARK</div>
      <div>
        <h1>Developer Command Center</h1>
        <small id="repo-root">Loading workspace…</small>
      </div>
    </div>
    <div class="top-actions">
      <a id="assets-link" href="/assets/overview.html" target="_blank" style="text-decoration:none">
        <button type="button">Assets Gallery</button>
      </a>
      <button type="button" onclick="toggleTheme()">Light / Dark</button>
      <button type="button" class="primary" onclick="refreshState(true)">Refresh Now</button>
    </div>
  </header>

  <main class="shell">
    <section class="kpi-grid">
      <div class="kpi">
        <span class="lbl">Lockstep SemVer</span>
        <span class="val" id="kpi-ver">—</span>
        <span class="sub" id="kpi-align">Checking manifests…</span>
      </div>
      <div class="kpi">
        <span class="lbl">Active Git Branch</span>
        <span class="val" id="kpi-branch">—</span>
        <span class="sub" id="kpi-git">—</span>
      </div>
      <div class="kpi">
        <span class="lbl">Workspace Crates &amp; Schemas</span>
        <span class="val" id="kpi-crates">—</span>
        <span class="sub" id="kpi-schemas">—</span>
      </div>
      <div class="kpi">
        <span class="lbl">Toolchain</span>
        <span class="val" style="font-size:14px" id="kpi-rust">—</span>
        <span class="sub" id="kpi-node">—</span>
      </div>
    </section>

    <div class="main-grid">
      <div style="display:grid;gap:16px">
        <section class="card">
          <div class="card-head">
            <h2>1. Version &amp; Release Control (Single Source of Truth)</h2>
            <span id="align-badge" class="badge">CHECKING</span>
          </div>

          <table class="manifest-table">
            <thead><tr><th>Manifest</th><th>Version</th><th>Role</th></tr></thead>
            <tbody id="manifest-tbody"></tbody>
          </table>

          <div class="row">
            <button type="button" onclick="bumpVersion('patch')">+ Patch</button>
            <button type="button" onclick="bumpVersion('minor')">+ Minor</button>
            <button type="button" onclick="bumpVersion('major')">+ Major</button>
            <input id="custom-ver" class="mono" placeholder="e.g. 0.2.0 or 0.2.0-rc.1" style="flex:1;min-width:165px" />
            <button type="button" class="primary" onclick="setCustomVersion()">Set Version</button>
          </div>

          <label class="row" style="font-size:12px;color:var(--muted);cursor:pointer">
            <input id="stamp-release" type="checkbox" />
            <span>Also stamp today's date in <code>CHANGELOG.md</code> (<code>--release</code>) when bumping/setting</span>
          </label>
        </section>

        <section class="card">
          <div class="card-head">
            <h2>2. Live Verification &amp; Build Runner</h2>
            <div class="row">
              <span id="job-badge" class="badge">IDLE</span>
              <button id="stop-btn" type="button" class="danger" onclick="stopTask()" disabled>Stop</button>
            </div>
          </div>

          <div class="row" id="task-buttons"></div>
          <div class="terminal" id="term-out">Click any check above to stream live output here…</div>
          <div class="pill-list" id="job-history"></div>
        </section>

        <section class="card">
          <div class="card-head">
            <h2>3. All 14 Workspace Crates &amp; 7 Data Schema Contracts</h2>
          </div>
          <div class="crate-grid" id="crate-grid"></div>
          <table class="manifest-table">
            <thead><tr><th>Schema / Format Constant</th><th>Version</th><th>Contract Source</th></tr></thead>
            <tbody id="schema-tbody"></tbody>
          </table>
        </section>
      </div>

      <div style="display:grid;gap:16px">
        <section class="card">
          <div class="card-head">
            <h2>4. Gitflow Status &amp; Release Tags</h2>
            <span id="dirty-badge" class="badge">CLEAN</span>
          </div>
          <div class="mono" style="font-size:12px;color:var(--muted)" id="git-tracking"></div>
          <div id="dirty-list" class="mono" style="font-size:11.5px;color:var(--warn)"></div>

          <div>
            <div style="font-size:11px;text-transform:uppercase;color:var(--muted);font-weight:700;margin-bottom:5px">Release Tags</div>
            <div class="pill-list" id="tag-list"></div>
          </div>

          <div>
            <div style="font-size:11px;text-transform:uppercase;color:var(--muted);font-weight:700;margin-bottom:5px">Recent Commits</div>
            <div id="commit-list"></div>
          </div>
        </section>

        <section class="card">
          <div class="card-head">
            <h2>5. Quick CHANGELOG.md Manager</h2>
          </div>
          <div class="row">
            <select id="cl-sec">
              <option value="Added">Added</option>
              <option value="Changed">Changed</option>
              <option value="Fixed">Fixed</option>
              <option value="Removed">Removed</option>
            </select>
            <input id="cl-entry" placeholder="Describe shipped change for [Unreleased]…" style="flex:1;min-width:180px" />
            <button type="button" class="primary" onclick="addChangelog()">Add Entry</button>
          </div>
          <textarea id="cl-preview" class="mono" rows="15" readonly style="width:100%;font-size:11.5px;line-height:1.5;resize:vertical"></textarea>
        </section>
      </div>
    </div>
  </main>

  <div class="toast" id="toast"></div>

  <script>
    let currentState = null;
    let pollTimer = null;

    function esc(s) {
      return String(s ?? "").replace(/&/g,"&amp;").replace(/</g,"&lt;").replace(/>/g,"&gt;");
    }

    function showToast(msg) {
      const el = document.getElementById("toast");
      el.textContent = msg;
      el.style.display = "block";
      setTimeout(() => { if (el.textContent === msg) el.style.display = "none"; }, 2600);
    }

    function toggleTheme() {
      const next = document.documentElement.dataset.theme === "paper" ? "" : "paper";
      document.documentElement.dataset.theme = next;
      try { localStorage.setItem("ark.devcenter.theme", next); } catch {}
    }
    try {
      const saved = localStorage.getItem("ark.devcenter.theme");
      if (saved) document.documentElement.dataset.theme = saved;
    } catch {}

    function render(st) {
      currentState = st;
      document.getElementById("repo-root").textContent = st.root;
      document.getElementById("assets-link").style.display = st.hasAssetsOverview ? "inline-block" : "none";

      document.getElementById("kpi-ver").textContent = "v" + st.versions.cargoToml;
      document.getElementById("kpi-align").textContent = st.versions.aligned ? "All manifests aligned ✓" : "Version drift detected ✗";
      document.getElementById("kpi-branch").textContent = st.git.branch;
      document.getElementById("kpi-git").textContent = "HEAD " + st.git.commit + " · " + st.git.dirtyFiles.length + " modified";
      document.getElementById("kpi-crates").textContent = st.crates.length + " crates / " + st.schemas.length + " schemas";
      document.getElementById("kpi-schemas").textContent = "Lockstep Rust workspace + data contracts";
      document.getElementById("kpi-rust").textContent = st.toolchain.rustc;
      document.getElementById("kpi-node").textContent = "Node " + st.toolchain.node + " · npm " + st.toolchain.npm;

      const alignBadge = document.getElementById("align-badge");
      alignBadge.textContent = st.versions.aligned ? "ALIGNED ✓" : "DRIFT ✗";
      alignBadge.className = "badge " + (st.versions.aligned ? "ok" : "err");

      document.getElementById("manifest-tbody").innerHTML = [
        ["Cargo.toml [workspace.package]", st.versions.cargoToml, "Source of truth for all 14 Rust crates"],
        ["apps/ark-shell/package.json", st.versions.packageJson, "Svelte 5 / Vite frontend shell"],
        ["apps/ark-shell/src-tauri/tauri.conf.json", st.versions.tauriConf, "Tauri v2 desktop & mobile bundler"],
      ].map(([f, v, r]) => "<tr><td class='mono'>" + esc(f) + "</td><td class='mono'><b>" + esc(v) + "</b></td><td style='color:var(--muted)'>" + esc(r) + "</td></tr>").join("");

      document.getElementById("crate-grid").innerHTML = st.crates.map((c) =>
        "<div class='crate-chip' title='" + esc(c.relPath) + "'><strong>" + esc(c.name) + "</strong><span>v" + esc(c.version) + (c.description ? " · " + esc(c.description) : "") + "</span></div>"
      ).join("");

      document.getElementById("schema-tbody").innerHTML = st.schemas.map((s) =>
        "<tr><td class='mono'>" + esc(s.name) + "</td><td class='mono'><b>v" + esc(s.version) + "</b> (" + esc(s.type) + ")</td><td class='mono' style='color:var(--muted)'>" + esc(s.source) + "</td></tr>"
      ).join("");

      const dirtyBadge = document.getElementById("dirty-badge");
      dirtyBadge.textContent = st.git.dirtyFiles.length === 0 ? "CLEAN ✓" : st.git.dirtyFiles.length + " CHANGED";
      dirtyBadge.className = "badge " + (st.git.dirtyFiles.length === 0 ? "ok" : "warn");
      document.getElementById("git-tracking").textContent = st.git.trackingLine;
      document.getElementById("dirty-list").innerHTML = st.git.dirtyFiles.length
        ? st.git.dirtyFiles.map(esc).join("<br/>")
        : "<span style='color:var(--ok)'>Working tree clean.</span>";

      document.getElementById("tag-list").innerHTML = st.git.tags.length
        ? st.git.tags.map((t) => "<span class='badge'>" + esc(t) + "</span>").join("")
        : "<span style='color:var(--muted)'>No tags yet</span>";

      document.getElementById("commit-list").innerHTML = st.git.recentCommits.map((c) =>
        "<div class='commit-row'><span class='mono' style='color:var(--accent)'>" + esc(c.hash) + "</span><span class='mono' style='color:var(--muted)'>" + esc(c.date) + "</span><span>" + esc(c.message) + "</span></div>"
      ).join("");

      document.getElementById("cl-preview").value = st.changelog;

      document.getElementById("task-buttons").innerHTML = st.tasks.map((t) =>
        "<button type='button' " + (st.job.running ? "disabled " : "") + (t.id === "full_gate" ? "class='primary' " : "") + "onclick=\\"runTask('" + t.id + "')\\">" + esc(t.label) + "</button>"
      ).join("");

      const jobBadge = document.getElementById("job-badge");
      const stopBtn = document.getElementById("stop-btn");
      stopBtn.disabled = !st.job.running;
      if (st.job.running) {
        jobBadge.textContent = "RUNNING: " + st.job.label;
        jobBadge.className = "badge warn";
      } else if (st.job.exitCode === 0) {
        jobBadge.textContent = "PASS ✓ · " + st.job.label;
        jobBadge.className = "badge ok";
      } else if (st.job.exitCode !== null) {
        jobBadge.textContent = "FAIL (" + st.job.exitCode + ") · " + st.job.label;
        jobBadge.className = "badge err";
      } else {
        jobBadge.textContent = "IDLE";
        jobBadge.className = "badge";
      }

      const term = document.getElementById("term-out");
      if (st.job.output) {
        const atBottom = term.scrollHeight - term.scrollTop - term.clientHeight < 40;
        term.textContent = st.job.output;
        if (atBottom || st.job.running) term.scrollTop = term.scrollHeight;
      }

      document.getElementById("job-history").innerHTML = st.job.history.map((h) =>
        "<span class='badge " + (h.exitCode === 0 ? "ok" : "err") + "'>" + esc(h.label) + " · " + esc(h.durationSec) + "s</span>"
      ).join("");
    }

    async function refreshState(toastIt = false) {
      try {
        const res = await fetch("/api/state");
        const st = await res.json();
        render(st);
        if (toastIt) showToast("Refreshed workspace state");
      } catch (err) {
        showToast("Server disconnected: " + err.message);
      }
    }

    async function bumpVersion(level) {
      const release = document.getElementById("stamp-release").checked;
      const res = await fetch("/api/version", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ action: "bump", target: level, release }),
      });
      const data = await res.json();
      if (!res.ok) return showToast("Error: " + data.error);
      showToast(data.message || "Version bumped!");
      await refreshState();
    }

    async function setCustomVersion() {
      const target = document.getElementById("custom-ver").value.trim();
      if (!target) return showToast("Enter a SemVer version first (e.g. 0.2.0)");
      const release = document.getElementById("stamp-release").checked;
      const res = await fetch("/api/version", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ action: "set", target, release }),
      });
      const data = await res.json();
      if (!res.ok) return showToast("Error: " + data.error);
      document.getElementById("custom-ver").value = "";
      showToast(data.message || "Version updated!");
      await refreshState();
    }

    async function runTask(taskId) {
      const res = await fetch("/api/task/run", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ taskId }),
      });
      const data = await res.json();
      if (!res.ok) return showToast("Error: " + data.error);
      await refreshState();
    }

    async function stopTask() {
      await fetch("/api/task/stop", { method: "POST" });
      showToast("Stopped running task");
      await refreshState();
    }

    async function addChangelog() {
      const section = document.getElementById("cl-sec").value;
      const entry = document.getElementById("cl-entry").value.trim();
      if (!entry) return showToast("Write a changelog entry first");
      const res = await fetch("/api/changelog/add", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ section, entry }),
      });
      const data = await res.json();
      if (!res.ok) return showToast("Error: " + data.error);
      document.getElementById("cl-entry").value = "";
      showToast("Added entry to CHANGELOG.md [Unreleased]");
      await refreshState();
    }

    refreshState();
    pollTimer = setInterval(() => {
      if (currentState?.job?.running) refreshState();
    }, 900);
  </script>
</body>
</html>`;

const server = http.createServer(async (req, res) => {
  try {
    const url = new URL(req.url ?? "/", "http://127.0.0.1");
    if (req.method === "GET" && url.pathname === "/") {
      res.writeHead(200, { "Content-Type": "text/html; charset=utf-8", "Cache-Control": "no-store" });
      res.end(DASHBOARD_HTML);
      return;
    }

    if (req.method === "GET" && url.pathname.startsWith("/assets/")) {
      const rel = url.pathname.slice(1);
      const target = path.resolve(ROOT, rel);
      if (!target.startsWith(path.join(ROOT, "assets")) || !fs.existsSync(target)) {
        res.writeHead(404);
        res.end("Not found");
        return;
      }
      const ext = path.extname(target).toLowerCase();
      const mime =
        ext === ".html"
          ? "text/html; charset=utf-8"
          : ext === ".svg"
            ? "image/svg+xml"
            : ext === ".png"
              ? "image/png"
              : ext === ".json"
                ? "application/json; charset=utf-8"
                : "application/octet-stream";
      res.writeHead(200, { "Content-Type": mime });
      fs.createReadStream(target).pipe(res);
      return;
    }

    if (req.method === "GET" && url.pathname === "/api/state") {
      sendJson(res, 200, collectState());
      return;
    }

    if (req.method === "POST" && url.pathname === "/api/version") {
      const body = await readJsonBody(req);
      const action = body.action === "set" ? "set" : "bump";
      const target = String(body.target ?? "patch").trim();
      const args = [VERSION_SCRIPT, action, target];
      if (body.release) args.push("--release");
      const out = execFileSync(process.execPath, args, {
        cwd: ROOT,
        encoding: "utf8",
        windowsHide: true,
      });
      sendJson(res, 200, { ok: true, message: out.split(/\r?\n/)[0] || "Updated version" });
      return;
    }

    if (req.method === "POST" && url.pathname === "/api/changelog/add") {
      const body = await readJsonBody(req);
      addChangelogEntry(body.section, body.entry);
      sendJson(res, 200, { ok: true });
      return;
    }

    if (req.method === "POST" && url.pathname === "/api/task/run") {
      const body = await readJsonBody(req);
      startTask(String(body.taskId ?? ""));
      sendJson(res, 200, { ok: true });
      return;
    }

    if (req.method === "POST" && url.pathname === "/api/task/stop") {
      stopActiveTask();
      sendJson(res, 200, { ok: true });
      return;
    }

    sendJson(res, 404, { error: "Not found" });
  } catch (err) {
    sendJson(res, 400, { error: err instanceof Error ? err.message : String(err) });
  }
});

const noOpen = process.argv.includes("--no-open");
const portArgIdx = process.argv.indexOf("--port");
const startPort =
  portArgIdx !== -1 && process.argv[portArgIdx + 1]
    ? Number(process.argv[portArgIdx + 1])
    : Number(process.env.ARK_DEV_PORT || 4310);

function openBrowser(url) {
  if (noOpen) return;
  try {
    if (IS_WIN) {
      spawn("cmd", ["/c", "start", "", url], { detached: true, stdio: "ignore", windowsHide: true }).unref();
    } else if (process.platform === "darwin") {
      spawn("open", [url], { detached: true, stdio: "ignore" }).unref();
    } else {
      spawn("xdg-open", [url], { detached: true, stdio: "ignore" }).unref();
    }
  } catch {}
}

function listenWithFallback(port) {
  server.once("error", (err) => {
    if (err.code === "EADDRINUSE" && port < startPort + 20) {
      listenWithFallback(port + 1);
    } else {
      console.error(err);
      process.exit(1);
    }
  });
  server.listen(port, "127.0.0.1", () => {
    const url = `http://127.0.0.1:${port}`;
    console.log(`\n  ARK Developer Command Center → ${url}`);
    console.log(`  Press Ctrl+C to stop.\n`);
    openBrowser(url);
  });
}

listenWithFallback(startPort);
