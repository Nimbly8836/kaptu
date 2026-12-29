use kaptu_core::{Action, CaptureMode};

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
#[derive(Debug, Clone, PartialEq)]
pub enum LaunchMode {
    /// Interactive GUI launch (opens Settings window).
    Gui,
    /// Resident background daemon with pre-warmed transparent overlay.
    Daemon,
    /// Dispatch a specific unified [`Action`] (forwards to running daemon if alive).
    Action(Action),
    /// Blocking shell-pipeline screenshot (`kaptu shot [area|window|fullscreen] [-o PATH|-o -] [--timeout SEC]`).
    Shot {
        mode: CaptureMode,
        output: Option<String>,
        timeout_secs: Option<f64>,
    },
    /// Query resident daemon recording status as single-line JSON.
    Status,
    /// Stop an active screen recording on the running daemon.
    Stop,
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
  stop           Stop an active screen recording
  status         Print live recording status as compact JSON
  shot           Blocking shell-pipeline PNG capture ([area|window|fullscreen] [-o PATH|-o -] [--timeout SEC])
  ocr            Capture region and extract text to clipboard
  repeat         Repeat the last capture region
  pin            Pin clipboard image on top of desktop
  history        Open local capture history
  settings       Open Kaptu settings
  daemon         Start resident background daemon without showing a window
  update         Upgrade Kaptu ([--prebuilt|--source|--aur]), sync plugin & restart daemon
  -V, --version  Show Kaptu version
  -h, --help     Show this help message

HYPRLAND EXAMPLE (~/.config/hypr/bindings.lua):
  o.bind(\"ALT + SHIFT + S\", \"Kaptu Capture\", \"kaptu capture\")
  o.bind(\"ALT + SHIFT + H\", \"Kaptu Gallery\", \"kaptu history\")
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
        "status" => Ok(LaunchMode::Status),
        "stop" => Ok(LaunchMode::Stop),
        "shot" => {
            let mut mode = CaptureMode::Area;
            let mut output: Option<String> = None;
            let mut timeout_secs: Option<f64> = None;
            let mut rest = iter.peekable();
            while let Some(arg) = rest.next() {
                match arg.as_ref() {
                    "area" | "region" => mode = CaptureMode::Area,
                    "window" => mode = CaptureMode::Window,
                    "fullscreen" | "full" => mode = CaptureMode::Fullscreen,
                    "-o" | "--output" => {
                        let val = rest.next().ok_or_else(|| {
                            "missing value after `-o` / `--output` (use a file path or `-` for stdout)"
                                .to_string()
                        })?;
                        output = Some(val.as_ref().to_string());
                    }
                    "--timeout" => {
                        let val = rest.next().ok_or_else(|| {
                            "missing positive seconds after `--timeout`".to_string()
                        })?;
                        let secs: f64 = val
                            .as_ref()
                            .parse()
                            .map_err(|_| format!("invalid `--timeout` value '{}'", val.as_ref()))?;
                        if !secs.is_finite() || secs <= 0.0 {
                            return Err(
                                "`--timeout` must be a positive number of seconds".to_string()
                            );
                        }
                        timeout_secs = Some(secs);
                    }
                    "-h" | "--help" => return Ok(LaunchMode::Help),
                    other => {
                        return Err(format!(
                            "unknown argument '{other}' for `kaptu shot`. Usage: kaptu shot [area|window|fullscreen] [-o PATH|-o -] [--timeout SEC]"
                        ));
                    }
                }
            }
            Ok(LaunchMode::Shot {
                mode,
                output,
                timeout_secs,
            })
        }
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
        assert_eq!(parse_args(["kaptu", "status"]).unwrap(), LaunchMode::Status);
        assert_eq!(parse_args(["kaptu", "stop"]).unwrap(), LaunchMode::Stop);
        assert_eq!(
            parse_args([
                "kaptu",
                "shot",
                "window",
                "-o",
                "/tmp/a.png",
                "--timeout",
                "15"
            ])
            .unwrap(),
            LaunchMode::Shot {
                mode: CaptureMode::Window,
                output: Some("/tmp/a.png".to_string()),
                timeout_secs: Some(15.0),
            }
        );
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
