# codegraph quick-install bootstrap for Windows.
#
# Usage:
#   iwr https://github.com/peterctwang/codegraph-rust/raw/main/scripts/install.ps1 | iex
#
# What it does:
#   1. Detects your CPU architecture (x64 / arm64).
#   2. Downloads the matching codegraph release binary from GitHub.
#   3. Places it at $env:USERPROFILE\.codegraph\bin\codegraph-rust.exe
#   4. Adds that directory to your user PATH (idempotent).
#   5. Wires codegraph into Claude Code / Cursor / Codex / opencode by running
#      `codegraph install --location global`.
#
# Private-repo support: set $env:GITHUB_TOKEN to a PAT with `repo` scope
# before invoking. Required while the repo is private.

$ErrorActionPreference = "Stop"
$Owner   = "peterctwang"
$Repo    = "codegraph-rust"
$Version = if ($env:CODEGRAPH_VERSION) { $env:CODEGRAPH_VERSION } else { "latest" }

function Resolve-Target {
    $arch = $env:PROCESSOR_ARCHITECTURE
    switch ($arch) {
        "AMD64" { return "x86_64-pc-windows-msvc" }
        "ARM64" {
            Write-Warning "No Windows arm64 binary is published yet. The x64 build runs fine under emulation."
            return "x86_64-pc-windows-msvc"
        }
        default { throw "Unsupported Windows arch: $arch" }
    }
}

function Get-DownloadUrl([string]$Target) {
    if ($Version -eq "latest") {
        $apiUrl = "https://api.github.com/repos/$Owner/$Repo/releases/latest"
    } else {
        $apiUrl = "https://api.github.com/repos/$Owner/$Repo/releases/tags/$Version"
    }
    $headers = @{ "User-Agent" = "codegraph-installer"; "Accept" = "application/vnd.github+json" }
    if ($env:GITHUB_TOKEN) { $headers["Authorization"] = "Bearer $($env:GITHUB_TOKEN)" }
    $rel = Invoke-RestMethod -Uri $apiUrl -Headers $headers
    $asset = $rel.assets | Where-Object { $_.name -eq "codegraph-rust-$Target.exe" }
    if (-not $asset) { throw "No asset codegraph-rust-$Target.exe on release $($rel.tag_name)" }
    return @{ Url = $asset.url; Tag = $rel.tag_name }
}

function Download-Asset([string]$ApiUrl, [string]$Dest) {
    $headers = @{ "User-Agent" = "codegraph-installer"; "Accept" = "application/octet-stream" }
    if ($env:GITHUB_TOKEN) { $headers["Authorization"] = "Bearer $($env:GITHUB_TOKEN)" }
    Invoke-WebRequest -Uri $ApiUrl -Headers $headers -OutFile $Dest -MaximumRedirection 5
}

function Ensure-OnPath([string]$Dir) {
    $userPath = [Environment]::GetEnvironmentVariable("PATH", "User")
    if ($userPath -split ";" -contains $Dir) { return }
    $newPath = if ($userPath) { "$userPath;$Dir" } else { $Dir }
    [Environment]::SetEnvironmentVariable("PATH", $newPath, "User")
    $env:PATH = "$env:PATH;$Dir"
    Write-Host "Added $Dir to your user PATH. Open a new shell or reload your profile."
}

$target = Resolve-Target
Write-Host "Resolved target: $target"

$info = Get-DownloadUrl -Target $target
Write-Host "Downloading codegraph $($info.Tag)…"

$binDir = Join-Path $env:USERPROFILE ".codegraph\bin"
New-Item -ItemType Directory -Force -Path $binDir | Out-Null
$binPath = Join-Path $binDir "codegraph-rust.exe"

Download-Asset -ApiUrl $info.Url -Dest $binPath
Write-Host "Wrote $binPath"

Ensure-OnPath -Dir $binDir

Write-Host "Wiring MCP config into installed agents…"
& $binPath install --location global

Write-Host ""
Write-Host "codegraph $($info.Tag) is ready. Restart Claude Code / Cursor to pick up the MCP server."
Write-Host "Try:  codegraph init  &&  codegraph index  in any project."
