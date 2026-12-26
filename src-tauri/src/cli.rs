use kaptu_core::Action;

/// Update strategy for `kaptu update`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateSource {
    /// Try prebuilt GitHub Release `.pkg.tar.zst` first, falling back to source build.
    Auto,
    /// Require prebuilt GitHub Release `.pkg.tar.zst` (no compilation).
    Prebuilt,
    /// Always pull latest `main` source and rebuild via `makepkg`.
    Source,
    /// Install/upgrade from AUR.
    Aur,
}

/// Startup mode resolved from CLI arguments before initializing Tauri/GTK.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMode {
    /// Interactive GUI launch (opens Settings window).
    Gui,
    /// Resident background daemon with pre-warmed transparent overlay.
    Daemon,
    /// Dispatch a specific unified [`Action`] (forwards to running daemon if alive).
    Action(Action),
    /// Self-update Kaptu (prebuilt release, latest source, or AUR), sync plugin & restart daemon.
    Update { source: UpdateSource },
    /// Print version string and exit cleanly.
    Version,
    /// Print usage text and exit cleanly.
    Help,
}

pub const CLI_HELP: &str = "\
Kaptu — Lightweight cross-platform screenshot utility

USAGE:
  kaptu [COMMAND]

COMMANDS:
  capture        Open the unified All-in-One capture overlay (default Hyprland bind)
  area           Capture a custom screen region
  window         Capture a hovered desktop window
  fullscreen     Capture the active display immediately
  scroll         Start interactive scrolling long capture
  record         Start screen recording (MP4 / GIF + keystroke & click HUD)
  ocr            Capture region and extract text to clipboard
  repeat         Repeat the last capture region
  pin            Pin clipboard image on top of desktop
  history        Open local capture history
  settings       Open Kaptu settings
  daemon         Start resident background daemon without showing a window
  update         Upgrade Kaptu ([--prebuilt|--source|--aur]), sync plugin & restart daemon
  -V, --version  Show Kaptu version
  -h, --help     Show this help message

HYPRLAND EXAMPLE (~/.config/hypr/bindings.conf):
  bind = SUPER SHIFT, 5, exec, kaptu capture
  bind = SUPER SHIFT, 2, exec, kaptu ocr
";

/// Parse process CLI arguments into a [`LaunchMode`].
pub fn parse_args<I, S>(args: I) -> Result<LaunchMode, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut iter = args.into_iter().skip(1);
    let Some(first) = iter.next() else {
        return Ok(LaunchMode::Gui);
    };

    match first.as_ref() {
        "-h" | "--help" | "help" => Ok(LaunchMode::Help),
        "-V" | "--version" | "version" => Ok(LaunchMode::Version),
        "daemon" | "--daemon" => Ok(LaunchMode::Daemon),
        "update" | "upgrade" => {
            let mut source = UpdateSource::Auto;
            for flag in iter {
                match flag.as_ref() {
                    "--prebuilt" => source = UpdateSource::Prebuilt,
                    "--source" => source = UpdateSource::Source,
                    "--aur" => source = UpdateSource::Aur,
                    "-h" | "--help" => return Ok(LaunchMode::Help),
                    other => {
                        return Err(format!(
                            "unknown option '{other}' for `kaptu update`. Expected `--prebuilt`, `--source`, or `--aur`."
                        ));
                    }
                }
            }
            Ok(LaunchMode::Update { source })
        }
        cmd => Action::from_cli_subcommand(cmd)
            .map(LaunchMode::Action)
            .ok_or_else(|| format!("unknown command '{cmd}'. Run `kaptu --help` for usage.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_core_cli_modes() {
        assert_eq!(parse_args(["kaptu"]).unwrap(), LaunchMode::Gui);
        assert_eq!(parse_args(["kaptu", "daemon"]).unwrap(), LaunchMode::Daemon);
        assert_eq!(
            parse_args(["kaptu", "capture"]).unwrap(),
            LaunchMode::Action(Action::CaptureAllInOne)
        );
        assert_eq!(
            parse_args(["kaptu", "ocr"]).unwrap(),
            LaunchMode::Action(Action::CaptureOcr)
        );
        assert_eq!(
            parse_args(["kaptu", "update"]).unwrap(),
            LaunchMode::Update {
                source: UpdateSource::Auto
            }
        );
        assert_eq!(
            parse_args(["kaptu", "update", "--prebuilt"]).unwrap(),
            LaunchMode::Update {
                source: UpdateSource::Prebuilt
            }
        );
        assert_eq!(
            parse_args(["kaptu", "update", "--source"]).unwrap(),
            LaunchMode::Update {
                source: UpdateSource::Source
            }
        );
        assert_eq!(
            parse_args(["kaptu", "upgrade", "--aur"]).unwrap(),
            LaunchMode::Update {
                source: UpdateSource::Aur
            }
        );
        assert!(parse_args(["kaptu", "update", "--bogus"]).is_err());
        assert_eq!(
            parse_args(["kaptu", "--version"]).unwrap(),
            LaunchMode::Version
        );
        assert_eq!(parse_args(["kaptu", "-V"]).unwrap(), LaunchMode::Version);
        assert_eq!(parse_args(["kaptu", "--help"]).unwrap(), LaunchMode::Help);
        assert!(parse_args(["kaptu", "bogus"]).is_err());
    }
}
