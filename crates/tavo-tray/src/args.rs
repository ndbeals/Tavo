//! Command-line flags (usage-rs).

use usage_rs::Cli;

/// The tavo tray icon: opens the window and stops the daemon. Started by the daemon.
#[derive(Cli)]
#[usage(bin = "tavo-tray")]
pub struct TrayArgs {
    /// Instance whose daemon to follow (default: $TAVO_INSTANCE, else "default")
    #[usage(long)]
    pub instance: Option<String>,
    /// Log filter, e.g. "debug" or "tavo_tray=trace" (default: $RUST_LOG, else "info")
    #[usage(long)]
    pub log_level: Option<String>,
}
