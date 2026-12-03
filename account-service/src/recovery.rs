//! Recovery codes: 10 per account, each `XXXX-XXXX-XXXX` from an alphabet
//! that leaves out characters easily confused (0, O, 1, I, and L). Each code
//! works once.

use rand::{CryptoRng, RngExt};

/// How many codes an account gets at sign-up or when regenerating.
pub const CODE_COUNT: usize = 10;

/// Characters used in codes: digits and capital letters, minus 0, O, 1, I,
/// and L.
// cspell:disable-next-line
pub const ALPHABET: &[u8] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";

const GROUPS: usize = 3;
const GROUP_LEN: usize = 4;
const CODE_CHARS: usize = GROUPS * GROUP_LEN;

/// A recovery code in its canonical form, `XXXX-XXXX-XXXX`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryCode(String);

impl RecoveryCode {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Generates a new set of distinct codes.
pub fn generate_codes(rng: &mut impl CryptoRng) -> Vec<RecoveryCode> {
    let mut codes: Vec<RecoveryCode> = Vec::with_capacity(CODE_COUNT);
    while codes.len() < CODE_COUNT {
        let chars: Vec<u8> = (0..CODE_CHARS)
            .map(|_| ALPHABET[rng.random_range(0..ALPHABET.len())])
            .collect();
        let code = RecoveryCode(format_groups(&chars));
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    codes
}

/// Turns what a player typed into the canonical form, ignoring case,
/// dashes, and spaces. Returns `None` if it can't be a valid code.
pub fn normalize_code(input: &str) -> Option<String> {
    let chars: Vec<u8> = input
        .bytes()
        .filter(|b| *b != b'-' && !b.is_ascii_whitespace())
        .map(|b| b.to_ascii_uppercase())
        .collect();
    if chars.len() != CODE_CHARS || !chars.iter().all(|b| ALPHABET.contains(b)) {
        return None;
    }
    Some(format_groups(&chars))
}

fn format_groups(chars: &[u8]) -> String {
    chars
        .chunks(GROUP_LEN)
        .map(|group| std::str::from_utf8(group).expect("alphabet is ASCII"))
        .collect::<Vec<_>>()
        .join("-")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;
    use rand::rngs::StdRng;

    fn codes() -> Vec<RecoveryCode> {
        generate_codes(&mut StdRng::seed_from_u64(7))
    }

    #[test]
    fn generates_ten_distinct_codes() {
        let codes = codes();
        assert_eq!(codes.len(), CODE_COUNT);
        let mut unique: Vec<&str> = codes.iter().map(RecoveryCode::as_str).collect();
        unique.sort();
        unique.dedup();
        assert_eq!(unique.len(), CODE_COUNT);
    }

    #[test]
    fn codes_are_three_groups_of_four_unambiguous_characters() {
        for code in codes() {
            let groups: Vec<&str> = code.as_str().split('-').collect();
            assert_eq!(groups.len(), 3, "{}", code.as_str());
            for group in groups {
                assert_eq!(group.len(), 4, "{}", code.as_str());
                assert!(
                    group.chars().all(|c| ALPHABET.contains(&(c as u8))),
                    "{}",
                    code.as_str()
                );
            }
        }
    }

    #[test]
    fn alphabet_leaves_out_confusable_characters() {
        for c in "0O1IL".bytes() {
            assert!(!ALPHABET.contains(&c));
        }
    }

    #[test]
    fn normalizes_what_players_type() {
        let expected = Some("BEAR-WAVE-DUNE".to_owned());
        assert_eq!(normalize_code("BEAR-WAVE-DUNE"), expected);
        assert_eq!(normalize_code("bear-wave-dune"), expected);
        assert_eq!(normalize_code(" bear wave dune "), expected);
        assert_eq!(
            normalize_code("234567892345"),
            Some("2345-6789-2345".to_owned())
        );
    }

    #[test]
    fn rejects_malformed_codes() {
        assert_eq!(normalize_code("BEAR-WAVE"), None);
        assert_eq!(normalize_code("BEAR-WAVE-DUNES"), None);
        assert_eq!(normalize_code("BEAR-WAVE-DUN0"), None);
        assert_eq!(normalize_code("BEAR-WAVE-DUN?"), None);
    }

    #[test]
    fn generated_codes_normalize_to_themselves() {
        for code in codes() {
            assert_eq!(
                normalize_code(code.as_str()).as_deref(),
                Some(code.as_str())
            );
        }
    }
}
