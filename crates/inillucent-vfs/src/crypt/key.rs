//! The key a database is encrypted with, in each of its kinds, and how each
//! kind makes the key encryption key that wraps a database's data key.
//!
//! Invariant: a key is used only with a header of its own kind. A passphrase
//! opens a PBKDF2 header, a raw key a raw header, and an ML-KEM-1024 private
//! key a header encrypted for its own public key. Any other pairing is refused
//! with a sentence that names what the file needs, before a tag is checked.
//!
//! **The four kinds.**
//!
//! | Kind | Text form | Can create | Can open |
//! |---|---|---|---|
//! | passphrase | any text | yes | yes |
//! | raw key | `x'<64 hex digits>'` | yes | yes |
//! | ML-KEM-1024 private key | `ml-kem-1024-private:<128 hex digits>` | yes | yes |
//! | ML-KEM-1024 public key | `ml-kem-1024-public:<3,136 hex digits>` | yes | no |
//!
//! The private key's text is the 64 byte seed `d || z` of FIPS 203, the form
//! RFC 9935 recommends a private key be kept in. The public key is the
//! encapsulation key `ek`. Whitespace inside the hex is ignored, so a key file
//! can wrap its lines. `inillucent keygen` writes both files.
//!
//! **Why a public key can create.** A database encrypted for a public key
//! keeps one ML-KEM-1024 ciphertext in each file's header. Making that
//! ciphertext needs only the public key, and the process that made it holds the
//! data key until it closes. So a machine that holds only the public key can
//! write an encrypted copy (`inillucent encrypt`, `backup`, `VACUUM INTO`, a
//! rekey) that only the private key's holder can open afterwards.
//! `tasks/task-3244-post-quantum-encryption-tdd.md` is the design.

use inillucent_base::crypt::{kdf, mlkem, SecretKey};
use inillucent_base::sha3::sha3_256;

use super::header::{Header, KemFields, KDF_MLKEM1024, KDF_PBKDF2, KDF_RAW};
use crate::error::{self, VfsResult};
use crate::os::system_randomness;

/// The text a private key file starts with.
pub const PRIVATE_KEY_PREFIX: &str = "ml-kem-1024-private:";

/// The text a public key file starts with.
pub const PUBLIC_KEY_PREFIX: &str = "ml-kem-1024-public:";

/// The label the ML-KEM shared secret is bound to the header with.
const KEM_LABEL: &[u8] = b"inillucent ml-kem-1024 key encryption key, version 1";

/// An ML-KEM-1024 seed, overwritten with zeros when dropped.
#[derive(Clone)]
struct Seed([u8; mlkem::SEED_BYTES]);

impl Drop for Seed {
    /// Overwrites the seed with zeros.
    fn drop(&mut self) {
        self.0 = [0u8; mlkem::SEED_BYTES];
        std::hint::black_box(&self.0);
    }
}

impl Seed {
    /// Expands the seed into its key pair, FIPS 203's `KeyGen_internal`.
    fn expand(&self) -> ([u8; mlkem::PUBLIC_KEY_BYTES], mlkem::PrivateKey) {
        let mut d = [0u8; 32];
        let mut z = [0u8; 32];
        for (slot, byte) in d.iter_mut().chain(z.iter_mut()).zip(self.0.iter()) {
            *slot = *byte;
        }
        let pair = mlkem::key_pair_from_seed(&d, &z);
        d.fill(0);
        z.fill(0);
        pair
    }
}

