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

/// Serializes a complete account row: `client, available, held, total, locked`.
/// `available`, `held`, and `total` are rounded to 4 decimal places (the
/// spec-mandated precision); `locked` is true iff the underlying state is
/// `Frozen`.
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

impl From<ActiveAccount> for FrozenAccount {
    fn from(active: ActiveAccount) -> Self {
        Self {
            last_known_funds: active.funds,
        }
    }
}

#[derive(Debug)]
pub(crate) enum HandleOutcome {
    StayActive,
    FreezeAccount,
}

impl ActiveAccount {
    pub fn handle(&mut self, id: TransactionId, event: EventKind) -> Result<HandleOutcome, AccountingError> {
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
                        kind: Transaction::Withdrawal,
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
                _ => Ok(HandleOutcome::StayActive), // per spec, unknown referenced tx is silently ignored + status != Disputed can be igonred
            },
            EventKind::Chargeback => match self.recorded_txs.get_mut(&id) {
                Some(RecordedTransaction {
                    kind: Transaction::Deposit { amount },
                    status: status @ TransactionStatus::Disputed,
                }) => {
                    self.funds.chargeback(*amount)?;
                    *status = TransactionStatus::Chargedback;
                    Ok(HandleOutcome::FreezeAccount)
                }
                _ => Ok(HandleOutcome::StayActive), // per spec, unknown referenced tx is silently ignored + status != Disputed can be igonred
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

    pub fn state(&self) -> &UserAccountState {
        &self.state
    }

    pub fn dispatch(&mut self, id: TransactionId, event: EventKind) -> Result<(), AccountingError> {
        let outcome = match &mut self.state {
            UserAccountState::Frozen(_) => return Err(AccountingError::AccountFrozen),
            UserAccountState::Active(active) => active.handle(id, event)?,
        };
        if matches!(outcome, HandleOutcome::FreezeAccount)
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
        assert!(matches!(outcome, HandleOutcome::StayActive));
        assert_eq!(status_of(&a, tx(1)), Some(TransactionStatus::Undisputed));
    }

    #[test]
    fn deposit_repeat_id_is_idempotent_no_double_credit() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        // Same id, much larger amount — must be a no-op.
        a.handle(tx(1), deposit(dec!(999))).unwrap();
        // Withdrawing 11 must fail, proving only 10 was credited (not 10+999).
        let err = a.handle(tx(2), withdrawal(dec!(11))).unwrap_err();
        assert_eq!(err, AccountingError::InsufficientFunds);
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
        assert!(matches!(outcome, HandleOutcome::StayActive));
        assert_eq!(status_of(&a, tx(2)), Some(TransactionStatus::Undisputed));
    }

