//! Command-line flags (usage-rs).

use usage_rs::Cli;

/// The tavo window.
#[derive(Cli)]
#[usage(bin = "tavo-gui")]
pub struct GuiArgs {
    /// Instance to connect to (default: $TAVO_INSTANCE, else "default")
    #[usage(long)]
    pub instance: Option<String>,
    /// Log filter, e.g. "debug" (default: $RUST_LOG, else "info")
    #[usage(long)]
    pub log_level: Option<String>,
    /// Open one dev screen instead of the app, e.g. "17-rail" (fake builds only)
    #[usage(long)]
    pub screen: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn parses_flags() {
        let argv = ["tavo-gui", "--instance", "dev", "--screen", "17-rail"].map(OsStr::new);
        let args = GuiArgs::parse_from_argv(&argv).unwrap();
        assert_eq!(args.instance.as_deref(), Some("dev"));
        assert_eq!(args.screen.as_deref(), Some("17-rail"));
    }
}