/// What the caller gave as the key.
#[derive(Clone)]
enum Material {
    /// A passphrase, and the PBKDF2 iteration count new files get.
    Passphrase(Vec<u8>, u32),
    /// A 32 byte key, used as the key encryption key directly.
    Raw(SecretKey),
    /// An ML-KEM-1024 private key: its seed, its public key, and the public
    /// key's fingerprint.
    KemPrivate(Seed, Box<[u8; mlkem::PUBLIC_KEY_BYTES]>, [u8; 32]),
    /// An ML-KEM-1024 public key and its fingerprint.
    KemPublic(Box<[u8; mlkem::PUBLIC_KEY_BYTES]>, [u8; 32]),
    /// Text that starts like an ML-KEM-1024 key and is not one, and why.
    Malformed(&'static str),
}

impl Drop for Material {
    /// Overwrites a passphrase with zeros. The other secrets zero themselves.
    fn drop(&mut self) {
        if let Material::Passphrase(text, _) = self {
            text.fill(0);
            std::hint::black_box(&text);
        }
    }
}

/// The key a database is encrypted with.
///
/// A passphrase, which PBKDF2 turns into a key; 32 raw bytes; or an ML-KEM-1024
/// key pair or public key. [`EncryptionKey::parse`] reads each kind's text form.
#[derive(Clone)]
pub struct EncryptionKey {
    /// The key itself.
    material: Material,
}

impl std::fmt::Debug for EncryptionKey {
    /// Says what kind of key it is and nothing else.
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.material {
            Material::Passphrase(_, iterations) => {
                write!(out, "EncryptionKey(passphrase, {iterations} iterations)")
            }
            Material::Raw(_) => out.write_str("EncryptionKey(raw)"),
            Material::KemPrivate(..) => out.write_str("EncryptionKey(ML-KEM-1024 private key)"),
            Material::KemPublic(..) => out.write_str("EncryptionKey(ML-KEM-1024 public key)"),
            Material::Malformed(why) => write!(out, "EncryptionKey(malformed: {why})"),
        }
    }
}

/// How a new database's files are keyed: the header fields that say how, and
/// the key encryption key they lead to.
pub(crate) struct Derivation {
    /// The key derivation code.
    pub kdf: u32,
    /// The PBKDF2 iteration count, zero for the other kinds.
    pub iterations: u32,
    /// The PBKDF2 salt, random for every kind.
    pub salt: [u8; 16],
    /// The ML-KEM-1024 header fields, for a key pair or a public key.
    pub kem: Option<KemFields>,
    /// The key encryption key.
    pub kek: SecretKey,
}

/// Makes the key encryption key from an ML-KEM shared secret, bound to the
/// ciphertext and the public key it was made for.
///
/// @param shared - the shared secret
/// @param kem - the header's ciphertext and fingerprint
fn kem_key_encryption_key(shared: &[u8; 32], kem: &KemFields) -> SecretKey {
    let mut message = KEM_LABEL.to_vec();
    message.extend_from_slice(kem.ciphertext.as_slice());
    message.extend_from_slice(&kem.fingerprint);
    SecretKey::new(kdf::hmac_sha256(shared, &message))
}

/// Decodes the hex after a prefix into exactly `N` bytes.
///
/// @param hex - the text after the prefix
fn exact_hex<const N: usize>(hex: &str) -> Option<[u8; N]> {
    let digits = hex.chars().filter(|c| !c.is_whitespace()).count();
    let bytes = inillucent_base::crypt::hex_bytes(hex);
    match digits == N.saturating_mul(2) && bytes.len() == N {
        true => Some(inillucent_base::crypt::from_hex(hex)),
        false => None,
    }
}

impl EncryptionKey {
    /// A passphrase, stretched with PBKDF2 at [`super::DEFAULT_ITERATIONS`].
    ///
    /// @param text - the passphrase
    pub fn passphrase(text: &str) -> EncryptionKey {
        EncryptionKey::passphrase_with_iterations(text, super::DEFAULT_ITERATIONS)
    }

    /// A passphrase with a stated PBKDF2 iteration count for new files.
    ///
    /// An existing file keeps the count its header records. Tests use a small
    /// count; an application should not.
    ///
    /// @param text - the passphrase
    /// @param iterations - the work factor, at least one
    pub fn passphrase_with_iterations(text: &str, iterations: u32) -> EncryptionKey {
        EncryptionKey {
            material: Material::Passphrase(text.as_bytes().to_vec(), iterations.max(1)),
        }
    }

    /// A raw 32 byte key.
    ///
    /// @param bytes - the key
    pub fn raw(bytes: [u8; 32]) -> EncryptionKey {
        EncryptionKey {
            material: Material::Raw(SecretKey::new(bytes)),
        }
    }

    /// An ML-KEM-1024 key pair from its 64 byte seed `d || z`.
    ///
    /// @param seed - the seed
    pub fn ml_kem_private(seed: [u8; mlkem::SEED_BYTES]) -> EncryptionKey {
        let seed = Seed(seed);
        let (public, _) = seed.expand();
        let fingerprint = sha3_256(&public);
        EncryptionKey {
            material: Material::KemPrivate(seed, Box::new(public), fingerprint),
        }
    }

