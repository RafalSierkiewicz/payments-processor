use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

mod accounting;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UserId(u16);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TransactionId(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TransactionEvent {
    pub client: UserId,
    pub tx: TransactionId,
    pub kind: EventKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
