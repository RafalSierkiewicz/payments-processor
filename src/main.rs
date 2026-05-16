//! CLI entry point for the payments processor.
//!
//! Usage: `payments-processor <TRANSACTIONS_CSV>`
//!
//! The resulting accounts CSV is written to stdout, so callers redirect with
//! the shell: `cargo run -- transactions.csv > accounts.csv`.

use std::fs::File;
use std::io::{self, BufWriter};
use std::path::PathBuf;

use anyhow::{Context, Result};
use clap::Parser;

/// Parsed command-line arguments.
///
/// `clap`'s derive macro turns the field definitions below into argument
/// parsing, `--help`, and `--version` for free. (For Python folks: this is
/// the closest Rust equivalent to `argparse`/`click`, but the schema is the
/// type itself.)
#[derive(Debug, Parser)]
#[command(
    name = "payments-processor",
    version,
    about = "Process a transactions CSV and emit per-client account state on stdout."
)]
struct Args {
    /// Path to the input transactions CSV.
    input: PathBuf,
}

fn main() -> Result<()> {
    let args = Args::parse();

    // Locking stdout up-front avoids re-locking on every write, and wrapping
    // it in `BufWriter` amortizes syscalls once we actually emit rows.
    let stdout = io::stdout().lock();
    let output = BufWriter::new(stdout);
    let input = &args.input;
    let file = File::open(input).with_context(|| format!("failed to open transactions file: {}", input.display()))?;

    payments_processor::run(file, output)
}
