use thiserror::Error;

/// Errors produced by the accounting domain.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum AccountingError {
    /// Operation would drive `available` or `held` below zero.
    #[error("insufficient funds")]
    InsufficientFunds,

    /// Any event dispatched to a frozen account is rejected.
    #[error("account is frozen")]
    AccountFrozen,
}
