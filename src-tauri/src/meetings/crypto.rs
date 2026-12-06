//! Kusema Meetings: the keys that protect meetings at rest.
//!
//! One random 32-byte secret per user, kept in `meetings/key.bin` sealed by
//! Windows DPAPI (current user scope), so only this Windows account on this
//! computer can unseal it; a copied folder is unreadable elsewhere. Two keys
//! are derived from it with HKDF-SHA-256, each for one job:
//!
//! - the SQLCipher key for the meetings database (search index included);
//! - the XChaCha20-Poly1305 key for audio chunk files.
//!
//! Losing `key.bin` (or the Windows profile) makes existing meetings
//! unreadable; that is the point, and the Meetings page says so.

use anyhow::{anyhow, bail, Context, Result};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use sha2_011::Sha256;
use std::path::Path;
use zeroize::{Zeroize, Zeroizing};

const SECRET_LEN: usize = 32;
const NONCE_LEN: usize = 24;
const HKDF_SALT: &[u8] = b"kusema-meetings";
const DB_KEY_INFO: &[u8] = b"kusema meetings database v1";
const AUDIO_KEY_INFO: &[u8] = b"kusema meetings audio v1";
/// Marks a sealed blob, so a wrong file fails clearly rather than as noise.
const SEALED_MAGIC: &[u8; 4] = b"KMS1";

/// The two keys, held only in memory and wiped on drop.
pub struct MeetingKeys {
    db_key: Zeroizing<[u8; 32]>,
    audio: XChaCha20Poly1305,
}

impl MeetingKeys {
    /// Derives both keys from `secret`.
    pub fn derive(secret: &[u8]) -> Result<Self> {
        let hk = Hkdf::<Sha256>::new(Some(HKDF_SALT), secret);
        let mut db_key = Zeroizing::new([0u8; 32]);
        hk.expand(DB_KEY_INFO, db_key.as_mut())
            .map_err(|_| anyhow!("key derivation failed"))?;
        let mut audio_key = Zeroizing::new([0u8; 32]);
        hk.expand(AUDIO_KEY_INFO, audio_key.as_mut())
            .map_err(|_| anyhow!("key derivation failed"))?;
        let audio = XChaCha20Poly1305::new_from_slice(audio_key.as_ref())
            .map_err(|_| anyhow!("bad audio key length"))?;
        Ok(Self { db_key, audio })
    }

    /// Loads the user's secret from `path`, creating it the first time.
    pub fn load_or_create(path: &Path) -> Result<Self> {
        let secret = load_or_create_secret(path)?;
        Self::derive(&secret)
    }

    /// The SQLCipher `PRAGMA key` value: a raw 256-bit key, so SQLCipher
    /// skips its own passphrase derivation.
    pub fn sqlcipher_pragma(&self) -> Zeroizing<String> {
        let mut hex = String::with_capacity(70);
        hex.push_str("\"x'");
        for b in self.db_key.iter() {
            hex.push_str(&format!("{b:02X}"));
        }
        hex.push_str("'\"");
        Zeroizing::new(hex)
    }

    /// Encrypts `plaintext`, bound to `context` (which must be given again
    /// to decrypt, so a file can't be swapped for another). Output: a magic
    /// tag, a random 24-byte nonce, then ciphertext and its 16-byte tag.
    pub fn seal(&self, context: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).map_err(|e| anyhow!("no randomness: {e}"))?;
        let ciphertext = self
            .audio
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: plaintext,
                    aad: context,
                },
            )
            .map_err(|_| anyhow!("encryption failed"))?;
        let mut out = Vec::with_capacity(4 + NONCE_LEN + ciphertext.len());
        out.extend_from_slice(SEALED_MAGIC);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ciphertext);
        Ok(out)
    }

    /// Reverses `seal`. Fails on any change to the data or the context.
    pub fn open(&self, context: &[u8], sealed: &[u8]) -> Result<Vec<u8>> {
        if sealed.len() < 4 + NONCE_LEN + 16 || &sealed[..4] != SEALED_MAGIC {
            bail!("not a sealed Kusema file");
        }
        let nonce: [u8; NONCE_LEN] = sealed[4..4 + NONCE_LEN].try_into().expect("length checked");
        self.audio
            .decrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: &sealed[4 + NONCE_LEN..],
                    aad: context,
                },
            )
            .map_err(|_| anyhow!("the file is damaged or was sealed with another key"))
    }
}

fn load_or_create_secret(path: &Path) -> Result<Zeroizing<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(blob) => {
            let secret = Zeroizing::new(unprotect(&blob).context("unsealing the meetings key")?);
            if secret.len() != SECRET_LEN {
                bail!("the meetings key has the wrong length");
            }
            Ok(secret)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut secret = Zeroizing::new(vec![0u8; SECRET_LEN]);
            getrandom::fill(secret.as_mut_slice()).map_err(|e| anyhow!("no randomness: {e}"))?;
            let blob = protect(&secret)?;
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            // Written whole, then renamed, so a crash never leaves half a key.
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, &blob)?;
            std::fs::rename(&tmp, path)?;
            Ok(secret)
        }
        Err(e) => Err(e).context("reading the meetings key"),
    }
}