    /// An ML-KEM-1024 public key, or a key that reports itself malformed when
    /// the bytes fail FIPS 203's modulus check.
    ///
    /// @param public - the encapsulation key, 1,568 bytes
    pub fn ml_kem_public(public: [u8; mlkem::PUBLIC_KEY_BYTES]) -> EncryptionKey {
        if !mlkem::public_key_is_valid(&public) {
            return EncryptionKey::malformed("the ML-KEM-1024 public key is not a valid key");
        }
        let fingerprint = sha3_256(&public);
        EncryptionKey {
            material: Material::KemPublic(Box::new(public), fingerprint),
        }
    }

    /// Makes a new ML-KEM-1024 key pair from the operating system's
    /// randomness, and returns it as a private key.
    pub fn generate_ml_kem() -> VfsResult<EncryptionKey> {
        let mut seed = [0u8; mlkem::SEED_BYTES];
        system_randomness(&mut seed)?;
        let key = EncryptionKey::ml_kem_private(seed);
        seed.fill(0);
        Ok(key)
    }

    /// A key that cannot be used, with the reason it gives when it is.
    ///
    /// @param why - the sentence
    fn malformed(why: &'static str) -> EncryptionKey {
        EncryptionKey {
            material: Material::Malformed(why),
        }
    }

    /// Reads a key from its text form: `x'<64 hex digits>'` is a raw key,
    /// `ml-kem-1024-private:` and `ml-kem-1024-public:` followed by hex are
    /// ML-KEM-1024 keys, and anything else is a passphrase.
    ///
    /// Text that starts with an ML-KEM prefix and does not hold a key of the
    /// right length is never read as a passphrase: it makes a key that
    /// [`EncryptionKey::problem`] reports, so a damaged key file fails with a
    /// sentence instead of creating a database under the wrong key.
    ///
    /// @param text - the key as a caller typed it
    pub fn parse(text: &str) -> EncryptionKey {
        let trimmed = text.trim();
        if let Some(hex) = trimmed.strip_prefix(PRIVATE_KEY_PREFIX) {
            return match exact_hex::<{ mlkem::SEED_BYTES }>(hex) {
                Some(seed) => EncryptionKey::ml_kem_private(seed),
                None => EncryptionKey::malformed(
                    "the ML-KEM-1024 private key must be ml-kem-1024-private: followed by 128 hex digits",
                ),
            };
        }
        if let Some(hex) = trimmed.strip_prefix(PUBLIC_KEY_PREFIX) {
            return match exact_hex::<{ mlkem::PUBLIC_KEY_BYTES }>(hex) {
                Some(public) => EncryptionKey::ml_kem_public(public),
                None => EncryptionKey::malformed(
                    "the ML-KEM-1024 public key must be ml-kem-1024-public: followed by 3136 hex digits",
                ),
            };
        }
        let inner = trimmed
            .strip_prefix("x'")
            .or_else(|| trimmed.strip_prefix("X'"))
            .and_then(|rest| rest.strip_suffix('\''));
        if let Some(hex) = inner {
            if let Some(bytes) = exact_hex::<32>(hex) {
                return EncryptionKey::raw(bytes);
            }
        }
        EncryptionKey::passphrase(text)
    }

