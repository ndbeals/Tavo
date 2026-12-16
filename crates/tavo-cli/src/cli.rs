//! Command-line definitions (usage-rs).

use usage_rs::{Args, Cli, Subcommands};

/// Control a Logitech mouse through the tavod daemon.
#[derive(Cli)]
#[usage(bin = "tavo", version)]
pub struct Cli {
    /// Device id (as listed by `tavo devices`); implied when only one device is connected
    #[usage(long)]
    pub device: Option<String>,
    #[usage(subcommand)]
    pub command: Commands,
}

#[derive(Subcommands)]
pub enum Commands {
    /// List devices and what they can do
    Devices,
    /// Show the DPI, or set it
    Dpi(DpiArgs),
    /// Show the report rate in Hz, or set it
    Rate(RateArgs),
    /// Show the mode (onboard or host), or switch it
    Mode(ModeArgs),
    /// List lighting zones, or set one: ZONE RRGGBB, ZONE off, or off for all zones
    Led(LedArgs),
    /// Show the battery state
    Battery,
    /// Show an onboard profile (the enabled one when no sector is given)
    Onboard(ProfileArgs),
    /// List, show, switch and edit the app's profiles
    Profile(ProfileCmdArgs),
    /// Check the config files, or undo and redo changes to them
    Config(ConfigArgs),
    /// Print button presses for a while (default 15 seconds)
    Spy(SpyArgs),
    /// Raw flash writes for experiments
    Debug(DebugArgs),
    /// Manage the background daemon
    Daemon(DaemonArgs),
}

#[derive(Args)]
pub struct DpiArgs {
    /// New DPI
    pub value: Option<u16>,
}

#[derive(Args)]
pub struct RateArgs {
    /// New report rate in Hz
    pub hz: Option<u16>,
}

#[derive(Args)]
pub struct ModeArgs {
    /// `onboard` or `host`
    pub mode: Option<String>,
}

#[derive(Args)]
pub struct LedArgs {
    /// `ZONE COLOR` (COLOR is RRGGBB hex or `off`), or just `off`
    pub args: Vec<String>,
}

#[derive(Args)]
pub struct ProfileArgs {
    /// Flash sector of the profile
    pub sector: Option<u16>,
}

#[derive(Args)]
pub struct ProfileCmdArgs {
    #[usage(subcommand)]
    pub command: ProfileCommand,
}

#[derive(Subcommands)]
pub enum ProfileCommand {
    /// Show the profile tree
    List(ListArgs),
    /// Show a profile's settings, with where each comes from
    Show(IdArg),
    /// Make a profile active until focus moves to an app linked to another
    Use(IdArg),
    /// Keep a profile active whatever has focus
    Pin(IdArg),
    /// Stop keeping a profile active
    Unpin,
    /// Switch to a profile when an app has focus: an exe name, an exe's full path, or a folder
    /// (ending in `\`) for every app in it
    Link(LinkArgs),
    /// Remove an app link
    Unlink(AppArgs),
    /// Create a profile
    New(NewArgs),
    /// Save a profile to the mouse's on-board memory (writes flash)
    Save(IdArg),
}

#[derive(Args)]
pub struct ListArgs {
    /// Keep profiles whose id, name or app contains this (and their parents)
    pub filter: Option<String>,
}

#[derive(Args)]
pub struct IdArg {
    pub id: String,
}

#[derive(Args)]
pub struct AppArgs {
    pub id: String,
    /// The app's exe name (cs2.exe), its full path, or a folder's full path ending in `\`
    pub path: String,
}

#[derive(Args)]
pub struct LinkArgs {
    pub id: String,
    /// The app's exe name (cs2.exe), its full path, or a folder's full path ending in `\`
    pub path: String,
    /// Switch to the profile for as long as the app runs, not only while it has focus
    #[usage(long)]
    pub running: bool,
}

#[derive(Args)]
pub struct NewArgs {
    pub id: String,
    /// The profile to inherit from (default: `default`)
    #[usage(long)]
    pub parent: Option<String>,
    /// The name to show
    #[usage(long)]
    pub name: Option<String>,
}

#[derive(Args)]
pub struct ConfigArgs {
    #[usage(subcommand)]
    pub command: ConfigCommand,
}

#[derive(Subcommands)]
pub enum ConfigCommand {
    /// Print problems in the config files; exits 1 when there is an error
    Check,
    /// Undo the newest config change
    Undo,
    /// Redo the newest undone config change
    Redo,
}

#[derive(Args)]
pub struct SpyArgs {
    /// How long to listen, in seconds
    pub seconds: Option<u64>,
}

