use std::path::PathBuf;
use std::process::{Command, ExitCode};

use serde::Serialize;

use crate::cli::UpdateSource;

#[cfg(target_os = "linux")]
const REPO_URL: &str = "https://github.com/Nimbly8836/kaptu.git";
#[cfg(target_os = "linux")]
const RAW_SCRIPT_URL: &str =
    "https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh";
const RELEASES_URL: &str = "https://github.com/Nimbly8836/kaptu/releases/latest";
const LATEST_RELEASE_API_URL: &str =
    "https://api.github.com/repos/Nimbly8836/kaptu/releases/latest";

#[derive(Debug, Clone, Serialize)]
pub struct UpdateCheckResult {
    pub current_version: String,
    pub latest_version: String,
    pub update_available: bool,
    pub release_url: String,
    pub release_notes: String,
    pub asset_name: Option<String>,
    pub download_url: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UpdateActionResult {
    pub started: bool,
    pub message: String,
}

#[derive(Debug, serde::Deserialize)]
struct GitHubRelease {
    tag_name: String,
    html_url: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

#[derive(Debug, serde::Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
}

fn configure_hidden_command(cmd: &mut Command) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = cmd;
    }
}

fn curl_binary() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "curl.exe"
    }
    #[cfg(not(target_os = "windows"))]
    {
        "curl"
    }
}

/// Parse a `vX.Y.Z` or `X.Y.Z[-pre]` version into `(major, minor, patch)`.
pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    let patch = parts.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

/// Return `true` when `latest` is strictly newer than `current`.
pub fn is_newer_version(current: &str, latest: &str) -> bool {
    match (parse_semver(current), parse_semver(latest)) {
        (Some(cur), Some(lat)) => lat > cur,
        _ => false,
    }
}

fn select_platform_asset<'a>(
    assets: &'a [GitHubAsset],
    os: &str,
    arch: &str,
) -> Option<&'a GitHubAsset> {
    let match_suffix = |suffix: &str| {
        assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase().ends_with(suffix))
    };

    match (os, arch) {
        ("windows", "aarch64") => match_suffix("arm64-setup.exe")
            .or_else(|| match_suffix("arm64_en-us.msi"))
            .or_else(|| match_suffix("arm64.msi")),
        ("windows", _) => match_suffix("x64-setup.exe")
            .or_else(|| match_suffix("x64_en-us.msi"))
            .or_else(|| match_suffix("x64.msi")),
        ("macos", "aarch64") => match_suffix("aarch64.dmg").or_else(|| match_suffix("arm64.dmg")),
        ("macos", _) => match_suffix("x64.dmg").or_else(|| match_suffix("x86_64.dmg")),
        ("linux", "aarch64") => match_suffix("kaptu-aarch64.pkg.tar.zst")
            .or_else(|| match_suffix("aarch64.pkg.tar.zst")),
        ("linux", _) => match_suffix("kaptu-x86_64.pkg.tar.zst")
            .or_else(|| match_suffix("x86_64.pkg.tar.zst"))
            .or_else(|| match_suffix("amd64.deb")),
        _ => None,
    }
}

