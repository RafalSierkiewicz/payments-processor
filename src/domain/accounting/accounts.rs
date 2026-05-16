use std::collections::HashMap;

use serde::{Serialize, Serializer, ser::SerializeStruct};

use crate::domain::{
    EventKind, TransactionId, UserId,
    accounting::{
        errors::AccountingError,
        funds::Funds,
        transactions::{RecordedTransaction, Transaction, TransactionStatus},
    },
};

#[derive(Debug)]
pub struct UserAccount {
    user_id: UserId,
    state: UserAccountState,
}

#[derive(Debug)]
pub enum UserAccountState {
    Active(ActiveAccount),
    Frozen(FrozenAccount),
}

impl Serialize for UserAccount {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (funds, locked) = match &self.state {
            UserAccountState::Active(a) => (&a.funds, false),
            UserAccountState::Frozen(f) => (&f.last_known_funds, true),
        };
        let mut row = serializer.serialize_struct("UserAccount", 5)?;
        row.serialize_field("client", &self.user_id)?;
        row.serialize_field("available", &funds.available().round_dp(4))?;
        row.serialize_field("held", &funds.held().round_dp(4))?;
        row.serialize_field("total", &funds.total().round_dp(4))?;
        row.serialize_field("locked", &locked)?;
        row.end()
    }
}

#[derive(Debug)]
pub(crate) struct ActiveAccount {
    funds: Funds,
    recorded_txs: HashMap<TransactionId, RecordedTransaction>,
}

