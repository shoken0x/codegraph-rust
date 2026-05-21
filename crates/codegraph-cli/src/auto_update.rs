//! Background self-update for `codegraph-rust serve`.
//!
//! Lifecycle (Claude Desktop / Cursor / Codex / opencode context):
//!
//! 1. Claude Desktop spawns `codegraph-rust serve --path <project>`.
//! 2. `main()` first calls [`try_apply_pending_update`] — if a previous
//!    `serve` run downloaded a newer binary to `<exe>.pending`, we
//!    swap it in NOW (before the MCP server actually starts). On
//!    Windows this works because renaming the running `.exe` is
//!    allowed even though the file is locked for write — we move our
//!    own exe to `.old` first, then rename `.pending` → `.exe`. The
//!    currently-running process keeps its in-memory image (so the
//!    user's MCP session isn't disturbed); the next time Claude
//!    Desktop spawns the subprocess, it picks up the new binary.
//! 3. `cmd_serve` calls [`check_for_update_in_background`] which spins
//!    up a thread that hits the GitHub releases API, downloads the
//!    matching asset to `<exe>.pending`, and writes a notification to
//!    `<data_dir>/server.log`. The thread is fire-and-forget; we never
//!    block MCP startup on the network.
//!
//! Opt-out: set `CODEGRAPH_NO_AUTO_UPDATE=1` to disable both the check
//! AND the pending-apply (so a stale `.pending` on disk won't take
//! effect either). Useful for offline use, air-gapped environments,
//! or just users who want manual control.
//!
//! Repo to check: `peterctwang/codegraph-rust-public` (always public,
//! no token). Pinned to release-asset name format
//! `codegraph-rust-<triple>(.exe)?`.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Public repo whose `/releases/latest` we query. Mirror of the
/// (private) source repo; updated by `mirror-to-public.yml` on every
/// release tag.
const REPO: &str = "peterctwang/codegraph-rust-public";

/// Disable auto-update entirely. Honoured by both the check thread
/// and `try_apply_pending_update`. Set to any non-empty value.
const ENV_DISABLE: &str = "CODEGRAPH_NO_AUTO_UPDATE";

fn auto_update_disabled() -> bool {
    std::env::var_os(ENV_DISABLE)
        .map(|v| !v.is_empty())
        .unwrap_or(false)
}

/// Apply a downloaded `.pending` binary to take effect on this very
/// invocation. Called at the top of `main()`. No-ops when:
///
/// - The env var [`ENV_DISABLE`] is set
/// - `current_exe()` is unavailable
/// - No `.pending` file exists
/// - The rename dance fails (anti-virus, permissions, mid-flight
///   download — we just leave the staging file for next time)
///
/// Returns a short status string for logging; `None` means "nothing
/// to apply".
pub fn try_apply_pending_update() -> Option<String> {
    if auto_update_disabled() {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let pending = pending_path(&exe);
    if !pending.exists() {
        return None;
    }
    let old = old_path(&exe);
    // Best-effort cleanup of any leftover .old from a prior swap.
    let _ = std::fs::remove_file(&old);
    // Step 1: rename the running .exe out of the way. Windows allows
    // renaming a file that's currently mapped+executing.
    if std::fs::rename(&exe, &old).is_err() {
        return None;
    }
    // Step 2: rename .pending → .exe.
    if let Err(e) = std::fs::rename(&pending, &exe) {
        // Roll back so the next spawn still finds the old binary.
        let _ = std::fs::rename(&old, &exe);
        eprintln!("[update] apply failed during rename: {e}");
        return None;
    }
    // .old will linger; another startup will sweep it. Returning the
    // pending path lets the caller log where the swap came from.
    Some(format!(
        "applied pending update (was: {})",
        pending.display()
    ))
}

/// Spawn a background thread that hits the GitHub API, compares
/// versions, and downloads the matching asset to `<exe>.pending` when
/// a newer release exists. Fire-and-forget: the spawned thread never
/// blocks the caller, never panics, and silently drops the work on
/// network failure. Writes one line to `<data_dir>/server.log`
/// describing the outcome — both for success ("downloaded vX.Y.Z")
/// and for skipped checks ("up to date", "disabled").
pub fn check_for_update_in_background(data_dir: PathBuf) {
    if auto_update_disabled() {
        // One-line note to the log so users with diagnostics on can
        // see that the check is opted out.
        let _ = append_log(
            &data_dir,
            "[update] CODEGRAPH_NO_AUTO_UPDATE set — skipping check",
        );
        return;
    }
    std::thread::spawn(move || match do_check_and_download() {
        Ok(CheckResult::UpToDate(v)) => {
            let _ = append_log(&data_dir, &format!("[update] up to date ({v})"));
        }
        Ok(CheckResult::Downloaded { tag, path }) => {
            let msg = format!(
                "[update] downloaded {tag} to {} — next launch will apply",
                path.display()
            );
            eprintln!("{msg}");
            let _ = append_log(&data_dir, &msg);
        }
        Err(e) => {
            let _ = append_log(&data_dir, &format!("[update] check failed: {e}"));
        }
    });
}

#[derive(Debug)]
enum CheckResult {
    UpToDate(String),
    Downloaded { tag: String, path: PathBuf },
}

fn do_check_and_download() -> Result<CheckResult, String> {
    let api = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let resp = ureq::get(&api)
        .set("User-Agent", "codegraph-update-check")
        .timeout(Duration::from_secs(5))
        .call()
        .map_err(|e| format!("api: {e}"))?;
    let json: serde_json::Value = resp.into_json().map_err(|e| format!("api json: {e}"))?;
    let latest_tag = json
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or("api response missing tag_name")?
        .to_string();
    let current = env!("CARGO_PKG_VERSION");
    let latest_ver = latest_tag.strip_prefix('v').unwrap_or(&latest_tag);
    if !semver_less(current, latest_ver) {
        return Ok(CheckResult::UpToDate(latest_tag));
    }
    // Newer release. Find the asset for our platform.
    let target = current_target().ok_or("unsupported platform")?;
    let asset_name = if cfg!(windows) {
        format!("codegraph-rust-{target}.exe")
    } else {
        format!("codegraph-rust-{target}")
    };
    let url = json
        .get("assets")
        .and_then(|a| a.as_array())
        .and_then(|arr| {
            arr.iter()
                .find(|a| a.get("name").and_then(|n| n.as_str()) == Some(asset_name.as_str()))
        })
        .and_then(|a| a.get("browser_download_url"))
        .and_then(|u| u.as_str())
        .ok_or_else(|| format!("no asset named {asset_name} in latest release"))?;
    let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
    let pending = pending_path(&exe);
    // Download into a temp sibling then rename — avoids leaving a
    // partial file at `.pending` if the download is interrupted.
    let tmp = pending.with_extension("downloading");
    let _ = std::fs::remove_file(&tmp);
    let mut file = std::fs::File::create(&tmp).map_err(|e| format!("create staging: {e}"))?;
    let mut reader = ureq::get(url)
        .set("User-Agent", "codegraph-update-check")
        .timeout(Duration::from_secs(120))
        .call()
        .map_err(|e| format!("download: {e}"))?
        .into_reader();
    std::io::copy(&mut reader, &mut file).map_err(|e| format!("write: {e}"))?;
    file.sync_all().ok();
    drop(file);
    // Replace any prior .pending with the freshly-downloaded one.
    let _ = std::fs::remove_file(&pending);
    std::fs::rename(&tmp, &pending).map_err(|e| format!("rename to pending: {e}"))?;
    Ok(CheckResult::Downloaded {
        tag: latest_tag,
        path: pending,
    })
}

/// `<exe>.pending` — staging path for the next-launch binary.
fn pending_path(exe: &Path) -> PathBuf {
    add_suffix(exe, ".pending")
}

/// `<exe>.old` — where we move the running binary during apply.
fn old_path(exe: &Path) -> PathBuf {
    add_suffix(exe, ".old")
}

fn add_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path
        .file_name()
        .map(|f| f.to_string_lossy().to_string())
        .unwrap_or_else(|| "codegraph-rust".to_string());
    name.push_str(suffix);
    path.with_file_name(name)
}

