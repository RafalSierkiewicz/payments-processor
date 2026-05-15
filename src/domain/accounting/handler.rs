use std::collections::HashMap;

use crate::domain::{TransactionEvent, UserId, accounting::accounts::UserAccount};

pub struct UserAccountHandler {
    accounts: HashMap<UserId, UserAccount>,
}

impl UserAccountHandler {
    pub fn new() -> Self {
        UserAccountHandler {
            accounts: HashMap::new(),
        }
    }

    pub fn handle(&mut self, event: TransactionEvent) -> anyhow::Result<()> {
        let user_account = self
            .accounts
            .remove(&event.client)
            .unwrap_or_else(|| UserAccount::init(event.client));

        let updated = user_account.dispatch(event.tx, event.kind)?;
        self.accounts.insert(event.client, updated);
        Ok(())
    }
}
