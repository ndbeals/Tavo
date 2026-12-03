//! Logging: a daily rolling file in the instance's log directory plus stderr.

use std::io;
use std::path::Path;

use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// Filter when neither `--log-level` nor `RUST_LOG` is given.
const DEFAULT_FILTER: &str = "info";
/// Daily files kept before the oldest is deleted.
const MAX_LOG_FILES: usize = 14;

/// Why logging could not be set up.
#[derive(Debug, thiserror::Error)]
pub enum LoggingError {
    #[error("invalid log filter: {0}")]
    Filter(#[from] tracing_subscriber::filter::ParseError),
    #[error("could not create the log directory {}: {source}", dir.display())]
    Dir {
        dir: std::path::PathBuf,
        source: io::Error,
    },
    #[error("could not open the log file: {0}")]
    File(#[from] tracing_appender::rolling::InitError),
    #[error(transparent)]
    Init(#[from] tracing_subscriber::util::TryInitError),
}

/// Installs the global subscriber: `tavod.log.<date>` in `log_dir` (created if missing) and
/// stderr. `level` overrides `RUST_LOG`; the default is `info`.
pub fn init(log_dir: &Path, level: Option<&str>) -> Result<(), LoggingError> {
    let filter = match level {
        Some(level) => EnvFilter::try_new(level)?,
        None => {
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER))
        }
    };
    std::fs::create_dir_all(log_dir).map_err(|source| LoggingError::Dir {
        dir: log_dir.to_path_buf(),
        source,
    })?;
    let file = RollingFileAppender::builder()
        .rotation(Rotation::DAILY)
        .filename_prefix("tavod.log")
        .max_log_files(MAX_LOG_FILES)
        .build(log_dir)?;
    tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .with(
            tracing_subscriber::fmt::layer()
                .with_writer(file)
                .with_ansi(false),
        )
        .try_init()?;
    Ok(())
}
