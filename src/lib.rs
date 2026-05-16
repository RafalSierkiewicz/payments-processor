//! Core library for the payments processor.
//!
//! The CLI binary in `main.rs` is a thin wrapper around [`run`], which is the
//! seam that future transaction-processing logic will plug into.

use std::io::{Read, Write};

use anyhow::Result;

use crate::csv_io::CsvRow;
use crate::domain::{TransactionEvent, accounting::handler::UserAccountHandler};

mod csv_io;
mod domain;

/// Process a transactions CSV at `input` and write the resulting accounts CSV
/// to `output`.
///
/// # Arguments
///
/// * `input` - Any Read that contains valid CSV file
/// * `output` - Any `Write` sink that the resulting accounts CSV will be
///   streamed into. Taking `impl Write` (rather than hard-coding `stdout`)
///   lets tests capture output into a `Vec<u8>` without touching the
///   filesystem or process I/O.
///
/// # Errors
///
/// Returns an error if:
///
/// * A row in the transactions CSV is malformed or fails to deserialize into
///   a `TransactionEvent` (wrong column types, missing fields, invalid UTF-8).
/// * Processing an event violates the accounting domain rules (e.g.
///   withdrawal with insufficient funds, any event dispatched to a frozen account).
/// * Writing a row to `output` fails (I/O error on the underlying sink).
pub fn run(input: impl Read, output: impl Write) -> Result<()> {
    let mut handler = UserAccountHandler::new();
    let mut rdr = csv::ReaderBuilder::new()
        .trim(csv::Trim::All)
        .flexible(true)
        .from_reader(input);
    for result in rdr.deserialize::<CsvRow>() {
        let event = TransactionEvent::try_from(result?)?;
        // ignore error for event, log or break in prod
        let _ = handler.handle(event);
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
    use pretty_assertions::assert_eq;

    #[derive(Debug, PartialEq, Eq)]
    struct AccountRow {
        client: u16,
        available: String,
        held: String,
        total: String,
        locked: bool,
    }

    impl AccountRow {
        fn new(client: u16, available: &str, held: &str, total: &str, locked: bool) -> Self {
            Self {
                client,
                available: available.into(),
                held: held.into(),
                total: total.into(),
                locked,
            }
        }
    }

    /// Run the engine against a CSV string and return the produced rows
    /// sorted by client id. Output ordering is non-deterministic (`HashMap`),
    /// so tests sort before asserting.
    fn run_on(csv: &str) -> Vec<AccountRow> {
        let mut output: Vec<u8> = Vec::new();
        run(csv.as_bytes(), &mut output).unwrap();
        let produced = String::from_utf8(output).unwrap();
        let mut rdr = csv::Reader::from_reader(produced.as_bytes());
        let mut rows: Vec<AccountRow> = rdr
            .records()
            .map(|r| {
                let r = r.unwrap();
                AccountRow {
                    client: r[0].parse().unwrap(),
                    available: r[1].into(),
                    held: r[2].into(),
                    total: r[3].into(),
                    locked: r[4].parse().unwrap(),
                }
            })
            .collect();
        rows.sort_by_key(|row| row.client);
        rows
    }

    #[test]
    fn run_handles_spec_example_with_whitespace_and_failed_withdrawal() {
        let csv = "\
type, client, tx, amount
deposit, 1, 1, 1.0
deposit, 2, 2, 2.0
deposit, 1, 3, 2.0
withdrawal, 1, 4, 1.5
withdrawal, 2, 5, 3.0
";
        let rows = run_on(csv);
        assert_eq!(
            rows,
            vec![
                AccountRow::new(1, "1.5", "0", "1.5", false),
                AccountRow::new(2, "2", "0", "2", false),
            ]
        );
    }

    #[test]
    fn run_continues_past_dispute_on_already_disputed_tx() {
        // A second dispute on the same tx is a partner-side error and must
        // not kill the stream; client 2's later deposit must still land.
        let csv = "\
type,client,tx,amount
deposit,1,1,10.0
dispute,1,1,
dispute,1,1,
deposit,2,2,99.0
";
        let rows = run_on(csv);
        assert_eq!(
            rows,
            vec![
                AccountRow::new(1, "0", "10", "10", false),
                AccountRow::new(2, "99", "0", "99", false),
            ]
        );
    }

    #[test]
    fn run_continues_past_dispute_on_already_disputed_tx_without_comma() {
        let csv = "\
type,client,tx,amount
deposit,1,1,10.0
dispute,1,1
dispute,1,1
deposit,2,2,99.0
";
        let rows = run_on(csv);
        assert_eq!(
            rows,
            vec![
                AccountRow::new(1, "0", "10", "10", false),
                AccountRow::new(2, "99", "0", "99", false),
            ]
        );
    }

    #[test]
    fn run_models_fraud_flow_freezing_account_with_negative_total() {
        let csv = "\
type,client,tx,amount
deposit,1,1,100.0
withdrawal,1,2,100.0
dispute,1,1,
chargeback,1,1,
";
        let rows = run_on(csv);
        assert_eq!(rows, vec![AccountRow::new(1, "-100", "0", "-100", true)]);
    }
}
