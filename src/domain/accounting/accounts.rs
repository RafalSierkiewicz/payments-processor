use std::collections::HashMap;

use crate::domain::{
    EventKind, TransactionId, UserId,
    accounting::{
        errors::AccountingError,
        funds::Funds,
        transactions::{RecordedTransaction, Transaction, TransactionStatus},
    },
};

#[derive(Debug)]
pub(crate) struct UserAccount {
    user_id: UserId,
    state: UserAccountState,
}

#[derive(Debug)]
enum UserAccountState {
    Active(ActiveAccount),
    Frozen(FrozenAccount),
}

#[derive(Debug)]
pub(crate) struct ActiveAccount {
    funds: Funds,
    recorded_txs: HashMap<TransactionId, RecordedTransaction>,
}

#[derive(Debug)]
pub(crate) struct FrozenAccount {
    last_known_funds: Funds,
    historical_txs: HashMap<TransactionId, RecordedTransaction>,
}

impl From<ActiveAccount> for FrozenAccount {
    fn from(active: ActiveAccount) -> Self {
        Self {
            last_known_funds: active.funds,
            historical_txs: active.recorded_txs,
        }
    }
}

enum HandleOutcome {
    StayActive,
    FreezeAccount,
}

impl ActiveAccount {
    pub fn handle(
        &mut self,
        id: TransactionId,
        event: EventKind,
    ) -> Result<HandleOutcome, AccountingError> {
        match event {
            EventKind::Deposit { amount } => {
                // idempotency check for deposit
                if self.recorded_txs.contains_key(&id) {
                    return Ok(HandleOutcome::StayActive);
                }
                self.funds.credit(amount);
                self.recorded_txs.insert(
                    id,
                    RecordedTransaction {
                        kind: Transaction::Deposit { amount },
                        status: TransactionStatus::Undisputed,
                    },
                );
                Ok(HandleOutcome::StayActive)
            }
            EventKind::Withdrawal { amount } => {
                // idempotency check for withdraw
                if self.recorded_txs.contains_key(&id) {
                    return Ok(HandleOutcome::StayActive);
                }
                self.funds.debit(amount)?;
                self.recorded_txs.insert(
                    id,
                    RecordedTransaction {
                        kind: Transaction::Withdrawal { amount },
                        status: TransactionStatus::Undisputed,
                    },
                );
                Ok(HandleOutcome::StayActive)
            }
            EventKind::Dispute => match self.recorded_txs.get_mut(&id) {
                Some(RecordedTransaction {
                    kind: Transaction::Deposit { amount },
                    status: status @ TransactionStatus::Undisputed,
                }) => {
                    self.funds.hold(*amount)?;
                    *status = TransactionStatus::Disputed;
                    Ok(HandleOutcome::StayActive)
                }
                Some(_) => Err(AccountingError::NotDisputable(id)),
                None => Ok(HandleOutcome::StayActive), // per spec, unknown referenced tx is silently ignored
            },
            EventKind::Resolve => match self.recorded_txs.get_mut(&id) {
                Some(RecordedTransaction {
                    kind: Transaction::Deposit { amount },
                    status: status @ TransactionStatus::Disputed,
                }) => {
                    self.funds.release(*amount)?;
                    *status = TransactionStatus::Resolved;
                    Ok(HandleOutcome::StayActive)
                }
                Some(_) => Err(AccountingError::NotDisputed(id)),
                None => Ok(HandleOutcome::StayActive), // per spec, unknown referenced tx is silently ignored
            },
            EventKind::Chargeback => match self.recorded_txs.get_mut(&id) {
                Some(RecordedTransaction {
                    kind: Transaction::Deposit { amount },
                    status: status @ TransactionStatus::Disputed,
                }) => {
                    self.funds.release(*amount)?;
                    *status = TransactionStatus::Chargedback;
                    Ok(HandleOutcome::FreezeAccount)
                }
                Some(_) => Err(AccountingError::NotDisputed(id)),
                None => Ok(HandleOutcome::StayActive), // per spec, unknown referenced tx is silently ignored
            },
        }
    }
}

impl UserAccount {
    pub(crate) fn init(user_id: UserId) -> Self {
        UserAccount {
            user_id,
            state: UserAccountState::Active(ActiveAccount {
                funds: Funds::default(),
                recorded_txs: HashMap::new(),
            }),
        }
    }

    pub(crate) fn dispatch(
        self,
        id: TransactionId,
        event: EventKind,
    ) -> Result<Self, AccountingError> {
        let Self { user_id, state } = self;
        match state {
            UserAccountState::Frozen(_) => Err(AccountingError::AccountFrozen),
            UserAccountState::Active(mut active) => match active.handle(id, event)? {
                HandleOutcome::FreezeAccount => Ok(Self {
                    user_id,
                    state: UserAccountState::Frozen(active.into()),
                }),
                HandleOutcome::StayActive => Ok(Self {
                    user_id,
                    state: UserAccountState::Active(active),
                }),
            },
        }
    }
}
