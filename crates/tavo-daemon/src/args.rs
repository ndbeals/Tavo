//! Command-line flags (usage-rs).

use usage_rs::Cli;

/// The tavo daemon: owns the mouse and serves clients over IPC.
#[derive(Cli)]
#[usage(bin = "tavod")]
pub struct DaemonArgs {
    /// Instance to run (default: $TAVO_INSTANCE, else "default"); non-default instances never
    /// open devices
    #[usage(long)]
    pub instance: Option<String>,
    /// Don't open any device
    #[usage(long)]
    pub no_hid: bool,
    /// Config folder (default: $TAVO_CONFIG_DIR, else %APPDATA%\tavo\config; a non-default
    /// instance has its own and refuses the real one)
    #[usage(long)]
    pub config_dir: Option<String>,
    /// Log filter, e.g. "debug" or "tavod=trace" (default: $RUST_LOG, else "info")
    #[usage(long)]
    pub log_level: Option<String>,
    /// Start the tray for a non-default instance (the default instance always does)
    #[usage(long)]
    pub tray: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn parses_flags() {
        let argv = ["tavod", "--instance", "t-1", "--no-hid", "--tray"].map(OsStr::new);
        let args = DaemonArgs::parse_from_argv(&argv).unwrap();
        assert_eq!(args.instance.as_deref(), Some("t-1"));
        assert!(args.no_hid);
        assert!(args.tray);
        assert_eq!(args.log_level, None);

        let argv = ["tavod", "--log-level", "debug"].map(OsStr::new);
        let args = DaemonArgs::parse_from_argv(&argv).unwrap();
        assert_eq!(args.log_level.as_deref(), Some("debug"));

        let args = DaemonArgs::parse_from_argv(&[OsStr::new("tavod")]).unwrap();
        assert_eq!(args.instance, None);
        assert!(!args.no_hid);
        assert!(!args.tray);
        assert_eq!(args.config_dir, None);
    }

    #[test]
    fn parses_config_dir() {
        let argv = ["tavod", "--config-dir", r"C:cfg"].map(OsStr::new);
        let args = DaemonArgs::parse_from_argv(&argv).unwrap();
        assert_eq!(args.config_dir.as_deref(), Some(r"C:cfg"));
    }
}
