#!/usr/bin/env node
// Thin shim that exec's the downloaded native binary, forwarding all argv
// and the process's stdio. Lets `npx @colbymchenry/codegraph init` work
// identically to the Rust binary directly.

const path = require("path");
const { spawnSync } = require("child_process");

const isWindows = process.platform === "win32";
const exe = path.join(__dirname, isWindows ? "codegraph.exe" : "codegraph");

const result = spawnSync(exe, process.argv.slice(2), {
  stdio: "inherit",
});

if (result.error) {
  console.error(`codegraph: ${result.error.message}`);
  console.error("Try re-installing: npm i -g @colbymchenry/codegraph");
  process.exit(1);
}

process.exit(result.status ?? 0);