/// Query GitHub Releases for the newest published Kaptu release and compare against current version.
pub fn check_for_updates() -> Result<UpdateCheckResult, String> {
    let current_version = env!("CARGO_PKG_VERSION").to_string();
    let user_agent = format!("Kaptu/{current_version}");

    let mut cmd = Command::new(curl_binary());
    configure_hidden_command(&mut cmd);
    let output = cmd
        .args([
            "-fsSL",
            "--connect-timeout",
            "8",
            "--max-time",
            "15",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            &format!("User-Agent: {user_agent}"),
            LATEST_RELEASE_API_URL,
        ])
        .output()
        .map_err(|err| format!("failed to run {}: {err}", curl_binary()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!(
                "update check failed (HTTP/network status {})",
                output.status
            )
        } else {
            format!("update check failed: {stderr}")
        });
    }

    let release: GitHubRelease = serde_json::from_slice(&output.stdout)
        .map_err(|err| format!("invalid GitHub release metadata: {err}"))?;

    let latest_version = release
        .tag_name
        .trim()
        .trim_start_matches(['v', 'V'])
        .to_string();
    let update_available = is_newer_version(&current_version, &latest_version);

    let chosen = select_platform_asset(
        &release.assets,
        std::env::consts::OS,
        std::env::consts::ARCH,
    );
    let release_notes: String = release
        .body
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .take(6)
        .collect::<Vec<_>>()
        .join("\n");

    Ok(UpdateCheckResult {
        current_version,
        latest_version,
        update_available,
        release_url: if release.html_url.trim().is_empty() {
            RELEASES_URL.to_string()
        } else {
            release.html_url
        },
        release_notes,
        asset_name: chosen.map(|a| a.name.clone()),
        download_url: chosen.map(|a| a.browser_download_url.clone()),
    })
}