/// Seals `data` to the current Windows user with DPAPI.
#[cfg(windows)]
pub fn protect(data: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    let input = CRYPT_INTEGER_BLOB {
        cbData: data.len() as u32,
        pbData: data.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &input,
            windows::core::w!("Kusema Meetings"),
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .context("DPAPI could not protect the meetings key")?;
        let mut blob = SEALED_MAGIC.to_vec();
        blob.extend_from_slice(std::slice::from_raw_parts(
            output.pbData,
            output.cbData as usize,
        ));
        free_blob(output);
        Ok(blob)
    }
}

/// Reverses `protect`; only the same Windows user on the same computer can.
#[cfg(windows)]
pub fn unprotect(blob: &[u8]) -> Result<Vec<u8>> {
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };
    if blob.len() < 4 || &blob[..4] != SEALED_MAGIC {
        bail!("not a Kusema key file");
    }
    let body = &blob[4..];
    let input = CRYPT_INTEGER_BLOB {
        cbData: body.len() as u32,
        pbData: body.as_ptr() as *mut u8,
    };
    let mut output = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &input,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut output,
        )
        .context(
            "DPAPI could not unprotect the meetings key (another Windows user or computer?)",
        )?;
        let mut data = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        std::ptr::write_bytes(output.pbData, 0, output.cbData as usize);
        free_blob(output);
        let result = data.clone();
        data.zeroize();
        Ok(result)
    }
}

#[cfg(windows)]
unsafe fn free_blob(blob: windows::Win32::Security::Cryptography::CRYPT_INTEGER_BLOB) {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    if !blob.pbData.is_null() {
        let _ = LocalFree(Some(HLOCAL(blob.pbData as *mut core::ffi::c_void)));
    }
}

// macOS (Keychain) and Linux (Secret Service) would keep the secret in the OS
// keychain instead; Meetings is Windows-only until then.
#[cfg(not(windows))]
pub fn protect(_data: &[u8]) -> Result<Vec<u8>> {
    bail!("Meetings needs Windows for now")
}

#[cfg(not(windows))]
pub fn unprotect(_blob: &[u8]) -> Result<Vec<u8>> {
    bail!("Meetings needs Windows for now")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys() -> MeetingKeys {
        MeetingKeys::derive(&[7u8; 32]).unwrap()
    }

    #[test]
    fn seal_round_trip_and_tamper() {
        let k = keys();
        let sealed = k.seal(b"m1/mic/0", b"hello audio").unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"hello"));
        assert_eq!(k.open(b"m1/mic/0", &sealed).unwrap(), b"hello audio");
        // Another context (a swapped file) fails.
        assert!(k.open(b"m1/mic/1", &sealed).is_err());
        // Any flipped byte fails.
        let mut bad = sealed.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(k.open(b"m1/mic/0", &bad).is_err());
        // Another secret fails.
        let other = MeetingKeys::derive(&[8u8; 32]).unwrap();
        assert!(other.open(b"m1/mic/0", &sealed).is_err());
    }

    #[test]
    fn nonces_differ() {
        let k = keys();
        assert_ne!(k.seal(b"c", b"x").unwrap(), k.seal(b"c", b"x").unwrap());
    }

    #[test]
    fn db_and_audio_keys_differ() {
        let k = keys();
        let pragma = k.sqlcipher_pragma();
        assert!(pragma.starts_with("\"x'") && pragma.len() == 64 + 5);
        // The audio key isn't the database key: sealing with a cipher made
        // from the database key must not open.
        let db_key: Vec<u8> = (0..32)
            .map(|i| u8::from_str_radix(&pragma[3 + 2 * i..5 + 2 * i], 16).unwrap())
            .collect();
        let as_audio = XChaCha20Poly1305::new_from_slice(&db_key).unwrap();
        let sealed = k.seal(b"c", b"secret").unwrap();
        let nonce: [u8; 24] = sealed[4..28].try_into().unwrap();
        assert!(as_audio
            .decrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: &sealed[28..],
                    aad: b"c"
                }
            )
            .is_err());
    }

    #[cfg(windows)]
    #[test]
    fn dpapi_key_file_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("key.bin");
        let first = MeetingKeys::load_or_create(&path).unwrap();
        let raw = std::fs::read(&path).unwrap();
        assert!(raw.len() > 40, "DPAPI blob, not the bare secret");
        let again = MeetingKeys::load_or_create(&path).unwrap();
        assert_eq!(*first.sqlcipher_pragma(), *again.sqlcipher_pragma());
        let sealed = first.seal(b"c", b"x").unwrap();
        assert_eq!(again.open(b"c", &sealed).unwrap(), b"x");
    }
}
