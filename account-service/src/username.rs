//! Usernames: 3 to 20 ASCII letters, digits, or punctuation (except `/` and
//! `\`). Unique ignoring case; shown as typed.

use thiserror::Error;

const MIN_LEN: usize = 3;
const MAX_LEN: usize = 20;

/// A valid username.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Username {
    display: String,
    key: String,
}

/// Why a username was refused.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UsernameError {
    #[error("usernames need at least {MIN_LEN} characters")]
    TooShort,
    #[error("usernames can have at most {MAX_LEN} characters")]
    TooLong,
    #[error("usernames can't contain {0:?}")]
    InvalidCharacter(char),
}

impl Username {
    /// Checks the rules and returns the username.
    pub fn parse(name: &str) -> Result<Self, UsernameError> {
        if let Some(bad) = name.chars().find(|&c| !is_allowed(c)) {
            return Err(UsernameError::InvalidCharacter(bad));
        }
        // All characters are ASCII here, so bytes and characters match.
        if name.len() < MIN_LEN {
            return Err(UsernameError::TooShort);
        }
        if name.len() > MAX_LEN {
            return Err(UsernameError::TooLong);
        }
        Ok(Self {
            display: name.to_owned(),
            key: name.to_ascii_lowercase(),
        })
    }

    /// The username as the player typed it.
    pub fn as_str(&self) -> &str {
        &self.display
    }

    /// The case-insensitive form used for uniqueness and lookups.
    pub fn key(&self) -> &str {
        &self.key
    }
}

fn is_allowed(c: char) -> bool {
    c.is_ascii_alphanumeric() || (c.is_ascii_punctuation() && c != '/' && c != '\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_letters_digits_and_punctuation() {
        for name in [
            "Apollo",
            "abc",
            "x_9",
            "dragon.rider",
            "a-b!c?",
            "ABCDEFGHIJKLMNOPQRST",
        ] {
            assert!(Username::parse(name).is_ok(), "{name} should be valid");
        }
    }

    #[test]
    fn rejects_too_short_and_too_long() {
        assert_eq!(Username::parse("ab"), Err(UsernameError::TooShort));
        assert_eq!(Username::parse(""), Err(UsernameError::TooShort));
        assert_eq!(
            Username::parse("ABCDEFGHIJKLMNOPQRSTU"),
            Err(UsernameError::TooLong)
        );
    }

    #[test]
    fn rejects_slashes_spaces_and_non_ascii() {
        assert_eq!(
            Username::parse("a/bc"),
            Err(UsernameError::InvalidCharacter('/'))
        );
        assert_eq!(
            Username::parse("a\\bc"),
            Err(UsernameError::InvalidCharacter('\\'))
        );
        assert_eq!(
            Username::parse("a bc"),
            Err(UsernameError::InvalidCharacter(' '))
        );
        assert_eq!(
            Username::parse("ab\u{e8}c"),
            Err(UsernameError::InvalidCharacter('\u{e8}'))
        );
    }

    #[test]
    fn keeps_display_case_but_keys_ignore_case() {
        let name = Username::parse("Apollo").unwrap();
        assert_eq!(name.as_str(), "Apollo");
        assert_eq!(name.key(), "apollo");
        assert_eq!(Username::parse("APOLLO").unwrap().key(), name.key());
    }
}