/// Open an external HTTPS URL in the system default browser.
pub fn open_external_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
        return Err("refusing to open non-HTTP URL".to_string());
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    #[cfg(target_os = "windows")]
    {
        let mut cmd = Command::new("cmd");
        configure_hidden_command(&mut cmd);
        cmd.args(["/C", "start", "", trimmed])
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    #[cfg(target_os = "linux")]
    {
        Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

/// Trigger an in-app update flow appropriate for the current OS:
/// - Linux/Omarchy: opens the user's terminal running `kaptu update` (interactive pacman/sudo).
/// - Windows: downloads the matching `.exe`/`.msi` installer to `%TEMP%\Kaptu-update\` and launches it.
/// - macOS: downloads the matching `.dmg` to `~/Downloads` (or temp) and opens it via `open`.
pub fn install_update(
    download_url: Option<&str>,
    asset_name: Option<&str>,
    release_url: Option<&str>,
) -> Result<UpdateActionResult, String> {
    let fallback_url = release_url
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(RELEASES_URL);

    #[cfg(target_os = "linux")]
    {
        let _ = (download_url, asset_name);
        if launch_linux_terminal_updater() {
            return Ok(UpdateActionResult {
                started: true,
                message: "Opened terminal running `kaptu update`".to_string(),
            });
        }
        open_external_url(fallback_url)?;
        Ok(UpdateActionResult {
            started: true,
            message: "Opened latest GitHub Release in browser (run `kaptu update` in terminal)"
                .to_string(),
        })
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(url) = download_url.filter(|u| u.starts_with("https://")) {
            let file_name = asset_name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or("Kaptu-setup.exe");
            let dest_dir = std::env::temp_dir().join("kaptu-update");
            std::fs::create_dir_all(&dest_dir).map_err(|err| err.to_string())?;
            let dest_path = dest_dir.join(file_name);
            download_file(url, &dest_path)?;

            let mut cmd = Command::new("cmd");
            configure_hidden_command(&mut cmd);
            cmd.args(["/C", "start", "", &dest_path.to_string_lossy()])
                .spawn()
                .map_err(|err| format!("failed to launch installer: {err}"))?;

            return Ok(UpdateActionResult {
                started: true,
                message: format!("Downloaded {file_name} and launched installer"),
            });
        }
        open_external_url(fallback_url)?;
        Ok(UpdateActionResult {
            started: true,
            message: "Opened latest GitHub Release in browser".to_string(),
        })
    }

    #[cfg(target_os = "macos")]
    {
        if let Some(url) = download_url.filter(|u| u.starts_with("https://")) {
            let file_name = asset_name
                .filter(|n| !n.trim().is_empty())
                .unwrap_or("Kaptu-update.dmg");
            let dest_dir = std::env::var_os("HOME")
                .map(|h| PathBuf::from(h).join("Downloads"))
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| std::env::temp_dir().join("kaptu-update"));
            std::fs::create_dir_all(&dest_dir).map_err(|err| err.to_string())?;
            let dest_path = dest_dir.join(file_name);
            download_file(url, &dest_path)?;

            Command::new("open")
                .arg(&dest_path)
                .spawn()
                .map_err(|err| format!("failed to open DMG: {err}"))?;

            return Ok(UpdateActionResult {
                started: true,
                message: format!("Downloaded {file_name} and mounted installer"),
            });
        }
        open_external_url(fallback_url)?;
        Ok(UpdateActionResult {
            started: true,
            message: "Opened latest GitHub Release in browser".to_string(),
        })
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn download_file(url: &str, dest: &PathBuf) -> Result<(), String> {
    let mut cmd = Command::new(curl_binary());
    configure_hidden_command(&mut cmd);
    let output = cmd
        .args([
            "-fsSL",
            "--connect-timeout",
            "10",
            "--max-time",
            "180",
            "-o",
            &dest.to_string_lossy(),
            url,
        ])
        .output()
        .map_err(|err| format!("failed to run {}: {err}", curl_binary()))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() {
            format!("download failed with status {}", output.status)
        } else {
            format!("download failed: {stderr}")
        });
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn launch_linux_terminal_updater() -> bool {
    let script = "kaptu update; echo; read -n 1 -s -r -p 'Press any key to close...'";
    let candidates: &[(&str, &[&str])] = &[
        (
            "xdg-terminal-exec",
            &["--title=Update Kaptu", "--", "bash", "-lc", script],
        ),
        ("ghostty", &["-e", "bash", "-lc", script]),
        ("alacritty", &["-e", "bash", "-lc", script]),
        ("kitty", &["bash", "-lc", script]),
        ("foot", &["bash", "-lc", script]),
        ("wezterm", &["start", "--", "bash", "-lc", script]),
        ("gnome-terminal", &["--", "bash", "-lc", script]),
        ("konsole", &["-e", "bash", "-lc", script]),
    ];

    for (bin, args) in candidates {
        if Command::new(bin).args(*args).spawn().is_ok() {
            return true;
        }
    }
    false
}

/// Run `kaptu update` directly in the terminal before starting the GUI/Tauri runtime.
pub fn run_self_update(source: UpdateSource) -> ExitCode {
    #[cfg(target_os = "linux")]
    {
        run_linux_update(source)
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = source;
        println!("Kaptu v{}", env!("CARGO_PKG_VERSION"));
        println!("Download the latest release from: {RELEASES_URL}");
        let _ = open_external_url(RELEASES_URL);
        ExitCode::SUCCESS
    }
}

#[cfg(target_os = "linux")]
fn run_linux_update(source: UpdateSource) -> ExitCode {
    println!(
        "Kaptu v{} — checking for updates...",
        env!("CARGO_PKG_VERSION")
    );

    let mut script_args: Vec<&str> = vec!["upgrade"];
    match source {
        UpdateSource::Auto => {}
        UpdateSource::Prebuilt => script_args.push("--prebuilt"),
        UpdateSource::Source => script_args.push("--source"),
        UpdateSource::Aur => script_args.push("--aur"),
    }

    if source == UpdateSource::Source
        && let Some(script_path) = sync_source_cache_and_find_script()
    {
        return exec_bash_script(&script_path, &script_args);
    }

    let packaged_script = PathBuf::from("/usr/share/kaptu/scripts/omarchy.sh");
    if packaged_script.is_file() {
        return exec_bash_script(&packaged_script, &script_args);
    }

    if source != UpdateSource::Aur
        && let Some(script_path) = sync_source_cache_and_find_script()
    {
        return exec_bash_script(&script_path, &script_args);
    }

    let mut cmd_str = format!("curl -fsSL '{RAW_SCRIPT_URL}' | bash -s -- upgrade");
    match source {
        UpdateSource::Auto => {}
        UpdateSource::Prebuilt => cmd_str.push_str(" --prebuilt"),
        UpdateSource::Source => cmd_str.push_str(" --source"),
        UpdateSource::Aur => cmd_str.push_str(" --aur"),
    }
    match Command::new("bash").args(["-c", &cmd_str]).status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => {
            eprintln!("error: update script exited with status {status}");
            ExitCode::FAILURE
        }
        Err(err) => {
            eprintln!("error: failed to launch update script: {err}");
            eprintln!("You can also download releases manually from: {RELEASES_URL}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(target_os = "linux")]
fn sync_source_cache_and_find_script() -> Option<PathBuf> {
    let cache_root = std::env::var_os("XDG_CACHE_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    let src_dir = cache_root.join("kaptu-build").join("src");

    if src_dir.join(".git").is_dir() {
        let fetched = Command::new("git")
            .arg("-C")
            .arg(&src_dir)
            .args(["fetch", "--depth", "1", "origin", "main"])
            .status()
            .is_ok_and(|s| s.success());
        let reset = fetched
            && Command::new("git")
                .arg("-C")
                .arg(&src_dir)
                .args(["reset", "--hard", "origin/main"])
                .status()
                .is_ok_and(|s| s.success());
        if !reset {
            return None;
        }
    } else {
        let parent = src_dir.parent()?;
        std::fs::create_dir_all(parent).ok()?;
        if src_dir.exists() {
            std::fs::remove_dir_all(&src_dir).ok()?;
        }
        let cloned = Command::new("git")
            .args(["clone", "--depth", "1", REPO_URL])
            .arg(&src_dir)
            .status()
            .is_ok_and(|s| s.success());
        if !cloned {
            return None;
        }
    }

    let script = src_dir.join("scripts").join("omarchy.sh");
    script.is_file().then_some(script)
}

#[cfg(target_os = "linux")]
fn exec_bash_script(script: &std::path::Path, args: &[&str]) -> ExitCode {
    match Command::new("bash").arg(script).args(args).status() {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => {
            eprintln!("error: update failed with exit status {status}");
            ExitCode::FAILURE
        }
        Err(err) => {
            eprintln!("error: failed to run {}: {err}", script.display());
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_semver_versions_accurately() {
        assert!(is_newer_version("0.2.2", "0.2.3"));
        assert!(is_newer_version("0.2.2", "v0.10.0"));
        assert!(!is_newer_version("0.2.2", "0.2.2"));
        assert!(!is_newer_version("0.2.3", "0.2.2"));
        assert!(is_newer_version("0.9.9", "1.0.0"));
    }

    #[test]
    fn selects_correct_release_asset_per_os_and_arch() {
        let assets = vec![
            GitHubAsset {
                name: "Kaptu_0.2.3_arm64-setup.exe".to_string(),
                browser_download_url: "https://example.com/win-arm64.exe".to_string(),
            },
            GitHubAsset {
                name: "Kaptu_0.2.3_x64-setup.exe".to_string(),
                browser_download_url: "https://example.com/win-x64.exe".to_string(),
            },
            GitHubAsset {
                name: "Kaptu_0.2.3_aarch64.dmg".to_string(),
                browser_download_url: "https://example.com/mac-arm64.dmg".to_string(),
            },
            GitHubAsset {
                name: "kaptu-aarch64.pkg.tar.zst".to_string(),
                browser_download_url: "https://example.com/arch-arm64.pkg.tar.zst".to_string(),
            },
        ];

        assert_eq!(
            select_platform_asset(&assets, "windows", "aarch64")
                .unwrap()
                .name,
            "Kaptu_0.2.3_arm64-setup.exe"
        );
        assert_eq!(
            select_platform_asset(&assets, "windows", "x86_64")
                .unwrap()
                .name,
            "Kaptu_0.2.3_x64-setup.exe"
        );
        assert_eq!(
            select_platform_asset(&assets, "macos", "aarch64")
                .unwrap()
                .name,
            "Kaptu_0.2.3_aarch64.dmg"
        );
        assert_eq!(
            select_platform_asset(&assets, "linux", "aarch64")
                .unwrap()
                .name,
            "kaptu-aarch64.pkg.tar.zst"
        );
    }
}
