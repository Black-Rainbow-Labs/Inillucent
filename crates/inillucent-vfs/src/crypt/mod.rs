//! Encryption at rest: a `Vfs` that encrypts every file it opens.
//!
//! Invariant: every byte this file system writes below its caller is either
//! a header, which holds no row, or ciphertext sealed with
//! XChaCha20-Poly1305 under the database's data key. The engine above sees
//! plaintext at the offsets it wrote, so no crate above `inillucent-vfs`
//! knows whether its database is encrypted.
//!
//! It wraps another `Vfs`, usually `OsVfs`, and passes locks, renames and
//! deletes straight through. `tasks/task-2142-encryption-at-rest-tdd.md` is the
//! design; the parts a reader of this module needs are:
//!
//! - **One data key per database**, random, stored in each file's header
//!   wrapped under a key encryption key made from the caller's key. A wrong
//!   key fails one tag check on the header, before any page is read.
//! - **Four kinds of key** (`key.rs`): a passphrase, a raw key, and since
//!   task-3244 an ML-KEM-1024 private or public key. An ML-KEM-1024 database
//!   keeps one ML-KEM ciphertext in each header, and the secret it carries
//!   makes the key encryption key, so the data key is protected by a post
//!   quantum key encapsulation instead of a shared secret.
//! - **Units.** The database file encrypts each page as one unit, with its
//!   trailer in a sector of its own. Logs and journals keep two copies of each
//!   4,032 byte unit and rewrite them in turn, so a torn rewrite never
//!   destroys what an earlier sync made durable. Temporary files use a key
//!   made for this file system and never stored.
//! - **A unit that fails its tag reads as random bytes**, which fail every
//!   page and log checksum the engine keeps, so recovery treats it as the torn
//!   write it usually is. [`CryptVfs::failures`] counts them.

pub mod file;
pub mod header;
pub mod key;
pub mod open;
pub mod unit;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use inillucent_base::crypt::SecretKey;

use crate::contract::Vfs;
use crate::error::VfsResult;
use crate::os::system_randomness;

pub use key::EncryptionKey;
pub use open::{probe, probe_header, Probe};

/// The PBKDF2 iteration count a passphrase gets, which is OWASP's 2023
/// figure for PBKDF2-HMAC-SHA256.
pub const DEFAULT_ITERATIONS: u32 = 600_000;

/// The page size a new database file is created with when nobody says.
pub const DEFAULT_PAGE: u32 = 32_768;

/// State every file of one `CryptVfs` shares: nonces, randomness, a count
/// of failed units, and the key temporary files use.
pub struct Shared {
    /// Random bytes that start every nonce this file system makes.
    prefix: [u8; 16],
    /// How many nonces this file system has made.
    counter: AtomicU64,
    /// How many unit reads failed their tag.
    failures: AtomicU64,
    /// The key for temporary files, made here and never stored.
    ephemeral: SecretKey,
}

impl Shared {
    /// Makes the shared state, taking its randomness from the operating system.
    fn new() -> VfsResult<Shared> {
        let mut prefix = [0u8; 16];
        system_randomness(&mut prefix)?;
        let mut key = [0u8; 32];
        system_randomness(&mut key)?;
        Ok(Shared {
            prefix,
            counter: AtomicU64::new(0),
            failures: AtomicU64::new(0),
            ephemeral: SecretKey::new(key),
        })
    }

    /// Returns a nonce this file system has never returned before: the random
    /// prefix and a counter.
    ///
    /// **Not a system call per write.** 128 random bits make two file systems'
    /// prefixes collide with a probability of about 2^-64 after 2^32 of them,
    /// and the counter makes every nonce of one file system distinct.
    pub fn nonce(&self) -> [u8; 24] {
        let count = self.counter.fetch_add(1, Ordering::Relaxed);
        let mut nonce = [0u8; 24];
        if let Some(target) = nonce.get_mut(..16) {
            target.copy_from_slice(&self.prefix);
        }
        if let Some(target) = nonce.get_mut(16..) {
            target.copy_from_slice(&count.to_le_bytes());
        }
        nonce
    }

    /// Returns random bytes to stand in for a unit that failed its tag.
    ///
    /// @param length - how many
    pub fn filler(&self, length: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; length];
        if system_randomness(&mut bytes).is_err() {
            // Without the operating system's generator, a stream under the
            // temporary key is still unpredictable to whoever changed the file.
            let nonce = self.nonce();
            let _ =
                inillucent_base::crypt::aead::seal(self.ephemeral.bytes(), &nonce, &[], &mut bytes);
        }
        bytes
    }

    /// Counts one unit that failed its tag.
    fn count_failure(&self) {
        self.failures.fetch_add(1, Ordering::Relaxed);
    }
}

/// The key material of one database, once its header has been read or made.
#[derive(Clone)]
struct Context {
    /// The key derivation code.
    kdf: u32,
    /// The iteration count.
    iterations: u32,
    /// The salt.
    salt: [u8; 16],
    /// The database id.
    database_id: [u8; 16],
    /// The ML-KEM-1024 ciphertext and fingerprint, for an ML-KEM key.
    kem: Option<header::KemFields>,
    /// The key encryption key made from the caller's key and the salt.
    kek: SecretKey,
    /// The data key.
    data_key: SecretKey,
}

/// What a `CryptVfs` knows about keys, behind one lock.
struct Keys {
    /// The caller's key, which `rekey` replaces.
    key: EncryptionKey,
    /// The context new files are made with.
    context: Option<Context>,
    /// Data keys already unwrapped, by database id.
    known: Vec<([u8; 16], SecretKey)>,
}

/// A file system that encrypts every file it opens.
pub struct CryptVfs {
    /// The file system underneath, holding ciphertext.
    inner: Arc<dyn Vfs>,
    /// State shared with every open file.
    shared: Arc<Shared>,
    /// The keys, behind a lock because `rekey` replaces them.
    keys: Mutex<Keys>,
    /// The page size a new database file is created with.
    page: u32,
}

impl std::fmt::Debug for CryptVfs {
    /// Names the file system underneath and nothing secret.
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.debug_struct("CryptVfs")
            .field("inner", &self.inner.name())
            .field("page", &self.page)
            .finish()
    }
}
