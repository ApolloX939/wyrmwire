//! Password rules: 6 to 128 characters, not all digits. No other
//! character rules.

use thiserror::Error;

const MIN_LEN: usize = 6;
const MAX_LEN: usize = 128;

/// Why a password was refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PasswordError {
    #[error("passwords need at least {MIN_LEN} characters")]
    TooShort,
    #[error("passwords can have at most {MAX_LEN} characters")]
    TooLong,
    #[error("passwords can't be only digits")]
    AllDigits,
}

/// Checks a new password against the rules.
pub fn check_password(password: &str) -> Result<(), PasswordError> {
    let len = password.chars().count();
    if len < MIN_LEN {
        return Err(PasswordError::TooShort);
    }
    if len > MAX_LEN {
        return Err(PasswordError::TooLong);
    }
    if password.chars().all(|c| c.is_ascii_digit()) {
        return Err(PasswordError::AllDigits);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_six_to_128_characters() {
        assert_eq!(check_password("abcdef"), Ok(()));
        assert_eq!(check_password("dragon fire 42"), Ok(()));
        assert_eq!(check_password(&"a".repeat(128)), Ok(()));
    }

    #[test]
    fn rejects_too_short_and_too_long() {
        assert_eq!(check_password("abcde"), Err(PasswordError::TooShort));
        assert_eq!(
            check_password(&"a".repeat(129)),
            Err(PasswordError::TooLong)
        );
    }

    #[test]
    fn counts_characters_not_bytes() {
        // Six characters, more than six bytes.
        assert_eq!(check_password(&"\u{e9}".repeat(6)), Ok(()));
    }

    #[test]
    fn rejects_all_digits() {
        assert_eq!(check_password("123456"), Err(PasswordError::AllDigits));
        assert_eq!(check_password("12345a"), Ok(()));
    }
}
