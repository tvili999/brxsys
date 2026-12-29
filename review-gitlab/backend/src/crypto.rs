//! Sealing the users' tokens exactly as the vault seals its secrets (this is its
//! `crypto.rs`): XChaCha20-Poly1305 with the key in the package's data dir. A sealed value is a
//! version byte, a random nonce and the ciphertext. It's bound to the row it's stored in (its
//! associated data), so it can't be moved to another one.

use std::{
    fs::OpenOptions,
    io::{ErrorKind, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::Path,
};

use chacha20poly1305::{
    Key, XChaCha20Poly1305, XNonce,
    aead::{Aead, AeadCore, KeyInit, OsRng, Payload},
};

/// The format of sealed values, so another one (e.g. a key wrapped by a master password) can come.
const VERSION: u8 = 1;
const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;

pub struct Cipher(XChaCha20Poly1305);

impl Cipher {
    /// Reads the key file, or creates it when `create` (only while there's nothing sealed yet).
    pub fn load(path: &Path, create: bool) -> Result<Self, String> {
        match std::fs::File::open(path) {
            Ok(mut file) => {
                let mut key = Vec::new();
                file.read_to_end(&mut key)
                    .map_err(|err| format!("couldn't read the key: {err}"))?;
                if key.len() != KEY_LEN {
                    return Err("the key file is damaged".into());
                }
                Ok(Self(XChaCha20Poly1305::new(Key::from_slice(&key))))
            }
            Err(err) if err.kind() == ErrorKind::NotFound && create => {
                let key = XChaCha20Poly1305::generate_key(&mut OsRng);
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(path)
                    .map_err(|err| format!("couldn't create the key: {err}"))?;
                file.write_all(&key)
                    .and_then(|()| file.sync_all())
                    .map_err(|err| format!("couldn't write the key: {err}"))?;
                tracing::info!(path = %path.display(), "created the tokens' key");
                Ok(Self(XChaCha20Poly1305::new(&key)))
            }
            Err(err) if err.kind() == ErrorKind::NotFound => Err(
                "the tokens' key is missing, so the stored tokens can't be read; put the key file back"
                    .into(),
            ),
            Err(err) => Err(format!("couldn't open the key: {err}")),
        }
    }

    /// Seals `plain` for the row `aad` names.
    pub fn seal(&self, aad: &str, plain: &[u8]) -> Vec<u8> {
        let nonce = XChaCha20Poly1305::generate_nonce(&mut OsRng);
        let payload = Payload {
            msg: plain,
            aad: aad.as_bytes(),
        };
        let sealed = self
            .0
            .encrypt(&nonce, payload)
            .expect("encrypting into memory doesn't fail");
        let mut out = Vec::with_capacity(1 + NONCE_LEN + sealed.len());
        out.push(VERSION);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&sealed);
        out
    }

    /// Opens a value sealed for the row `aad` names.
    pub fn open(&self, aad: &str, sealed: &[u8]) -> Result<Vec<u8>, String> {
        let Some((&VERSION, rest)) = sealed.split_first() else {
            return Err("a sealed value has an unknown format".into());
        };
        if rest.len() < NONCE_LEN {
            return Err("a sealed value is cut short".into());
        }
        let (nonce, ciphertext) = rest.split_at(NONCE_LEN);
        let payload = Payload {
            msg: ciphertext,
            aad: aad.as_bytes(),
        };
        self.0
            .decrypt(XNonce::from_slice(nonce), payload)
            .map_err(|_| "a sealed value doesn't open with this key".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seals_and_opens_for_its_row_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tokens.key");
        assert!(Cipher::load(&path, false).is_err());
        let cipher = Cipher::load(&path, true).unwrap();
        let sealed = cipher.seal("entry:a", b"hunter2");
        assert_eq!(cipher.open("entry:a", &sealed).unwrap(), b"hunter2");
        assert!(cipher.open("entry:b", &sealed).is_err());

        // The key file is read back as it was written.
        let again = Cipher::load(&path, false).unwrap();
        assert_eq!(again.open("entry:a", &sealed).unwrap(), b"hunter2");
        let mode = std::fs::metadata(&path).unwrap().permissions();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode) & 0o777,
            0o600
        );
    }
}
