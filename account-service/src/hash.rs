//! Hashing for passwords and recovery codes (Argon2id).

use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::{Algorithm, Argon2, Params, Version};

/// Hashes and checks secrets. Hashes are PHC strings (`$argon2id$...`) that
/// carry their own salt and cost, so changing the cost later doesn't break
/// existing hashes.
#[derive(Clone)]
pub struct Hasher {
    argon2: Argon2<'static>,
}

impl Hasher {
    /// The smallest memory cost Argon2 allows, in KiB. Only for tests.
    pub const MIN_MEMORY_KIB: u32 = Params::MIN_M_COST;

    /// A hasher with a custom cost: memory in KiB and number of passes.
    /// Use [`Hasher::default`] in production; low costs are only for tests.
    pub fn with_cost(memory_kib: u32, passes: u32) -> Self {
        let params = Params::new(memory_kib, passes, 1, None).expect("valid Argon2 parameters");
        Self {
            argon2: Argon2::new(Algorithm::Argon2id, Version::V0x13, params),
        }
    }

    /// Hashes a secret with a new random salt.
    pub fn hash(&self, secret: &str) -> String {
        self.argon2
            .hash_password(secret.as_bytes())
            .expect("hashing with valid parameters succeeds")
            .to_string()
    }

    /// Checks a secret against a stored hash. A malformed hash never matches.
    pub fn verify(&self, secret: &str, hash: &str) -> bool {
        PasswordHash::new(hash).is_ok_and(|parsed| {
            self.argon2
                .verify_password(secret.as_bytes(), &parsed)
                .is_ok()
        })
    }
}

impl Default for Hasher {
    /// Argon2id with the library's recommended cost (19 MiB, 2 passes).
    fn default() -> Self {
        Self {
            argon2: Argon2::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verifies_the_right_secret_only() {
        let hasher = Hasher::with_cost(Hasher::MIN_MEMORY_KIB, 1);
        let hash = hasher.hash("dragon fire");
        assert!(hasher.verify("dragon fire", &hash));
        assert!(!hasher.verify("dragon fir", &hash));
    }

    #[test]
    fn salts_each_hash() {
        let hasher = Hasher::with_cost(Hasher::MIN_MEMORY_KIB, 1);
        assert_ne!(hasher.hash("same"), hasher.hash("same"));
    }

    #[test]
    fn uses_argon2id() {
        let hasher = Hasher::with_cost(Hasher::MIN_MEMORY_KIB, 1);
        assert!(hasher.hash("secret").starts_with("$argon2id$"));
    }

    #[test]
    fn rejects_a_malformed_hash() {
        let hasher = Hasher::with_cost(Hasher::MIN_MEMORY_KIB, 1);
        assert!(!hasher.verify("secret", "not a hash"));
    }
}
