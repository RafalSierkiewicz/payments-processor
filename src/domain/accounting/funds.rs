use rust_decimal::{Decimal, prelude::Zero};

#[derive(Debug, Clone, Copy)]
pub(crate) struct Funds {
    available: Decimal,
    held: Decimal,
}

impl Default for Funds {
    fn default() -> Self {
        Self {
            available: Decimal::zero(),
            held: Decimal::zero(),
        }
    }
}

impl Funds {
    pub fn credit(&mut self, value: Decimal) {
        self.available += value
    }

    pub fn debit(&mut self, value: Decimal) -> anyhow::Result<()> {
        let debited = self.available - value;
        if debited.is_sign_negative() {
            anyhow::bail!("Not enough funds")
        }
        self.available -= value;
        Ok(())
    }

    pub fn hold(&mut self, value: Decimal) -> anyhow::Result<()> {
        let left_after_held = self.available - value;
        if left_after_held.is_sign_negative() {
            anyhow::bail!("Not enough funds")
        }
        self.available -= value;
        self.held += value;
        Ok(())
    }

    pub fn release(&mut self, value: Decimal) -> anyhow::Result<()> {
        let left_after_release = self.held - value;
        if left_after_release.is_sign_negative() {
            anyhow::bail!("Not enough funds")
        }
        self.available += value;
        self.held -= value;
        Ok(())
    }

    pub fn chargeback(&mut self, value: Decimal) -> anyhow::Result<()> {
        let left_after_chargeback = self.held - value;
        if left_after_chargeback.is_sign_negative() {
            anyhow::bail!("Not enough funds")
        }
        self.available -= value;
        self.held -= value;
        Ok(())
    }
}
