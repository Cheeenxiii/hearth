//! The log of a program of the console.

use tracing_subscriber::EnvFilter;
use tracing_subscriber::prelude::*;

/// Logs to the journal when started by systemd with its output on the
/// journal (`JOURNAL_STREAM` is set), else to stderr. In the journal, a
/// field keeps its own name, upper-cased (`GAME`), as the shell contract
/// says.
pub fn init() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let journal = std::env::var_os("JOURNAL_STREAM")
        .is_some()
        .then(|| tracing_journald::layer().ok())
        .flatten()
        .map(|layer| layer.with_field_prefix(None));
    let registry = tracing_subscriber::registry().with(filter);
    match journal {
        Some(journal) => registry.with(journal).init(),
        None => registry
            .with(
                tracing_subscriber::fmt::layer()
                    .with_writer(std::io::stderr)
                    .with_ansi(false),
            )
            .init(),
    }
}
