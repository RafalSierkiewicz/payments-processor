use rust_decimal::Decimal;

#[derive(Debug, Clone, Copy)]
pub(crate) struct RecordedTransaction {
    pub kind: Transaction,
    pub status: TransactionStatus,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Transaction {
    Deposit { amount: Decimal },
    Withdrawal,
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
