use anyhow::{Context, Result};
use rust_decimal::Decimal;
use serde::Deserialize;

use crate::domain::{EventKind, TransactionEvent};

#[derive(Deserialize, Debug, PartialEq, Eq)]
pub(crate) struct CsvRow {
    #[serde(rename = "type")]
    kind: TransactionType,
    client: u16,
    tx: u32,
    amount: Option<Decimal>,
}

#[derive(Deserialize, Debug, PartialEq, Eq)]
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
