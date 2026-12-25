#[cfg(target_os = "linux")]
use std::path::PathBuf;
use std::process::{Command, ExitCode};

#[cfg(target_os = "linux")]
const REPO_URL: &str = "https://github.com/Nimbly8836/kaptu.git";
#[cfg(target_os = "linux")]
const RAW_SCRIPT_URL: &str =
    "https://raw.githubusercontent.com/Nimbly8836/kaptu/main/scripts/omarchy.sh";
const RELEASES_URL: &str = "https://github.com/Nimbly8836/kaptu/releases/latest";

/// Run `kaptu update` directly in the terminal before starting the GUI/Tauri runtime.
pub fn run_self_update(use_aur: bool) -> ExitCode {
    #[cfg(target_os = "linux")]
    {
        run_linux_update(use_aur)
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = use_aur;
        println!("Kaptu v{}", env!("CARGO_PKG_VERSION"));
        println!("Download the latest release from: {RELEASES_URL}");
        #[cfg(target_os = "macos")]
        {
            let _ = Command::new("open").arg(RELEASES_URL).status();
        }
        #[cfg(target_os = "windows")]
        {
            let _ = Command::new("cmd")
                .args(["/C", "start", "", RELEASES_URL])
                .status();
        }
        ExitCode::SUCCESS
    }
}

#[cfg(target_os = "linux")]
fn run_linux_update(use_aur: bool) -> ExitCode {
    println!(
        "Kaptu v{} — checking for updates...",
        env!("CARGO_PKG_VERSION")
    );

    let mut script_args: Vec<&str> = vec!["upgrade"];
    if use_aur {
        script_args.push("--aur");
    }

    // Prefer fetching the latest main branch via git into ~/.cache/kaptu-build/src
    // so we bypass GitHub raw CDN caching and always execute the newest omarchy.sh.
    if !use_aur && let Some(script_path) = sync_source_cache_and_find_script() {
        return exec_bash_script(&script_path, &script_args);
    }

    // For `--aur` (or when git sync isn't available), prefer the packaged helper script.
    let packaged_script = PathBuf::from("/usr/share/kaptu/scripts/omarchy.sh");
    if packaged_script.is_file() {
        return exec_bash_script(&packaged_script, &script_args);
    }

    // Final fallback: stream the script from GitHub raw.
    let mut cmd_str = format!("curl -fsSL '{RAW_SCRIPT_URL}' | bash -s -- upgrade");
    if use_aur {
        cmd_str.push_str(" --aur");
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
