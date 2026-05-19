# @colbymchenry/codegraph

npm shim for the Rust `codegraph` binary. On install, downloads the
matching native binary for your platform from GitHub Releases. Forwards
all CLI invocations to it.

## Install

```bash
npm i -g @colbymchenry/codegraph
codegraph init
codegraph index
codegraph serve   # MCP server over stdio
```

## Private-repo install

If the upstream GitHub repo is private, set a Personal Access Token (with
at least `repo` scope) before running `npm install`:

```bash
# bash / zsh
export GITHUB_TOKEN=ghp_XXXXXXXXXXXX
npm i -g @colbymchenry/codegraph
```

```powershell
# PowerShell
$env:GITHUB_TOKEN = "ghp_XXXXXXXXXXXX"
npm i -g @colbymchenry/codegraph
```

`GH_TOKEN` is also accepted. The token is sent only to `github.com` /
`api.github.com`; the S3 redirect target is fetched anonymously.

## Platforms

| Platform | Triple |
|:---------|:-------|
| macOS Intel | `x86_64-apple-darwin` |
| macOS Apple Silicon | `aarch64-apple-darwin` |
| Linux x86_64 | `x86_64-unknown-linux-gnu` |
| Linux arm64 | `aarch64-unknown-linux-gnu` |
| Windows x86_64 | `x86_64-pc-windows-msvc` |

If you need a target not listed above, build from source:

```bash
git clone https://github.com/peterctwang/codegraph-rust
cd codegraph/codegraph-rs
cargo install --path crates/codegraph-cli
```
