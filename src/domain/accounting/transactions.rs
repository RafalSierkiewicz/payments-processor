use rust_decimal::Decimal;

#[derive(Debug, Clone, Copy)]
pub(crate) struct RecordedTransaction {
    pub kind: Transaction,
    pub status: TransactionStatus,
}

/// A newly recorded transaction always starts undisputed.
impl From<Transaction> for RecordedTransaction {
    fn from(kind: Transaction) -> Self {
        Self {
            kind,
            status: TransactionStatus::Undisputed,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Transaction {
    Deposit { amount: Decimal },
    Withdrawal { amount: Decimal },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransactionStatus {
    /// No dispute in flight. Initial state, and the state after a resolve.
    Undisputed,
    /// Dispute opened; funds equal to the tx amount are currently held.
    Disputed,
    /// Dispute resolved; funds released
    Resolved,
    Chargedback,
}
