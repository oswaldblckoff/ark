#!/usr/bin/env node
import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(__dirname, "..");

const CARGO_TOML = path.join(ROOT, "Cargo.toml");
const CARGO_LOCK = path.join(ROOT, "Cargo.lock");
const PACKAGE_JSON = path.join(ROOT, "apps", "ark-shell", "package.json");
const TAURI_CONF = path.join(ROOT, "apps", "ark-shell", "src-tauri", "tauri.conf.json");
const CHANGELOG = path.join(ROOT, "CHANGELOG.md");

const INTERNAL_CRATES = new Set([
  "ark-shell",
  "ark-types",
  "ark-micro",
  "ark-vfs",
  "ark-formats",
  "ark-packages",
  "ark-search",
  "ark-graph",
  "ark-maps",
  "ark-vault",
  "ark-learn",
  "ark-toolbox",
  "ark-porter",
  "ark-core",
]);

const SEMVER_RE = /^(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?$/;

function parseSemVer(raw) {
  const clean = String(raw).trim().replace(/^v/, "");
  const m = clean.match(SEMVER_RE);
  if (!m) {
    throw new Error(`Invalid SemVer "${raw}". Expected MAJOR.MINOR.PATCH (e.g. 0.2.0 or 0.2.0-rc.1).`);
  }
  return {
    major: Number(m[1]),
    minor: Number(m[2]),
    patch: Number(m[3]),
    pre: m[4] ?? null,
    formatted: `${Number(m[1])}.${Number(m[2])}.${Number(m[3])}${m[4] ? `-${m[4]}` : ""}`,
  };
}

function readCurrentVersions() {
  const cargoRaw = fs.readFileSync(CARGO_TOML, "utf8");
  const wsMatch = cargoRaw.match(/\[workspace\.package\][\s\S]*?\nversion\s*=\s*"([^"]+)"/);
  if (!wsMatch) throw new Error("Could not locate [workspace.package] version in Cargo.toml");

  const pkgJson = JSON.parse(fs.readFileSync(PACKAGE_JSON, "utf8"));
  const tauriJson = JSON.parse(fs.readFileSync(TAURI_CONF, "utf8"));

  return {
    cargoToml: wsMatch[1],
    packageJson: pkgJson.version,
    tauriConf: tauriJson.version,
  };
}

function updateCargoLock(nextVersion) {
  if (!fs.existsSync(CARGO_LOCK)) return 0;
  const raw = fs.readFileSync(CARGO_LOCK, "utf8");
  let count = 0;
  const updated = raw.replace(
    /(\[\[package\]\]\r?\nname = "([^"]+)"\r?\nversion = )"([^"]+)"/g,
    (full, prefix, name) => {
      if (INTERNAL_CRATES.has(name)) {
        count += 1;
        return `${prefix}"${nextVersion}"`;
      }
      return full;
    },
  );
  fs.writeFileSync(CARGO_LOCK, updated, "utf8");
  return count;
}

function stampChangelogRelease(nextVersion) {
  if (!fs.existsSync(CHANGELOG)) return false;
  const raw = fs.readFileSync(CHANGELOG, "utf8");
  const headerNeedle = "## [Unreleased]";
  if (!raw.includes(headerNeedle) || raw.includes(`## [${nextVersion}]`)) {
    return false;
  }
  const today = new Date().toISOString().slice(0, 10);
  const replaced = raw.replace(
    headerNeedle,
    `## [Unreleased]\n\n## [${nextVersion}] - ${today}`,
  );
  fs.writeFileSync(CHANGELOG, replaced, "utf8");
  return true;
}

function writeAllVersions(nextVersion, stampChangelog) {
  const cargoRaw = fs.readFileSync(CARGO_TOML, "utf8");
  const nextCargo = cargoRaw.replace(
    /(\[workspace\.package\][\s\S]*?\nversion\s*=\s*)"[^"]+"/,
    `$1"${nextVersion}"`,
  );
  fs.writeFileSync(CARGO_TOML, nextCargo, "utf8");

  const pkgRaw = JSON.parse(fs.readFileSync(PACKAGE_JSON, "utf8"));
  pkgRaw.version = nextVersion;
  fs.writeFileSync(PACKAGE_JSON, `${JSON.stringify(pkgRaw, null, 2)}\n`, "utf8");

  const tauriRaw = JSON.parse(fs.readFileSync(TAURI_CONF, "utf8"));
  tauriRaw.version = nextVersion;
  fs.writeFileSync(TAURI_CONF, `${JSON.stringify(tauriRaw, null, 2)}\n`, "utf8");

  const lockUpdated = updateCargoLock(nextVersion);
  const changelogStamped = stampChangelog ? stampChangelogRelease(nextVersion) : false;

  console.log(`✓ Synchronized ARK workspace version → v${nextVersion}`);
  console.log(`  • Cargo.toml [workspace.package] : ${nextVersion}`);
  console.log(`  • Cargo.lock internal crates     : ${lockUpdated} crate(s)`);
  console.log(`  • apps/ark-shell/package.json    : ${nextVersion}`);
  console.log(`  • src-tauri/tauri.conf.json      : ${nextVersion}`);
  if (changelogStamped) {
    console.log(`  • CHANGELOG.md                   : stamped [${nextVersion}]`);
  }
}

const args = process.argv.slice(2);
const cmd = args[0] ?? "status";
const isReleaseFlag = args.includes("--release");

if (cmd === "status" || cmd === "check") {
  const cur = readCurrentVersions();
  const aligned = cur.cargoToml === cur.packageJson && cur.cargoToml === cur.tauriConf;
  console.log(`ARK Lockstep Version Status: ${aligned ? "ALIGNED ✓" : "DRIFT DETECTED ✗"}`);
  console.log(`  • Cargo.toml (14 crates)      : ${cur.cargoToml}`);
  console.log(`  • apps/ark-shell/package.json : ${cur.packageJson}`);
  console.log(`  • src-tauri/tauri.conf.json   : ${cur.tauriConf}`);
  if (!aligned) process.exit(1);
} else if (cmd === "set") {
  const target = args[1];
  if (!target) {
    console.error("Usage: node scripts/version.mjs set <MAJOR.MINOR.PATCH> [--release]");
    process.exit(1);
  }
  const parsed = parseSemVer(target);
  writeAllVersions(parsed.formatted, isReleaseFlag);
} else if (cmd === "bump") {
  const level = args[1] ?? "patch";
  const cur = parseSemVer(readCurrentVersions().cargoToml);
  let next;
  if (level === "major") {
    next = `${cur.major + 1}.0.0`;
  } else if (level === "minor") {
    next = `${cur.major}.${cur.minor + 1}.0`;
  } else if (level === "patch") {
    next = cur.pre ? `${cur.major}.${cur.minor}.${cur.patch}` : `${cur.major}.${cur.minor}.${cur.patch + 1}`;
  } else {
    next = parseSemVer(level).formatted;
  }
  writeAllVersions(next, isReleaseFlag);
} else {
  console.error("Commands: status | check | set <X.Y.Z> [--release] | bump <patch|minor|major> [--release]");
  process.exit(1);
}
