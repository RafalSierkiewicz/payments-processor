use rust_decimal::Decimal;
use serde::Serialize;

pub mod accounting;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
pub struct UserId(u16);

impl From<u16> for UserId {
    fn from(id: u16) -> Self {
        Self(id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TransactionId(u32);

impl From<u32> for TransactionId {
    fn from(id: u32) -> Self {
        Self(id)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransactionEvent {
    pub client: UserId,
    pub tx: TransactionId,
    pub kind: EventKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// Credit to the client: increases available and total funds.
    Deposit { amount: Decimal },
    /// Debit from the client: decreases available and total funds.
    Withdrawal { amount: Decimal },
    /// Client claims the referenced transaction was erroneous;
    /// funds equal to its amount move from available to held.
    Dispute,
    /// Dispute is resolved in the client's favor: held funds return to available.
    Resolve,
    /// Dispute is finalized against the client: held funds are removed and the account is locked.
    Chargeback,
}
