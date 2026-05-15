//! Core library for the payments processor.
//!
//! The CLI binary in `main.rs` is a thin wrapper around [`run`], which is the
//! seam that future transaction-processing logic will plug into.

use std::fs::File;
use std::io::Write;
use std::path::Path;

use anyhow::{Context, Result};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::domain::{EventKind, TransactionEvent, UserId, accounting::handler::UserAccountHandler};

mod domain;

#[derive(Deserialize)]
struct CsvRow {
    #[serde(rename = "type")]
    kind: TransactionType,
    client: u16,
    tx: u32,
    amount: Option<Decimal>,
}
#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum TransactionType {
    Deposit,
    Withdrawal,
    Dispute,
    Resolve,
    Chargeback,
}

impl TryFrom<CsvRow> for TransactionEvent {
    type Error = anyhow::Error;

    /// Convert a raw CSV row into a domain `TransactionEvent`.
    ///
    /// # Errors
    ///
    /// Returns an error if the row is a `Deposit` or `Withdrawal` without an
    /// `amount` column. For `Dispute`, `Resolve`, and `Chargeback`, any
    /// `amount` present in the source row is ignored (those events carry no
    /// monetary value of their own — they reference an earlier `tx`).
    fn try_from(row: CsvRow) -> Result<Self> {
        let kind = match row.kind {
            TransactionType::Deposit => EventKind::Deposit {
                amount: row.amount.context("deposit row is missing an amount")?,
            },
            TransactionType::Withdrawal => EventKind::Withdrawal {
                amount: row.amount.context("withdrawal row is missing an amount")?,
            },
            TransactionType::Dispute => EventKind::Dispute,
            TransactionType::Resolve => EventKind::Resolve,
            TransactionType::Chargeback => EventKind::Chargeback,
        };
        Ok(TransactionEvent {
            client: row.client.into(),
            tx: row.tx.into(),
            kind,
        })
    }
}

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
/// Returns an error if:
///
/// * `input` cannot be opened (e.g. missing file, lacking read permission).
///   The error chain includes the offending path.
/// * A row in the transactions CSV is malformed or fails to deserialize into
///   a `TransactionEvent` (wrong column types, missing fields, invalid UTF-8).
/// * Processing an event violates the accounting domain rules (e.g.
///   withdrawal with insufficient funds, dispute on a non-disputable
///   transaction, any event dispatched to a frozen account).
/// * Writing a row to `output` fails (I/O error on the underlying sink).
pub fn run(input: &Path, output: impl Write) -> Result<()> {
    let file = File::open(input).with_context(|| format!("failed to open transactions file: {}", input.display()))?;
    let mut handler = UserAccountHandler::new();
    let mut rdr = csv::Reader::from_reader(file);
    for result in rdr.deserialize::<CsvRow>() {
        let event = TransactionEvent::try_from(result?)?;
        handler.handle(event)?;
    }
    let mut wtr = csv::Writer::from_writer(output);
    for account in handler.user_accounts().values() {
        wtr.serialize(account)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_processes_sample_csv() {
        use std::io::Write as _;
        use tempfile::NamedTempFile;

        let csv = "\
type,client,tx,amount
deposit,1,1,1.0
deposit,2,2,2.0
deposit,1,3,2.0
withdrawal,1,4,1.5
withdrawal,2,5,1.0
";
        let mut input = NamedTempFile::new().unwrap();
        input.write_all(csv.as_bytes()).unwrap();

        let mut output: Vec<u8> = Vec::new();
        run(input.path(), &mut output).unwrap();

        let produced = String::from_utf8(output).unwrap();
        let mut rdr = csv::Reader::from_reader(produced.as_bytes());
        let mut rows: Vec<(u16, String, String, String, bool)> = rdr
            .records()
            .map(|r| {
                let r = r.unwrap();
                (
                    r[0].parse().unwrap(),
                    r[1].into(),
                    r[2].into(),
                    r[3].into(),
                    r[4].parse().unwrap(),
                )
            })
            .collect();
        rows.sort_by_key(|(client, ..)| *client);

        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], (1, "1.5".into(), "0".into(), "1.5".into(), false));
        assert_eq!(rows[1], (2, "1".into(), "0".into(), "1".into(), false));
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