    /// Returns why this key cannot be used, for a key whose text started like
    /// an ML-KEM-1024 key and was not one.
    pub fn problem(&self) -> Option<&'static str> {
        match &self.material {
            Material::Malformed(why) => Some(why),
            _ => None,
        }
    }

    /// Reports whether this key is empty, which means "no encryption" to
    /// `ATTACH ... KEY ''` and `PRAGMA rekey = ''`.
    pub fn is_empty(&self) -> bool {
        matches!(&self.material, Material::Passphrase(text, _) if text.is_empty())
    }

    /// Reports whether this is an ML-KEM-1024 key, private or public.
    pub fn is_ml_kem(&self) -> bool {
        matches!(
            &self.material,
            Material::KemPrivate(..) | Material::KemPublic(..)
        )
    }

    /// Returns the ML-KEM-1024 public key of a private or public key.
    pub fn ml_kem_public_key(&self) -> Option<[u8; mlkem::PUBLIC_KEY_BYTES]> {
        match &self.material {
            Material::KemPrivate(_, public, _) | Material::KemPublic(public, _) => Some(**public),
            _ => None,
        }
    }

    /// Returns the text form of this key, for an ML-KEM-1024 key: what
    /// `inillucent keygen` writes to the two key files. Passphrases and raw
    /// keys return `None`, because their text is whatever the caller gave.
    pub fn ml_kem_text(&self) -> Option<String> {
        let hex = |bytes: &[u8]| inillucent_base::hash::to_hex(bytes);
        match &self.material {
            Material::KemPrivate(seed, _, _) => {
                Some(format!("{PRIVATE_KEY_PREFIX}{}", hex(&seed.0)))
            }
            Material::KemPublic(public, _) => {
                Some(format!("{PUBLIC_KEY_PREFIX}{}", hex(public.as_slice())))
            }
            _ => None,
        }
    }

    /// Returns the public key alone, for a private key: what may be handed
    /// to a machine that should write encrypted copies and never read them.
    pub fn public_part(&self) -> Option<EncryptionKey> {
        match &self.material {
            Material::KemPrivate(_, public, fingerprint) => Some(EncryptionKey {
                material: Material::KemPublic(public.clone(), *fingerprint),
            }),
            _ => None,
        }
    }

    /// Returns the sentence that says why this key cannot open a file whose
    /// header has the given derivation and fingerprint, or `None` when it is
    /// the right kind (whether it is the right key is for the tag to say).
    ///
    /// @param kdf - the header's key derivation code
    /// @param fingerprint - the header's public key fingerprint, if any
    pub fn mismatch(&self, kdf: u32, fingerprint: Option<&[u8; 32]>) -> Option<&'static str> {
        match (&self.material, kdf) {
            (Material::Malformed(why), _) => Some(why),
            (Material::KemPublic(..), _) => Some(
                "an ML-KEM-1024 public key can write an encrypted database but cannot open one. \
                 Open it with the private key",
            ),
            (Material::KemPrivate(_, _, own), KDF_MLKEM1024) => match fingerprint == Some(own) {
                true => None,
                false => Some("this database was encrypted for a different ML-KEM-1024 key"),
            },
            (_, KDF_MLKEM1024) => Some(
                "this database was encrypted for an ML-KEM-1024 public key. Open it with the \
                 matching private key",
            ),
            (Material::KemPrivate(..), _) => Some(
                "this database was encrypted with a passphrase or a raw key, not an ML-KEM-1024 key",
            ),
            (Material::Raw(_), KDF_RAW) | (Material::Passphrase(..), KDF_PBKDF2) => None,
            // A passphrase against a raw key header, or the other way round,
            // is reported the way a wrong key is, as it always has been.
            (Material::Raw(_), _) | (Material::Passphrase(..), _) => {
                Some("the key is not the kind this file was encrypted with")
            }
        }
    }

    /// Makes the key encryption key for an existing header, or says why this
    /// key cannot be the one the header was made with.
    ///
    /// @param head - the file's header
    pub(crate) fn key_encryption_key(&self, head: &Header) -> Result<SecretKey, &'static str> {
        let fingerprint = head.kem.as_ref().map(|kem| &kem.fingerprint);
        if let Some(why) = self.mismatch(head.kdf, fingerprint) {
            return Err(why);
        }
        match (&self.material, &head.kem) {
            (Material::Raw(key), _) => Ok(key.clone()),
            (Material::Passphrase(text, _), _) => {
                let mut out = [0u8; 32];
                kdf::pbkdf2_sha256(text, &head.salt, head.iterations, &mut out);
                let key = SecretKey::new(out);
                out.fill(0);
                Ok(key)
            }
            (Material::KemPrivate(seed, _, _), Some(kem)) => {
                let (_, private) = seed.expand();
                let mut shared = mlkem::decapsulate(&private, kem.ciphertext.as_slice());
                let key = kem_key_encryption_key(&shared, kem);
                shared.fill(0);
                Ok(key)
            }
            _ => Err("the key is not the kind this file was encrypted with"),
        }
    }

    /// Makes the derivation a new database's files get: a fresh salt, and for
    /// an ML-KEM-1024 key a fresh encapsulation to its public key.
    pub(crate) fn fresh_derivation(&self) -> VfsResult<Derivation> {
        let mut salt = [0u8; 16];
        system_randomness(&mut salt)?;
        match &self.material {
            Material::Passphrase(text, iterations) => {
                let mut out = [0u8; 32];
                kdf::pbkdf2_sha256(text, &salt, *iterations, &mut out);
                let kek = SecretKey::new(out);
                out.fill(0);
                Ok(Derivation {
                    kdf: KDF_PBKDF2,
                    iterations: *iterations,
                    salt,
                    kem: None,
                    kek,
                })
            }
            Material::Raw(key) => Ok(Derivation {
                kdf: KDF_RAW,
                iterations: 0,
                salt,
                kem: None,
                kek: key.clone(),
            }),
            Material::KemPrivate(_, public, fingerprint)
            | Material::KemPublic(public, fingerprint) => {
                let mut message = [0u8; 32];
                system_randomness(&mut message)?;
                let encapsulated = mlkem::encapsulate(public.as_slice(), &message);
                message.fill(0);
                let (ciphertext, mut shared) = encapsulated.ok_or_else(|| {
                    error::misuse("the ML-KEM-1024 public key is not a valid key")
                })?;
                let kem = KemFields {
                    ciphertext: Box::new(ciphertext),
                    fingerprint: *fingerprint,
                };
                let kek = kem_key_encryption_key(&shared, &kem);
                shared.fill(0);
                Ok(Derivation {
                    kdf: KDF_MLKEM1024,
                    iterations: 0,
                    salt,
                    kem: Some(kem),
                    kek,
                })
            }
            Material::Malformed(why) => Err(error::misuse(*why)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A generated private key's text reads back as the same key, and its
    /// public part reads back as the public key.
    #[test]
    fn key_text_round_trips() {
        let key = EncryptionKey::generate_ml_kem().expect("randomness");
        let text = key.ml_kem_text().expect("an ML-KEM key");
        assert!(text.starts_with(PRIVATE_KEY_PREFIX));
        assert_eq!(text.len(), PRIVATE_KEY_PREFIX.len() + 128);
        let again = EncryptionKey::parse(&format!("{text}\n"));
        assert_eq!(again.ml_kem_public_key(), key.ml_kem_public_key());
        let public = key.public_part().expect("a private key");
        let public_text = public.ml_kem_text().expect("text");
        assert_eq!(public_text.len(), PUBLIC_KEY_PREFIX.len() + 3_136);
        let wrapped: String = public_text
            .as_bytes()
            .chunks(64)
            .map(|line| format!("{}\n", String::from_utf8_lossy(line)))
            .collect();
        let read = EncryptionKey::parse(&wrapped);
        assert!(read.problem().is_none(), "{read:?}");
        assert_eq!(read.ml_kem_public_key(), key.ml_kem_public_key());
    }

    /// Damaged ML-KEM text is reported, never read as a passphrase.
    #[test]
    fn damaged_key_text_is_a_problem() {
        assert!(EncryptionKey::parse("ml-kem-1024-private:abcd")
            .problem()
            .is_some());
        assert!(EncryptionKey::parse("ml-kem-1024-public:00")
            .problem()
            .is_some());
        let bad_modulus = format!("{PUBLIC_KEY_PREFIX}{}", "ff".repeat(1_568));
        assert!(EncryptionKey::parse(&bad_modulus).problem().is_some());
        assert!(EncryptionKey::parse("a passphrase").problem().is_none());
        assert!(EncryptionKey::parse(&format!("x'{}'", "ab".repeat(32)))
            .problem()
            .is_none());
    }

    /// A derivation made with the public key is opened by the private key and
    /// by nothing else.
    #[test]
    fn only_the_private_key_opens_what_the_public_key_made() {
        let private = EncryptionKey::generate_ml_kem().expect("randomness");
        let public = private.public_part().expect("public");
        let made = public.fresh_derivation().expect("derivation");
        let head = Header {
            kdf: made.kdf,
            iterations: made.iterations,
            layout: 1,
            unit: 4_096,
            salt: made.salt,
            database_id: [1; 16],
            file_id: [2; 16],
            generation: 1,
            wrap_nonce: [0; 24],
            wrapped: [0; 32],
            wrap_tag: [0; 16],
            kem: made.kem,
        };
        let opened = private
            .key_encryption_key(&head)
            .expect("the private key opens it");
        assert_eq!(opened.bytes(), made.kek.bytes());
        assert!(public.key_encryption_key(&head).is_err());
        let other = EncryptionKey::generate_ml_kem().expect("randomness");
        assert_eq!(
            other.key_encryption_key(&head).err(),
            Some("this database was encrypted for a different ML-KEM-1024 key")
        );
        assert!(EncryptionKey::passphrase("x")
            .key_encryption_key(&head)
            .is_err());
    }
}