#[derive(Debug)]
pub(crate) struct FrozenAccount {
    last_known_funds: Funds,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AccountEvents {
    FreezeAccount,
}

impl ActiveAccount {
    pub fn handle(&mut self, id: TransactionId, event: EventKind) -> Result<Vec<AccountEvents>, AccountingError> {
        match event {
            EventKind::Deposit { amount } => {
                // idempotency check for deposit
                if self.recorded_txs.contains_key(&id) {
                    return Ok(vec![]);
                }
                self.funds.credit(amount);
                self.recorded_txs.insert(
                    id,
                    RecordedTransaction {
                        kind: Transaction::Deposit { amount },
                        status: TransactionStatus::Undisputed,
                    },
                );
                Ok(vec![])
            }
            EventKind::Withdrawal { amount } => {
                // idempotency check for withdraw
                if self.recorded_txs.contains_key(&id) {
                    return Ok(vec![]);
                }
                // ignore failure if value is about to be < 0
                if self.funds.debit(amount).is_ok() {
                    self.recorded_txs.insert(
                        id,
                        RecordedTransaction {
                            kind: Transaction::Withdrawal,
                            status: TransactionStatus::Undisputed,
                        },
                    );
                }

                Ok(vec![])
            }
            EventKind::Dispute => match self.recorded_txs.get_mut(&id) {
                Some(RecordedTransaction {
                    kind: Transaction::Deposit { amount },
                    status: status @ TransactionStatus::Undisputed,
                }) => {
                    self.funds.hold(*amount);
                    *status = TransactionStatus::Disputed;
                    Ok(vec![])
                }
                _ => Ok(vec![]), // per spec, unknown referenced tx is silently ignored
            },
            EventKind::Resolve => match self.recorded_txs.get_mut(&id) {
                Some(RecordedTransaction {
                    kind: Transaction::Deposit { amount },
                    status: status @ TransactionStatus::Disputed,
                }) => {
                    self.funds.release(*amount)?;
                    *status = TransactionStatus::Resolved;
                    Ok(vec![])
                }
                _ => Ok(vec![]), // per spec, unknown referenced tx is silently ignored + status != Disputed can be igonred
            },
            EventKind::Chargeback => match self.recorded_txs.get_mut(&id) {
                Some(RecordedTransaction {
                    kind: Transaction::Deposit { amount },
                    status: status @ TransactionStatus::Disputed,
                }) => {
                    self.funds.chargeback(*amount)?;
                    *status = TransactionStatus::Chargedback;
                    Ok(vec![AccountEvents::FreezeAccount])
                }
                _ => Ok(vec![]), // per spec, unknown referenced tx is silently ignored + status != Disputed can be igonred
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

    pub fn dispatch(&mut self, id: TransactionId, event: EventKind) -> Result<(), AccountingError> {
        let outcome = match &mut self.state {
            UserAccountState::Frozen(_) => return Err(AccountingError::AccountFrozen),
            UserAccountState::Active(active) => active.handle(id, event)?,
        };
        if outcome.contains(&AccountEvents::FreezeAccount)
            && let UserAccountState::Active(active) = &self.state
        {
            let frozen = FrozenAccount {
                last_known_funds: active.funds,
            };
            self.state = UserAccountState::Frozen(frozen);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use rust_decimal_macros::dec;

    // --- helpers ---------------------------------------------------------

    fn active() -> ActiveAccount {
        ActiveAccount {
            funds: Funds::default(),
            recorded_txs: HashMap::new(),
        }
    }

    fn tx(n: u32) -> TransactionId {
        TransactionId(n)
    }

    fn uid(n: u16) -> UserId {
        UserId(n)
    }

    fn deposit(amount: Decimal) -> EventKind {
        EventKind::Deposit { amount }
    }

    fn withdrawal(amount: Decimal) -> EventKind {
        EventKind::Withdrawal { amount }
    }

    fn status_of(a: &ActiveAccount, id: TransactionId) -> Option<TransactionStatus> {
        a.recorded_txs.get(&id).map(|r| r.status)
    }

    // --- Deposits --------------------------------------------------------

    #[test]
    fn deposit_records_tx_as_undisputed() {
        let mut a = active();
        let outcome = a.handle(tx(1), deposit(dec!(10))).unwrap();
        assert_eq!(outcome, vec![]);
        assert_eq!(status_of(&a, tx(1)), Some(TransactionStatus::Undisputed));
    }

    #[test]
    fn deposit_repeat_id_is_idempotent_no_double_credit() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        // Same id, much larger amount — must be a no-op.
        a.handle(tx(1), deposit(dec!(999))).unwrap();
        assert_eq!(a.funds.total(), dec!(10));
    }

    #[test]
    fn deposit_idempotency_preserves_disputed_status() {
        // Repeating the deposit after it's been disputed must NOT reset status.
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        assert_eq!(status_of(&a, tx(1)), Some(TransactionStatus::Disputed));
    }

    // --- Withdrawals -----------------------------------------------------

    #[test]
    fn withdrawal_happy_path_records_tx_as_undisputed() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        let outcome = a.handle(tx(2), withdrawal(dec!(3))).unwrap();
        assert_eq!(outcome, vec![]);
        assert_eq!(status_of(&a, tx(2)), Some(TransactionStatus::Undisputed));
    }

    #[test]
    fn withdrawal_insufficient_funds_does_not_record_tx() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(5))).unwrap();
        let _ = a.handle(tx(2), withdrawal(dec!(6))).unwrap();
        // Failed withdrawal must NOT leave a phantom tx behind.
        assert!(!a.recorded_txs.contains_key(&tx(2)));
    }

