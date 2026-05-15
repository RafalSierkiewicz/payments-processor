use std::collections::HashMap;

use crate::domain::{
    TransactionEvent, UserId,
    accounting::{accounts::UserAccount, errors::AccountingError},
};

pub struct UserAccountHandler {
    accounts: HashMap<UserId, UserAccount>,
}

impl UserAccountHandler {
    pub fn new() -> Self {
        UserAccountHandler {
            accounts: HashMap::new(),
        }
    }

    pub fn user_accounts(&self) -> &HashMap<UserId, UserAccount> {
        &self.accounts
    }

    // AI: for every case (not in mapp, in map, error)
    pub fn handle(&mut self, event: TransactionEvent) -> anyhow::Result<(), AccountingError> {
        self.accounts
            .entry(event.client)
            .or_insert_with(|| UserAccount::init(event.client))
            .dispatch(event.tx, event.kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{EventKind, TransactionId};
    use rust_decimal::Decimal;
    use rust_decimal_macros::dec;

    fn uid(n: u16) -> UserId {
        UserId(n)
    }

    fn tx(n: u32) -> TransactionId {
        TransactionId(n)
    }

    fn event(client: u16, tx_id: u32, kind: EventKind) -> TransactionEvent {
        TransactionEvent {
            client: uid(client),
            tx: tx(tx_id),
            kind,
        }
    }

    fn deposit(amount: Decimal) -> EventKind {
        EventKind::Deposit { amount }
    }

    fn withdrawal(amount: Decimal) -> EventKind {
        EventKind::Withdrawal { amount }
    }

    // --- Case "not in map" -----------------------------------------------

    #[test]
    fn first_event_for_user_creates_account() {
        let mut h = UserAccountHandler::new();
        assert!(h.accounts.is_empty());

        h.handle(event(1, 1, deposit(dec!(10)))).unwrap();

        assert_eq!(h.accounts.len(), 1);
        assert!(h.accounts.contains_key(&uid(1)));
    }

    #[test]
    fn distinct_users_get_distinct_accounts() {
        let mut h = UserAccountHandler::new();
        h.handle(event(1, 1, deposit(dec!(10)))).unwrap();
        h.handle(event(2, 2, deposit(dec!(20)))).unwrap();
        h.handle(event(3, 3, deposit(dec!(30)))).unwrap();

        assert_eq!(h.accounts.len(), 3);
        assert!(h.accounts.contains_key(&uid(1)));
        assert!(h.accounts.contains_key(&uid(2)));
        assert!(h.accounts.contains_key(&uid(3)));
    }

    // --- Case "in map" ---------------------------------------------------

    #[test]
    fn subsequent_event_reuses_existing_account_no_duplicate_entry() {
        let mut h = UserAccountHandler::new();
        h.handle(event(1, 1, deposit(dec!(10)))).unwrap();
        h.handle(event(1, 2, deposit(dec!(5)))).unwrap();
        h.handle(event(1, 3, withdrawal(dec!(7)))).unwrap();

        // Still a single entry for user 1.
        assert_eq!(h.accounts.len(), 1);
    }

    #[test]
    fn subsequent_event_observes_prior_state_via_idempotency() {
        // Re-issuing the same (client, tx) routes through the existing
        // account — proves no fresh account was created on the second call.
        let mut h = UserAccountHandler::new();
        h.handle(event(1, 1, deposit(dec!(5)))).unwrap();
        h.handle(event(1, 1, deposit(dec!(999)))).unwrap();
        // Balance still 5 (idempotency held), so a 6-unit withdrawal fails.
        let err = h.handle(event(1, 2, withdrawal(dec!(6)))).unwrap_err();
        assert_eq!(err, AccountingError::InsufficientFunds);
    }

    // --- Case "error" ----------------------------------------------------

    #[test]
    fn handle_propagates_insufficient_funds() {
        let mut h = UserAccountHandler::new();
        let err = h.handle(event(1, 1, withdrawal(dec!(5)))).unwrap_err();
        assert_eq!(err, AccountingError::InsufficientFunds);
    }

    #[test]
    fn handle_error_does_not_drop_account_from_map() {
        // With Option H (by-ref dispatch), the account stays in the map
        // across errors — `entry().or_insert_with()` doesn't take ownership.
        let mut h = UserAccountHandler::new();
        h.handle(event(1, 1, deposit(dec!(5)))).unwrap();
        let _ = h.handle(event(1, 2, withdrawal(dec!(999)))).unwrap_err();
        // Account survived the error; next idempotent deposit confirms it.
        assert!(h.accounts.contains_key(&uid(1)));
        h.handle(event(1, 3, withdrawal(dec!(5)))).unwrap();
    }

    #[test]
    fn handle_against_frozen_account_returns_account_frozen() {
        let mut h = UserAccountHandler::new();
        h.handle(event(1, 1, deposit(dec!(10)))).unwrap();
        h.handle(event(1, 1, EventKind::Dispute)).unwrap();
        h.handle(event(1, 1, EventKind::Chargeback)).unwrap();
        // Account is now Frozen.
        let err = h.handle(event(1, 2, deposit(dec!(5)))).unwrap_err();
        assert_eq!(err, AccountingError::AccountFrozen);
    }

    #[test]
    fn handle_frozen_account_remains_in_map_after_error() {
        // Regression: previous remove/insert design dropped the entry on
        // error. Verify the frozen account stays put.
        let mut h = UserAccountHandler::new();
        h.handle(event(1, 1, deposit(dec!(10)))).unwrap();
        h.handle(event(1, 1, EventKind::Dispute)).unwrap();
        h.handle(event(1, 1, EventKind::Chargeback)).unwrap();
        let _ = h.handle(event(1, 2, deposit(dec!(5)))).unwrap_err();
        assert!(h.accounts.contains_key(&uid(1)));
        // Further events on the frozen user also keep returning AccountFrozen.
        let err = h.handle(event(1, 3, deposit(dec!(5)))).unwrap_err();
        assert_eq!(err, AccountingError::AccountFrozen);
    }
}
