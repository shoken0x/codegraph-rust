#!/usr/bin/env node
// Download the codegraph release binary matching this platform and stash it
// under `bin/`. Idempotent — re-run on every `npm install`.
//
// Works for both public and private GitHub repos:
//
//   * Public repo: anonymous download works out of the box.
//   * Private repo: set `GITHUB_TOKEN` (or `GH_TOKEN`) in the environment.
//     The script will add `Authorization: Bearer <token>` to the GitHub
//     request; the token is NOT forwarded on the S3 redirect (S3 has its
//     own pre-signed query string).
//
// If the download fails for any reason, the script prints a build-from-source
// fallback and exits 1 — `npm install` fails loudly rather than leaving a
// broken `bin/codegraph` behind.
//
// Triple selection mirrors the GitHub Actions release matrix
// (codegraph-rs/.github/workflows/release.yml::build):
//   x86_64-pc-windows-msvc    → win32-x64
//   x86_64-apple-darwin       → darwin-x64
//   aarch64-apple-darwin      → darwin-arm64
//   x86_64-unknown-linux-gnu  → linux-x64
//   aarch64-unknown-linux-gnu → linux-arm64

const fs = require("fs");
const path = require("path");
const https = require("https");
const { URL } = require("url");

const VERSION = require("../package.json").version;
// Public mirror — the postinstall must work for anyone running
// `npm install` without a GitHub token. Source repo is at
// peterctwang/codegraph-rust (private); peterctwang/codegraph-rust-public
// gets every release mirrored automatically by mirror-to-public.yml,
// so we always have a tokenless download URL here.
const REPO = "peterctwang/codegraph-rust-public";
const RELEASE_BASE = `https://github.com/${REPO}/releases/download/v${VERSION}`;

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
    throw new Error(
      `Unsupported platform: ${key}. Supported: ${Object.keys(TARGETS).join(", ")}`
    );
  }
  return { triple, isWindows: process.platform === "win32" };
}

function destPath(isWindows) {
  const binDir = path.join(__dirname, "..", "bin");
  fs.mkdirSync(binDir, { recursive: true });
  return path.join(binDir, isWindows ? "codegraph.exe" : "codegraph");
}

function authToken() {
  return process.env.GITHUB_TOKEN || process.env.GH_TOKEN || null;
}

// Recursive GET that:
//   - sends Authorization only to api.github.com or github.com (NOT to
//     redirects pointing at other hosts — S3 will 400 if it sees one).
//   - follows up to 5 redirects.
function fetch(urlStr, dest, hopsLeft = 5) {
  return new Promise((resolve, reject) => {
    const u = new URL(urlStr);
    const headers = {
      "User-Agent": "codegraph-npm-postinstall",
      Accept: "application/octet-stream",
    };
    const token = authToken();
    const isGithubHost = u.hostname === "github.com" || u.hostname === "api.github.com";
    if (token && isGithubHost) {
      headers.Authorization = `Bearer ${token}`;
    }

    const file = fs.createWriteStream(dest);
    https
      .get({ host: u.hostname, path: u.pathname + u.search, headers }, (res) => {
        // Redirect
        if (res.statusCode >= 300 && res.statusCode < 400 && res.headers.location) {
          file.close();
          fs.unlinkSync(dest);
          if (hopsLeft <= 0) return reject(new Error(`Too many redirects from ${urlStr}`));
          return resolve(fetch(res.headers.location, dest, hopsLeft - 1));
        }
        if (res.statusCode === 401 || res.statusCode === 404) {
          file.close();
          fs.unlinkSync(dest);
          const hint = token
            ? "Token rejected — does it have `repo` scope and access to this repository?"
            : "Repository may be private; set GITHUB_TOKEN to a PAT with `repo` scope.";
          return reject(new Error(`HTTP ${res.statusCode} from ${urlStr}\n${hint}`));
        }
        if (res.statusCode !== 200) {
          file.close();
          fs.unlinkSync(dest);
          return reject(new Error(`HTTP ${res.statusCode} from ${urlStr}`));
        }
        res.pipe(file);
        file.on("finish", () => file.close(resolve));
      })
      .on("error", (err) => {
        file.close();
        try { fs.unlinkSync(dest); } catch { /* ignore */ }
        reject(err);
      });
  });
}

function buildFromSourceHint() {
  return `
codegraph postinstall could not fetch the prebuilt binary.

You can still install codegraph by building it from source:

    git clone https://github.com/${REPO}
    cd codegraph-rust
    cargo install --path crates/codegraph-cli

If your repo is private and you want npm to fetch the binary, export a
GitHub Personal Access Token with at least \`repo\` scope first:

    export GITHUB_TOKEN=ghp_XXXXXXXXXXXX        # bash/zsh
    $env:GITHUB_TOKEN = "ghp_XXXXXXXXXXXX"      # PowerShell

and re-run \`npm install\`.
`;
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
  await fetch(url, target);
  if (!isWindows) fs.chmodSync(target, 0o755);
  console.log("Done.");
}

main().catch((err) => {
  console.error(`codegraph postinstall failed: ${err.message}`);
  console.error(buildFromSourceHint());
  process.exit(1);
});