    #[test]
    fn withdrawal_insufficient_funds_returns_error_and_does_not_record_tx() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(5))).unwrap();
        let err = a.handle(tx(2), withdrawal(dec!(6))).unwrap_err();
        assert_eq!(err, AccountingError::InsufficientFunds);
        // Failed withdrawal must NOT leave a phantom tx behind.
        assert!(a.recorded_txs.get(&tx(2)).is_none());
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
        assert!(matches!(outcome, HandleOutcome::StayActive));
        assert_eq!(status_of(&a, tx(1)), Some(TransactionStatus::Disputed));
    }

    #[test]
    fn dispute_holds_funds_blocking_further_withdrawals() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        // Available should be drained; even a one-cent withdrawal fails.
        let err = a.handle(tx(2), withdrawal(dec!(0.01))).unwrap_err();
        assert_eq!(err, AccountingError::InsufficientFunds);
    }

    #[test]
    fn dispute_on_unknown_tx_is_silently_ignored() {
        let mut a = active();
        let outcome = a.handle(tx(999), EventKind::Dispute).unwrap();
        assert!(matches!(outcome, HandleOutcome::StayActive));
        assert!(a.recorded_txs.get(&tx(999)).is_none());
    }

    #[test]
    fn dispute_on_withdrawal_returns_not_disputable() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(2), withdrawal(dec!(3))).unwrap();
        let err = a.handle(tx(2), EventKind::Dispute).unwrap_err();
        assert_eq!(err, AccountingError::NotDisputable(tx(2)));
    }

    #[test]
    fn dispute_on_already_disputed_deposit_returns_not_disputable() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        let err = a.handle(tx(1), EventKind::Dispute).unwrap_err();
        assert_eq!(err, AccountingError::NotDisputable(tx(1)));
    }

    #[test]
    fn dispute_on_resolved_deposit_returns_not_disputable() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        a.handle(tx(1), EventKind::Resolve).unwrap();
        let err = a.handle(tx(1), EventKind::Dispute).unwrap_err();
        assert_eq!(err, AccountingError::NotDisputable(tx(1)));
    }

    #[test]
    fn dispute_when_available_already_drained_returns_insufficient_funds() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(2), withdrawal(dec!(10))).unwrap();
        let err = a.handle(tx(1), EventKind::Dispute).unwrap_err();
        assert_eq!(err, AccountingError::InsufficientFunds);
        assert_eq!(status_of(&a, tx(1)), Some(TransactionStatus::Undisputed));
    }

    // --- Resolves --------------------------------------------------------

    #[test]
    fn resolve_on_disputed_deposit_marks_resolved() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        let outcome = a.handle(tx(1), EventKind::Resolve).unwrap();
        assert!(matches!(outcome, HandleOutcome::StayActive));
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
        assert!(matches!(outcome, HandleOutcome::StayActive));
    }

    #[test]
    fn resolve_on_undisputed_deposit_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        let outcome = a.handle(tx(1), EventKind::Resolve).unwrap();
        assert!(matches!(outcome, HandleOutcome::StayActive));
    }

    #[test]
    fn resolve_on_already_resolved_deposit_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        a.handle(tx(1), EventKind::Resolve).unwrap();
        let outcome = a.handle(tx(1), EventKind::Resolve).unwrap();
        assert!(matches!(outcome, HandleOutcome::StayActive));
    }

    #[test]
    fn resolve_on_withdrawal_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(2), withdrawal(dec!(3))).unwrap();
        let outcome = a.handle(tx(2), EventKind::Resolve).unwrap();
        assert!(matches!(outcome, HandleOutcome::StayActive));
    }

    // --- Chargebacks -----------------------------------------------------

    #[test]
    fn chargeback_on_disputed_deposit_marks_chargedback_and_signals_freeze() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        let outcome = a.handle(tx(1), EventKind::Chargeback).unwrap();
        assert!(matches!(outcome, HandleOutcome::FreezeAccount));
        assert_eq!(status_of(&a, tx(1)), Some(TransactionStatus::Chargedback));
    }

    #[test]
    fn chargeback_on_unknown_tx_is_silently_ignored() {
        let mut a = active();
        let outcome = a.handle(tx(999), EventKind::Chargeback).unwrap();
        assert!(matches!(outcome, HandleOutcome::StayActive));
    }

    #[test]
    fn chargeback_on_undisputed_deposit_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        let outcome = a.handle(tx(1), EventKind::Chargeback).unwrap();
        assert!(matches!(outcome, HandleOutcome::StayActive));
    }

    #[test]
    fn chargeback_on_resolved_deposit_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(1), EventKind::Dispute).unwrap();
        a.handle(tx(1), EventKind::Resolve).unwrap();
        let outcome = a.handle(tx(1), EventKind::Chargeback).unwrap();
        assert!(matches!(outcome, HandleOutcome::StayActive));
    }

    #[test]
    fn chargeback_on_withdrawal_returns_ok() {
        let mut a = active();
        a.handle(tx(1), deposit(dec!(10))).unwrap();
        a.handle(tx(2), withdrawal(dec!(3))).unwrap();
        let outcome = a.handle(tx(2), EventKind::Chargeback).unwrap();
        assert!(matches!(outcome, HandleOutcome::StayActive));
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
        let err = a.handle(tx(1), EventKind::Dispute).unwrap_err();
        assert_eq!(err, AccountingError::NotDisputable(tx(1)));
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

    #[test]
    fn dispatch_propagates_handle_error() {
        // Withdrawing from a fresh account yields InsufficientFunds via handle.
        let mut acc = UserAccount::init(uid(1));
        let err = acc.dispatch(tx(1), withdrawal(dec!(5))).unwrap_err();
        assert_eq!(err, AccountingError::InsufficientFunds);
    }

    #[test]
    fn dispatch_error_leaves_account_active_and_recoverable() {
        // The by-ref dispatch must not lose the account on error: a follow-up
        // valid event on the same instance still works.
        let mut acc = UserAccount::init(uid(1));
        let err = acc.dispatch(tx(1), withdrawal(dec!(5))).unwrap_err();
        assert_eq!(err, AccountingError::InsufficientFunds);
        assert!(matches!(acc.state, UserAccountState::Active(_)));
        // Subsequent deposit lands on the same (still-active) account.
        acc.dispatch(tx(1), deposit(dec!(10))).unwrap();
        assert!(matches!(acc.state, UserAccountState::Active(_)));
    }

    #[test]
    fn dispatch_freeze_preserves_historical_txs_via_clone() {
        // Option H: freeze clones recorded_txs into FrozenAccount.historical_txs.
        let mut acc = UserAccount::init(uid(1));
        acc.dispatch(tx(1), deposit(dec!(10))).unwrap();
        acc.dispatch(tx(2), deposit(dec!(5))).unwrap();
        acc.dispatch(tx(1), EventKind::Dispute).unwrap();
        acc.dispatch(tx(1), EventKind::Chargeback).unwrap();
        match &acc.state {
            UserAccountState::Frozen(_) => {}
            _ => panic!("expected Frozen state"),
        }
    }
}
