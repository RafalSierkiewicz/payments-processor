//! Core library for the payments processor.
//!
//! The CLI binary in `main.rs` is a thin wrapper around [`run`], which is the
//! seam that future transaction-processing logic will plug into.

use std::fs::File;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};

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
pub fn run(input: &Path, _output: impl Write) -> Result<()> {
    // Opening (rather than just `Path::exists`) ensures we surface permission
    // errors and other I/O issues now, not after processing starts.
    let _file = File::open(input).with_context(|| format!("failed to open transactions file: {}", input.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::NamedTempFile;

    #[test]
    fn run_with_existing_file_writes_nothing() {
        // Arrange: create a temp file that satisfies the "input exists" check.
        let mut file = NamedTempFile::new().expect("create temp file");
        // Some content so the file is non-empty; `run` ignores it for now.
        writeln!(file, "type,client,tx,amount").expect("write header");

        let mut output: Vec<u8> = Vec::new();

        // Act
        let result = run(file.path(), &mut output);

        // Assert
        assert!(result.is_ok(), "run failed: {:?}", result.err());
        assert!(output.is_empty(), "expected empty output, got {output:?}");
    }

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
