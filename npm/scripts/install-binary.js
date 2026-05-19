#!/usr/bin/env node
// Download the codegraph release binary matching this platform and stash it
// under `bin/`. Idempotent — re-run on every `npm install`.
//
// Triple selection mirrors the GitHub Actions release matrix
// (codegraph-rs/.github/workflows/ci.yml::release-build):
//   x86_64-pc-windows-msvc    → win32-x64
//   x86_64-apple-darwin       → darwin-x64
//   aarch64-apple-darwin      → darwin-arm64
//   x86_64-unknown-linux-gnu  → linux-x64
//   aarch64-unknown-linux-gnu → linux-arm64

const fs = require("fs");
const path = require("path");
const https = require("https");

const VERSION = require("../package.json").version;
const RELEASE_BASE = `https://github.com/peterctwang/codegraph-rust/releases/download/v${VERSION}`;

const TARGETS = {
  "darwin-x64":   "x86_64-apple-darwin",
  "darwin-arm64": "aarch64-apple-darwin",
  "linux-x64":    "x86_64-unknown-linux-gnu",
  "linux-arm64":  "aarch64-unknown-linux-gnu",
  "win32-x64":    "x86_64-pc-windows-msvc",
};

function resolveTarget() {
  const key = `${process.platform}-${process.arch}`;
  const triple = TARGETS[key];
  if (!triple) {
    throw new Error(`Unsupported platform: ${key}. Supported: ${Object.keys(TARGETS).join(", ")}`);
  }
  return { triple, isWindows: process.platform === "win32" };
}

function destPath(isWindows) {
  const binDir = path.join(__dirname, "..", "bin");
  fs.mkdirSync(binDir, { recursive: true });
  return path.join(binDir, isWindows ? "codegraph.exe" : "codegraph");
}

function download(url, dest) {
  return new Promise((resolve, reject) => {
    const file = fs.createWriteStream(dest);
    https
      .get(url, (res) => {
        if (res.statusCode >= 300 && res.statusCode < 400 && res.headers.location) {
          file.close();
          fs.unlinkSync(dest);
          return resolve(download(res.headers.location, dest));
        }
        if (res.statusCode !== 200) {
          file.close();
          fs.unlinkSync(dest);
          return reject(new Error(`HTTP ${res.statusCode} from ${url}`));
        }
        res.pipe(file);
        file.on("finish", () => file.close(resolve));
      })
      .on("error", (err) => {
        file.close();
        try { fs.unlinkSync(dest); } catch {}
        reject(err);
      });
  });
}

async function main() {
  const checkOnly = process.argv.includes("--check");
  const { triple, isWindows } = resolveTarget();
  const target = destPath(isWindows);

  if (fs.existsSync(target) && !checkOnly) {
    console.log(`codegraph binary already present at ${target}`);
    return;
  }
  if (checkOnly) {
    if (!fs.existsSync(target)) {
      console.error(`codegraph binary missing at ${target}`);
      process.exit(1);
    }
    console.log(`OK: ${target}`);
    return;
  }

  const ext = isWindows ? ".exe" : "";
  const url = `${RELEASE_BASE}/codegraph-${triple}${ext}`;
  console.log(`Downloading ${url} → ${target}`);
  await download(url, target);
  if (!isWindows) fs.chmodSync(target, 0o755);
  console.log("Done.");
}

main().catch((err) => {
  console.error(`codegraph postinstall failed: ${err.message}`);
  process.exit(1);
});
