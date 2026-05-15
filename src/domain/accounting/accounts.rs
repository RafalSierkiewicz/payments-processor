use std::collections::HashMap;

use crate::domain::{
    EventKind, TransactionId, UserId,
    accounting::{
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
    pub fn handle(&mut self, id: TransactionId, event: EventKind) -> anyhow::Result<HandleOutcome> {
        match event {
            EventKind::Deposit { amount } => {
                // idempotency check for deposit
                if self.recorded_txs.contains_key(&id) {
                    anyhow::bail!("already exists");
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
                    anyhow::bail!("already exists");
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
            EventKind::Dispute => {
                match self.recorded_txs.get_mut(&id) {
                    Some(RecordedTransaction {
                        kind: Transaction::Deposit { amount },
                        status: status @ TransactionStatus::Undisputed,
                    }) => {
                        self.funds.hold(*amount)?;
                        *status = TransactionStatus::Disputed;
                        Ok(HandleOutcome::StayActive)
                    }
                    Some(tx) => anyhow::bail!("tx {id:?} is not a disputable deposit. state {tx:?}"),
                    None => Ok(HandleOutcome::StayActive), // per spec, unknown referenced tx is silently ignored
                }
            }
            EventKind::Resolve => match self.recorded_txs.get_mut(&id) {
                Some(RecordedTransaction {
                    kind: Transaction::Deposit { amount },
                    status: status @ TransactionStatus::Disputed,
                }) => {
                    self.funds.release(*amount)?;
                    *status = TransactionStatus::Resolved;
                    Ok(HandleOutcome::StayActive)
                }
                Some(tx) => anyhow::bail!("tx {id:?} is not a resolvable deposit. state {tx:?}"),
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
                Some(tx) => anyhow::bail!("tx {id:?} is not a resolvable deposit. state {tx:?}"),
                None => Ok(HandleOutcome::StayActive), // per spec, unknown referenced tx is silently ignored
            },
        }
    }
}

impl UserAccount {
    pub(crate) fn init(user_id: UserId) -> Self {
        UserAccount {
            user_id: user_id,
            state: UserAccountState::Active(ActiveAccount {
                funds: Funds::default(),
                recorded_txs: HashMap::new(),
            }),
        }
    }

    pub(crate) fn dispatch(self, id: TransactionId, event: EventKind) -> anyhow::Result<Self> {
        let Self { user_id, state } = self;
        match state {
            UserAccountState::Frozen(_) => Err(anyhow::anyhow!("account frozen")),
            UserAccountState::Active(mut active) => match active.handle(id, event) {
                Ok(HandleOutcome::FreezeAccount) => Ok(Self {
                    user_id: user_id,
                    state: UserAccountState::Frozen(active.into()),
                }),
                Ok(HandleOutcome::StayActive) => Ok(Self {
                    user_id: user_id,
                    state: UserAccountState::Active(active),
                }),
                Err(err) => Err(err),
            },
        }
    }
}
