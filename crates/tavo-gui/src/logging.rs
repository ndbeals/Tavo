//! Logging. The window has no console, so a real build logs to a daily file beside the daemon's.

use std::path::Path;

use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Daily files kept before the oldest is deleted.
const MAX_LOG_FILES: usize = 14;

/// Installs the global subscriber: `tavo-gui.log.<date>` in `log_dir`, or stderr without one
/// (fake builds). `level` overrides `RUST_LOG`; the default is `info`.
pub fn init(log_dir: Option<&Path>, level: Option<&str>) -> Result<(), String> {
    let filter = match level {
        Some(level) => EnvFilter::try_new(level).map_err(|e| format!("invalid log filter: {e}"))?,
        None => EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
    };
    let registry = tracing_subscriber::registry().with(filter);
    let Some(dir) = log_dir else {
        let layer = tracing_subscriber::fmt::layer().with_writer(std::io::stderr);
        return registry.with(layer).try_init().map_err(|e| e.to_string());
    };
    std::fs::create_dir_all(dir).map_err(|e| format!("could not create {}: {e}", dir.display()))?;
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("tavo-gui.log")
        .max_log_files(MAX_LOG_FILES)
        .build(dir)
        .map_err(|e| format!("could not open the log file: {e}"))?;
    let layer = tracing_subscriber::fmt::layer()
        .with_writer(file)
        .with_ansi(false);
    registry.with(layer).try_init().map_err(|e| e.to_string())
}
