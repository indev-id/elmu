//! Encryption of stored credentials, password hashing and random tokens.
use argon2::{Argon2, PasswordHash, PasswordHasher, PasswordVerifier, password_hash::SaltString};
use base64::{Engine, engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}};
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce, aead::{Aead, Payload}};
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path, sync::LazyLock};
use tokio::sync::Semaphore;

type Res<T> = Result<T, String>;

pub struct Vault(XChaCha20Poly1305, [u8; 32]);

impl Vault {
    pub fn new(key: &[u8; 32]) -> Self { Self(XChaCha20Poly1305::new(key.into()), Sha256::new().chain_update(b"elmu marker").chain_update(key).finalize().into()) }

    /// Uses `ELMU_SECRET_KEY` (base64, 32 bytes) or a key file that is created on first start.
    pub fn load(env_key: Option<&str>, dir: &Path) -> Res<Self> {
        let text = match env_key {
            Some(k) => k.to_string(),
            None => read_or_create(&dir.join("secret.key"), || STANDARD.encode(random::<32>()))?,
        };
        let bytes = STANDARD.decode(text.trim()).map_err(|_| "the secret key is not valid base64")?;
        Ok(Self::new(&bytes.try_into().map_err(|_| "the secret key must be 32 bytes")?))
    }

    /// A short word for a name that nobody without the secret key can work out, and that stays the same.
    pub fn marker(&self, name: &str) -> String {
        Sha256::new().chain_update(self.1).chain_update(name.as_bytes()).finalize().iter().take(6).map(|b| format!("{b:02x}")).collect()
    }

    /// `context` ties the ciphertext to one record, so it cannot be moved to another.
    pub fn seal(&self, context: &str, plain: &str) -> Vec<u8> {
        let nonce = random::<24>();
        let body = self.0
            .encrypt(XNonce::from_slice(&nonce), Payload { msg: plain.as_bytes(), aad: context.as_bytes() })
            .expect("encryption of a short string cannot fail");
        [nonce.as_slice(), &body].concat()
    }

    pub fn open(&self, context: &str, sealed: &[u8]) -> Res<String> {
        let (nonce, body) = sealed.split_at_checked(24).ok_or("stored secret is too short")?;
        let plain = self.0
            .decrypt(XNonce::from_slice(nonce), Payload { msg: body, aad: context.as_bytes() })
            .map_err(|_| "a stored secret could not be decrypted; was the secret key changed?")?;
        String::from_utf8(plain).map_err(|e| e.to_string())
    }
}

/// Reads a secret file, or creates it readable by its owner only.
pub fn read_or_create(path: &Path, make: impl FnOnce() -> String) -> Res<String> {
    use std::os::unix::fs::OpenOptionsExt;
    let fail = |e: std::io::Error| format!("{}: {e}", path.display());
    if path.exists() { return fs::read_to_string(path).map_err(fail); }
    if let Some(dir) = path.parent() { fs::create_dir_all(dir).map_err(fail)?; }
    let text = make();
    let mut f = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).map_err(fail)?;
    f.write_all(text.as_bytes()).and_then(|_| f.sync_all()).map_err(fail)?;
    Ok(text)
}

fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    rand::rng().fill_bytes(&mut b);
    b
}

/// 256 random bits, safe in URLs.
pub fn token() -> String { URL_SAFE_NO_PAD.encode(random::<32>()) }
pub fn digest(s: &str) -> Vec<u8> { Sha256::digest(s.as_bytes()).to_vec() }
/// Compares secrets in time that does not depend on where they differ.
pub fn same(a: &[u8], b: &[u8]) -> bool { subtle::ConstantTimeEq::ct_eq(a, b).into() }

/// Each password check takes 19 MB and a whole processor for a moment, and anyone may ask for one by trying to
/// sign in. Only a few run at once; the rest wait their turn instead of using up the memory.
static HASHING: LazyLock<Semaphore> = LazyLock::new(|| Semaphore::new(std::thread::available_parallelism().map_or(2, |n| n.get()).clamp(2, 8)));

/// Argon2id is slow on purpose, so it runs off the async threads.
pub async fn hash_password(pw: String) -> Res<String> {
    let _turn = HASHING.acquire().await.map_err(|e| e.to_string())?;
    tokio::task::spawn_blocking(move || {
        let salt = SaltString::encode_b64(&random::<16>()).map_err(|e| e.to_string())?;
        Argon2::default().hash_password(pw.as_bytes(), &salt).map(|h| h.to_string()).map_err(|e| e.to_string())
    }).await.map_err(|e| e.to_string())?
}

/// With no stored hash it still does the work, so timing does not reveal which emails exist.
pub async fn verify_password(pw: String, stored: Option<String>) -> bool {
    const DUMMY: &str = "$argon2id$v=19$m=19456,t=2,p=1$AAAAAAAAAAAAAAAAAAAAAA$AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    let Ok(_turn) = HASHING.acquire().await else { return false };
    tokio::task::spawn_blocking(move || {
        let known = stored.is_some();
        let text = stored.unwrap_or_else(|| DUMMY.into());
        let ok = PasswordHash::new(&text).is_ok_and(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok());
        ok && known
    }).await.unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_round_trip_only_in_their_own_context() {
        let v = Vault::new(&[7; 32]);
        let a = v.seal("source:1", "hunter2");
        assert_eq!(v.open("source:1", &a).unwrap(), "hunter2");
        assert!(v.open("source:2", &a).is_err());
        assert!(Vault::new(&[8; 32]).open("source:1", &a).is_err());
        assert_ne!(a, v.seal("source:1", "hunter2"));
        assert!(v.open("source:1", b"short").is_err());
    }

    #[tokio::test]
    async fn passwords_verify() {
        let h = hash_password("correct horse".into()).await.unwrap();
        assert!(verify_password("correct horse".into(), Some(h.clone())).await);
        assert!(!verify_password("wrong".into(), Some(h)).await);
        assert!(!verify_password("wrong".into(), None).await);
    }
}
