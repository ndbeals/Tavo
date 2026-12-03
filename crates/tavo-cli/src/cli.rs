//! Command-line definitions (usage-rs).

use usage_rs::{Args, Cli, Subcommands};

/// Control a Logitech mouse through the tavod daemon.
#[derive(Cli)]
#[usage(bin = "tavo")]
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
    Profile(ProfileArgs),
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
    /// Show whether the daemon is running
    Status,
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
        assert!(parse(&["tavo", "dpi", "fast"]).is_err());
        assert!(parse(&["tavo", "bogus"]).is_err());
    }
}