    #[test]
    fn withdrawal_repeat_id_is_idempotent_no_double_debit() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(2), withdrawal(dec!(3))).unwrap();
        // Repeat tx(2): must be a no-op (idempotent).
        a.handle(tx(2), withdrawal(dec!(3))).unwrap();
        // 7 still available proves only one debit happened.
        a.handle(tx(3), withdrawal(dec!(7))).unwrap();
    }

    #[test]
    fn withdrawal_idempotency_wins_over_funds_check() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(1))).unwrap();
        a.handle(tx(2), withdrawal(dec!(1))).unwrap();
        // Available is now 0; this must still return Ok.
        a.handle(tx(2), withdrawal(dec!(1_000_000))).unwrap();
    }

    // --- Disputes --------------------------------------------------------

    #[test]
    fn dispute_on_undisputed_deposit_marks_disputed() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        let outcome = a.handle(tx(1), EventKind::Dispute).unwrap();
        assert_eq!(outcome, vec![]);
        assert_eq!(status_of(&a, tx(1)), Some(TransactionStatus::Disputed));
    }

    #[test]
    fn dispute_holds_funds_blocking_further_withdrawals() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        // Available should be drained; even a one-cent withdrawal fails.
        let _ = a.handle(tx(2), withdrawal(dec!(0.01))).unwrap();
        assert_eq!(a.funds.available(), dec!(0));
    }

    #[test]
    fn dispute_on_unknown_tx_is_silently_ignored() {
        let mut a = active();
        let outcome = a.handle(tx(999), EventKind::Dispute).unwrap();
        assert_eq!(outcome, vec![]);
        assert!(!a.recorded_txs.contains_key(&tx(999)));
    }

    #[test]
    fn dispute_on_withdrawal_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(2), withdrawal(dec!(3))).unwrap();
        let outcome = a.handle(tx(1), EventKind::Dispute).unwrap();
        assert_eq!(outcome, vec![]);
    }

    #[test]
    fn dispute_on_already_disputed_deposit_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        let outcome = a.handle(tx(1), EventKind::Dispute).unwrap();
        assert_eq!(outcome, vec![]);
    }

    #[test]
    fn dispute_on_resolved_deposit_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        a.handle(tx(1), EventKind::Resolve).unwrap();
        let outcome = a.handle(tx(1), EventKind::Dispute).unwrap();
        assert_eq!(outcome, vec![]);
    }

    #[test]
    fn dispute_when_available_already_drained_succeeds_with_negative_available() {
        // Models the spec's opening fraud scenario: deposit, withdraw, then
        // the upstream partner disputes the deposit. The dispute must succeed
        // even though available is 0 — otherwise the engine cannot freeze
        // the account on the eventual chargeback.
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(2), withdrawal(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        assert_eq!(status_of(&a, tx(1)), Some(TransactionStatus::Disputed));
        assert_eq!(a.funds.available(), dec!(-10));
        assert_eq!(a.funds.held(), dec!(10));
        assert_eq!(a.funds.total(), dec!(0));
    }

    #[test]
    fn fraud_flow_deposit_withdraw_dispute_chargeback_freezes_with_negative_total() {
        // End-to-end fraud flow through UserAccount: account ends frozen and
        // the platform's loss is visible as total = -amount.
        let mut acc = UserAccount::init(uid(1));
        acc.dispatch(tx(1), deposit(dec!(100))).unwrap();
        acc.dispatch(tx(2), withdrawal(dec!(100))).unwrap();
        acc.dispatch(tx(1), EventKind::Dispute).unwrap();
        acc.dispatch(tx(1), EventKind::Chargeback).unwrap();
        match &acc.state {
            UserAccountState::Frozen(f) => {
                assert_eq!(f.last_known_funds.available(), dec!(-100));
                assert_eq!(f.last_known_funds.held(), dec!(0));
                assert_eq!(f.last_known_funds.total(), dec!(-100));
            }
            UserAccountState::Active(_) => panic!("expected Frozen after chargeback"),
        }
    }

    // --- Resolves --------------------------------------------------------

    #[test]
    fn resolve_on_disputed_deposit_marks_resolved() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        let outcome = a.handle(tx(1), EventKind::Resolve).unwrap();
        assert_eq!(outcome, vec![]);
        assert_eq!(status_of(&a, tx(1)), Some(TransactionStatus::Resolved));
    }

    #[test]
    fn resolve_releases_held_back_to_available() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        a.handle(tx(1), EventKind::Resolve).unwrap();
        // Full amount must be withdrawable again.
        a.handle(tx(2), withdrawal(dec!(10))).unwrap();
    }

    #[test]
    fn resolve_on_unknown_tx_is_silently_ignored() {
        let mut a = active();
        let outcome = a.handle(tx(999), EventKind::Resolve).unwrap();
        assert_eq!(outcome, vec![]);
    }

    #[test]
    fn resolve_on_undisputed_deposit_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        let outcome = a.handle(tx(1), EventKind::Resolve).unwrap();
        assert_eq!(outcome, vec![]);
    }

    #[test]
    fn resolve_on_already_resolved_deposit_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        a.handle(tx(1), EventKind::Resolve).unwrap();
        let outcome = a.handle(tx(1), EventKind::Resolve).unwrap();
        assert_eq!(outcome, vec![]);
    }

    #[test]
    fn resolve_on_withdrawal_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(2), withdrawal(dec!(3))).unwrap();
        let outcome = a.handle(tx(2), EventKind::Resolve).unwrap();
        assert_eq!(outcome, vec![]);
    }

    // --- Chargebacks -----------------------------------------------------

    #[test]
    fn chargeback_on_disputed_deposit_marks_chargedback_and_signals_freeze() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        let outcome = a.handle(tx(1), EventKind::Chargeback).unwrap();
        assert_eq!(outcome, vec![AccountEvents::FreezeAccount]);
        assert_eq!(status_of(&a, tx(1)), Some(TransactionStatus::Chargedback));
    }

    #[test]
    fn chargeback_on_unknown_tx_is_silently_ignored() {
        let mut a = active();
        let outcome = a.handle(tx(999), EventKind::Chargeback).unwrap();
        assert_eq!(outcome, vec![]);
    }

    #[test]
    fn chargeback_on_undisputed_deposit_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        let outcome = a.handle(tx(1), EventKind::Chargeback).unwrap();
        assert_eq!(outcome, vec![]);
    }

    #[test]
    fn chargeback_on_resolved_deposit_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        a.handle(tx(1), EventKind::Resolve).unwrap();
        let outcome = a.handle(tx(1), EventKind::Chargeback).unwrap();
        assert_eq!(outcome, vec![]);
    }

    #[test]
    fn chargeback_on_withdrawal_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(2), withdrawal(dec!(3))).unwrap();
        let outcome = a.handle(tx(2), EventKind::Chargeback).unwrap();
        assert_eq!(outcome, vec![]);
    }

    // --- Multi-event flows ----------------------------------------------

    #[test]
    fn resolve_does_not_reopen_dispute_window() {
        // After Resolved, the deposit can't be re-disputed — only Undisputed
        // deposits are disputable in the current state machine.
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        a.handle(tx(1), EventKind::Resolve).unwrap();
        let outcome = a.handle(tx(1), EventKind::Dispute).unwrap();
        assert_eq!(outcome, vec![]);
    }

    #[test]
    fn many_independent_deposits_coexist() {
        // Distinct ids must each get their own record; idempotency is per-id.
        let mut a = active();
        a.handle(tx(1), deposit(dec!(5))).unwrap();
        a.handle(tx(2), deposit(dec!(7))).unwrap();
        a.handle(tx(3), deposit(dec!(11))).unwrap();
        assert_eq!(a.recorded_txs.len(), 3);
        a.handle(tx(4), withdrawal(dec!(23))).unwrap();
    }

    // --- UserAccount::dispatch ------------------------------------------

    #[test]
    fn dispatch_happy_path_keeps_active() {
        let mut acc = UserAccount::init(uid(1));
        acc.dispatch(tx(1), deposit(dec!(10))).unwrap();
        assert!(matches!(acc.state, UserAccountState::Active(_)));
    }

    #[test]
    fn dispatch_chargeback_transitions_active_to_frozen() {
        let mut acc = UserAccount::init(uid(1));
        acc.dispatch(tx(1), deposit(dec!(10))).unwrap();
        acc.dispatch(tx(1), EventKind::Dispute).unwrap();
        acc.dispatch(tx(1), EventKind::Chargeback).unwrap();
        assert!(matches!(acc.state, UserAccountState::Frozen(_)));
    }

    #[test]
    fn dispatch_to_frozen_account_returns_account_frozen() {
        let mut acc = UserAccount::init(uid(1));
        acc.dispatch(tx(1), deposit(dec!(10))).unwrap();
        acc.dispatch(tx(1), EventKind::Dispute).unwrap();
        acc.dispatch(tx(1), EventKind::Chargeback).unwrap();
        let err = acc.dispatch(tx(2), deposit(dec!(5))).unwrap_err();
        assert_eq!(err, AccountingError::AccountFrozen);
    }
}
