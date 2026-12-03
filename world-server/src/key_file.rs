//! The server's Noise key pair, kept in a file: made on first start,
//! loaded after that. The file holds the private key as 64 hex digits.

use std::io::Write;
use std::path::{Path, PathBuf};

use thiserror::Error;
use wyrmwire_transport::Keypair;
use wyrmwire_transport::noise::{parse_hex32, to_hex};

/// Why the key file couldn't be used.
#[derive(Debug, Error)]
pub enum KeyFileError {
    #[error("key file {}: {source}", path.display())]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("key file {} doesn't hold a key (64 hex digits). Fix or remove it.", path.display())]
    Invalid { path: PathBuf },
}

/// Loads the key pair, or makes one and saves it if the file doesn't
/// exist. Returns whether it was made.
pub fn load_or_create(path: &Path) -> Result<(Keypair, bool), KeyFileError> {
    let io = |source| KeyFileError::Io {
        path: path.to_owned(),
        source,
    };
    match std::fs::read_to_string(path) {
        Ok(text) => {
            let private = parse_hex32(text.trim()).ok_or_else(|| KeyFileError::Invalid {
                path: path.to_owned(),
            })?;
            Ok((Keypair::from_private(private), false))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            let keys = Keypair::generate();
            let mut file = create_private(path).map_err(io)?;
            writeln!(file, "{}", to_hex(&keys.private_key())).map_err(io)?;
            Ok((keys, true))
        }
        Err(err) => Err(io(err)),
    }
}

/// Creates a new file only its owner can read (on Unix; on Windows the
/// file takes its folder's permissions). Fails if the file exists.
fn create_private(path: &Path) -> std::io::Result<std::fs::File> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wyrmwire-key-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_first_start_makes_a_key_and_later_ones_load_it() {
        let dir = temp_dir("make");
        let path = dir.join("world-server.key");
        let (first, created) = load_or_create(&path).unwrap();
        assert!(created);
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(text.trim().len(), 64);
        let (second, created) = load_or_create(&path).unwrap();
        assert!(!created);
        assert_eq!(first.public, second.public);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_the_key() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir("mode");
        let path = dir.join("world-server.key");
        load_or_create(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_key_file_is_refused() {
        let dir = temp_dir("bad");
        let path = dir.join("world-server.key");
        std::fs::write(&path, "not a key\n").unwrap();
        let err = load_or_create(&path).unwrap_err();
        assert!(matches!(err, KeyFileError::Invalid { .. }));
        assert!(err.to_string().contains("world-server.key"), "{err}");
        // The bad file is left alone, not replaced.
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not a key\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_missing_folder_is_an_error() {
        let err = load_or_create(Path::new("no/such/folder/world-server.key")).unwrap_err();
        assert!(matches!(err, KeyFileError::Io { .. }));
    }
}
