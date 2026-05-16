use rust_decimal::Decimal;

use crate::domain::accounting::errors::AccountingError;

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Funds {
    available: Decimal,
    held: Decimal,
}

impl Funds {
    pub fn credit(&mut self, value: Decimal) {
        self.available += value;
    }
    pub fn debit(&mut self, value: Decimal) -> Result<(), AccountingError> {
        if (self.available - value).is_sign_negative() {
            return Err(AccountingError::InsufficientFunds);
        }
        self.available -= value;
        Ok(())
    }

    pub fn hold(&mut self, value: Decimal) {
        self.available -= value;
        self.held += value;
    }

    pub fn release(&mut self, value: Decimal) -> Result<(), AccountingError> {
        if (self.held - value).is_sign_negative() {
            return Err(AccountingError::InsufficientFunds);
        }
        self.available += value;
        self.held -= value;
        Ok(())
    }

    pub fn chargeback(&mut self, value: Decimal) -> Result<(), AccountingError> {
        if (self.held - value).is_sign_negative() {
            return Err(AccountingError::InsufficientFunds);
        }
        self.held -= value;
        Ok(())
    }

    pub fn available(&self) -> Decimal {
        self.available
    }

    pub fn held(&self) -> Decimal {
        self.held
    }

    pub fn total(&self) -> Decimal {
        self.available + self.held
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn funds(available: Decimal, held: Decimal) -> Funds {
        Funds { available, held }
    }

    #[test]
    fn credit_adds_to_available() {
        let mut f = Funds::default();
        f.credit(dec!(10.5));
        assert_eq!(f.available, dec!(10.5));
        assert_eq!(f.held, dec!(0));
    }

    #[test]
    fn debit_happy_path_subtracts_available() {
        let mut f = funds(dec!(20), dec!(0));
        f.debit(dec!(7.25)).unwrap();
        assert_eq!(f.available, dec!(12.75));
        assert_eq!(f.held, dec!(0));
    }

    #[test]
    fn debit_overdraft_errors_and_leaves_state_untouched() {
        let mut f = funds(dec!(5), dec!(3));
        let err = f.debit(dec!(5.01)).unwrap_err();
        assert_eq!(err, AccountingError::InsufficientFunds);
        assert_eq!(f.available, dec!(5));
        assert_eq!(f.held, dec!(3));
    }

    #[test]
    fn hold_happy_path_moves_available_to_held() {
        let mut f = funds(dec!(20), dec!(4));
        f.hold(dec!(5));
        assert_eq!(f.available, dec!(15));
        assert_eq!(f.held, dec!(9));
    }

    #[test]
    fn hold_when_available_insufficient_succeeds_with_negative_available() {
        // Disputes must always succeed even if available has been spent — the
        // upstream partner is clawing funds back regardless of our local view.
        // Available may go negative; total stays unchanged.
        let mut f = funds(dec!(2), dec!(4));
        f.hold(dec!(5));
        assert_eq!(f.available, dec!(-3));
        assert_eq!(f.held, dec!(9));
        assert_eq!(f.total(), dec!(6));
    }

    #[test]
    fn release_happy_path_moves_held_back_to_available() {
        let mut f = funds(dec!(10), dec!(6));
        f.release(dec!(4)).unwrap();
        assert_eq!(f.available, dec!(14));
        assert_eq!(f.held, dec!(2));
    }

    #[test]
    fn release_insufficient_held_errors_and_leaves_state_untouched() {
        let mut f = funds(dec!(10), dec!(3));
        let err = f.release(dec!(3.01)).unwrap_err();
        assert_eq!(err, AccountingError::InsufficientFunds);
        assert_eq!(f.available, dec!(10));
        assert_eq!(f.held, dec!(3));
    }

    #[test]
    fn chargeback_happy_path_burns_held() {
        let mut f = funds(dec!(10), dec!(4));
        f.chargeback(dec!(4)).unwrap();
        assert_eq!(f.available, dec!(10));
        assert_eq!(f.held, dec!(0));
    }

    #[test]
    fn chargeback_insufficient_held_errors_and_leaves_state_untouched() {
        let mut f = funds(dec!(10), dec!(2));
        let err = f.chargeback(dec!(2.01)).unwrap_err();
        assert_eq!(err, AccountingError::InsufficientFunds);
        assert_eq!(f.available, dec!(10));
        assert_eq!(f.held, dec!(2));
    }
}