#[derive(Args)]
pub struct DebugArgs {
    #[usage(subcommand)]
    pub command: DebugCommand,
}

#[derive(Subcommands)]
pub enum DebugCommand {
    /// Write raw macro bytes (hex) to a flash sector
    MacroWrite(MacroWrite),
    /// Rebind a button with 4 raw binding bytes (8 hex digits); writes flash
    Bind(Bind),
}

#[derive(Args)]
pub struct MacroWrite {
    pub sector: u16,
    pub hex: String,
}

#[derive(Args)]
pub struct Bind {
    /// G number, 1-based
    pub button: u8,
    pub hex: String,
}

/// Manage the background daemon.
#[derive(Args)]
pub struct DaemonArgs {
    #[usage(subcommand)]
    pub command: DaemonCommand,
}

#[derive(Subcommands)]
pub enum DaemonCommand {
    /// Start the daemon if it is not running
    Start,
    /// Stop the daemon
    Stop,
    /// Stop the daemon if it is running, then start it
    Restart,
    /// Show whether the daemon is running
    Status,
    /// Start the daemon at login, as administrator (on or off)
    Autostart(AutostartArgs),
}

#[derive(Args)]
pub struct AutostartArgs {
    /// on or off
    pub state: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn parse(args: &[&str]) -> Result<Cli, String> {
        let argv: Vec<&OsStr> = args.iter().map(OsStr::new).collect();
        Cli::parse_from_argv(&argv).map_err(|e| format!("{e:?}"))
    }

    #[test]
    fn parses_profile_link() {
        let Commands::Profile(p) = parse(&["tavo", "profile", "link", "cs2", "cs2.exe"])
            .unwrap()
            .command
        else {
            panic!()
        };
        let ProfileCommand::Link(a) = p.command else {
            panic!()
        };
        assert_eq!((a.id.as_str(), a.path.as_str()), ("cs2", "cs2.exe"));
        let Commands::Profile(p) = parse(&["tavo", "profile", "new", "fps", "--parent", "default"])
            .unwrap()
            .command
        else {
            panic!()
        };
        let ProfileCommand::New(n) = p.command else {
            panic!()
        };
        assert_eq!(n.parent.as_deref(), Some("default"));
        assert!(parse(&["tavo", "config", "check"]).is_ok());
    }

    #[test]
    fn parses_daemon_restart() {
        let Commands::Daemon(d) = parse(&["tavo", "daemon", "restart"]).unwrap().command else {
            panic!()
        };
        assert!(matches!(d.command, DaemonCommand::Restart));
    }

    #[test]
    fn parses_profile_save() {
        let Commands::Profile(p) = parse(&["tavo", "profile", "save", "game"]).unwrap().command
        else {
            panic!()
        };
        let ProfileCommand::Save(a) = p.command else {
            panic!()
        };
        assert_eq!(a.id, "game");
        assert!(parse(&["tavo", "profile", "save"]).is_err());
    }

    #[test]
    fn version_flag_prints_package_version() {
        // `--version` is a request, not a parse failure; main prints the package version for it.
        let err = parse(&["tavo", "--version"])
            .err()
            .expect("--version is not a normal parse");
        assert!(err.contains("Version"), "{err}");
    }

    #[test]
    fn parses_commands() {
        let cli = parse(&["tavo", "--device", "046d:c539/1", "dpi", "800"]).unwrap();
        assert_eq!(cli.device.as_deref(), Some("046d:c539/1"));
        assert!(matches!(
            cli.command,
            Commands::Dpi(DpiArgs { value: Some(800) })
        ));
        let cli = parse(&["tavo", "dpi"]).unwrap();
        assert!(matches!(
            cli.command,
            Commands::Dpi(DpiArgs { value: None })
        ));
        let Commands::Led(l) = parse(&["tavo", "led", "0", "ff0000"]).unwrap().command else {
            panic!()
        };
        assert_eq!(l.args, ["0", "ff0000"]);
        let Commands::Debug(d) = parse(&["tavo", "debug", "bind", "4", "80010000"])
            .unwrap()
            .command
        else {
            panic!()
        };
        assert!(matches!(
            d.command,
            DebugCommand::Bind(Bind { button: 4, .. })
        ));
        assert!(parse(&["tavo", "daemon", "status"]).is_ok());
        assert!(parse(&["tavo", "daemon", "autostart", "on"]).is_ok());
        assert!(matches!(
            parse(&["tavo", "onboard", "2"]).unwrap().command,
            Commands::Onboard(ProfileArgs { sector: Some(2) })
        ));
        assert!(parse(&["tavo", "dpi", "fast"]).is_err());
        assert!(parse(&["tavo", "bogus"]).is_err());
    }
}
