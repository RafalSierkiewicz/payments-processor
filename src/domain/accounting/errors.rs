use thiserror::Error;

use crate::domain::TransactionId;

/// Errors produced by the accounting domain.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AccountingError {
    /// Operation would drive `available` or `held` below zero.
    #[error("insufficient funds")]
    InsufficientFunds,

    /// Dispute targeted a transaction that is not an undisputed deposit.
    #[error("transaction {0:?} is not a disputable deposit")]
    NotDisputable(TransactionId),

    /// Resolve/Chargeback targeted a transaction that is not a disputed deposit.
    #[error("transaction {0:?} is not a disputed deposit")]
    NotDisputed(TransactionId),

    /// Any event dispatched to a frozen account is rejected.
    #[error("account is frozen")]
    AccountFrozen,
}