/// Compile-time platform → release-asset triple.
fn current_target() -> Option<&'static str> {
    if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
        Some("x86_64-pc-windows-msvc")
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some("x86_64-apple-darwin")
    } else if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some("aarch64-apple-darwin")
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some("x86_64-unknown-linux-gnu")
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some("aarch64-unknown-linux-gnu")
    } else {
        None
    }
}

/// Returns `true` iff `a < b` interpreted as `MAJOR.MINOR.PATCH` (each
/// numeric, dot-separated, no pre-release tags). Tolerant: unparseable
/// components compare as 0. Enough for our own release versioning;
/// not a general semver lib.
fn semver_less(a: &str, b: &str) -> bool {
    fn parts(s: &str) -> [u64; 3] {
        let mut it = s.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
        [
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
        ]
    }
    parts(a) < parts(b)
}

fn append_log(data_dir: &Path, msg: &str) -> std::io::Result<()> {
    if !data_dir.exists() {
        // Don't auto-create; if user never ran `init` we have no place
        // to log to, and that's fine.
        return Ok(());
    }
    let path = data_dir.join("server.log");
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    writeln!(f, "[{ts}] {msg}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_less_basic() {
        assert!(semver_less("0.5.2", "0.5.3"));
        assert!(semver_less("0.5.2", "0.6.0"));
        assert!(semver_less("0.5.2", "1.0.0"));
        assert!(!semver_less("0.5.3", "0.5.2"));
        assert!(!semver_less("0.5.2", "0.5.2"));
    }

    #[test]
    fn semver_less_with_v_prefix_stripped_by_caller() {
        // do_check_and_download strips the `v` prefix before calling;
        // unit-test that the bare-numbers path works at the boundary.
        assert!(semver_less("0.5.2", "0.5.10")); // string < would say 0.5.10 < 0.5.2
    }

    #[test]
    fn pending_path_appends_dot_pending() {
        let p = PathBuf::from(if cfg!(windows) {
            "C:\\bin\\codegraph-rust.exe"
        } else {
            "/usr/bin/codegraph-rust"
        });
        let got = pending_path(&p);
        let expected = if cfg!(windows) {
            "C:\\bin\\codegraph-rust.exe.pending"
        } else {
            "/usr/bin/codegraph-rust.pending"
        };
        assert_eq!(got, PathBuf::from(expected));
    }

    #[test]
    fn auto_update_disabled_honours_env() {
        // Save / restore so we don't trample other tests.
        let was = std::env::var(ENV_DISABLE).ok();
        std::env::set_var(ENV_DISABLE, "1");
        assert!(auto_update_disabled());
        std::env::remove_var(ENV_DISABLE);
        assert!(!auto_update_disabled());
        if let Some(v) = was {
            std::env::set_var(ENV_DISABLE, v);
        }
    }
}
