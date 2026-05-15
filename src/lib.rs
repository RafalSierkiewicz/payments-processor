//! Core library for the payments processor.
//!
//! The CLI binary in `main.rs` is a thin wrapper around [`run`], which is the
//! seam that future transaction-processing logic will plug into.

use std::fs::File;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};

use crate::domain::{TransactionEvent, accounting::handler::UserAccountHandler};

mod domain;
/// Process a transactions CSV at `input` and write the resulting accounts CSV
/// to `output`.
///
/// # Arguments
///
/// * `input` - Path to the transactions CSV file. Must exist and be readable.
/// * `output` - Any `Write` sink that the resulting accounts CSV will be
///   streamed into. Taking `impl Write` (rather than hard-coding `stdout`)
///   lets tests capture output into a `Vec<u8>` without touching the
///   filesystem or process I/O.
///
/// # Errors
///
/// Returns an error if `input` cannot be opened (e.g. missing file, lacking
/// read permission). The error chain includes the offending path.
pub fn run(input: &Path, output: impl Write) -> Result<()> {
    let file = File::open(input).with_context(|| format!("failed to open transactions file: {}", input.display()))?;
    let mut handler = UserAccountHandler::new();
    let mut rdr = csv::Reader::from_reader(file);
    for result in rdr.deserialize() {
        let event: TransactionEvent = result?;
        handler.handle(event)?;
    }
    let mut wtr = csv::Writer::from_writer(output);
    wtr.write_record(["available", "held", "total", "locked"])?;
    for account in handler.user_accounts().values() {
        wtr.serialize(account.state())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_with_missing_file_returns_error() {
        // Arrange: build a path that's guaranteed not to exist.
        let missing = Path::new("/definitely/not/a/real/path/transactions.csv");
        let mut output: Vec<u8> = Vec::new();

        // Act
        let result = run(missing, &mut output);

        // Assert: error message must reference the offending path so the CLI
        // user can see what went wrong.
        let err = result.expect_err("expected error for missing file");
        let msg = format!("{err:#}");
        assert!(
            msg.contains("transactions.csv"),
            "error message missing path context: {msg}"
        );
    }
}
