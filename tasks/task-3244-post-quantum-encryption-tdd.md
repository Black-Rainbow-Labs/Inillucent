# Post quantum encryption: ML-KEM-1024 keys for encrypted databases

## Summary

Inillucent encrypts a database with XChaCha20-Poly1305 under a random 256 bit data key, and wraps
that data key with a key made from a passphrase or a raw key
([`task-2142-encryption-at-rest-tdd.md`](task-2142-encryption-at-rest-tdd.md)). Every part of that
design is symmetric. A 256 bit symmetric key keeps about 128 bits of security against a quantum
computer, so the page encryption needs no change.

What Inillucent did not have is public key encryption: a way for one machine to write an encrypted
database that only another party can open. That is the part of cryptography a quantum computer
breaks, and it is the part NSA and NIST now require to move to post quantum algorithms. This design
adds it with ML-KEM-1024, the key encapsulation mechanism of FIPS 203 and the one NSA's CNSA 2.0
requires.

After this change:

- `inillucent keygen team` writes `team.private.key` and `team.public.key`, an ML-KEM-1024 key pair.
- A database created or opened with the private key file is encrypted for that key pair.
- The public key file alone can write an encrypted database (`encrypt`, `backup`, `VACUUM INTO`,
  `rekey`) that only the private key opens.
- `PRAGMA encryption` answers `xchacha20-poly1305+ml-kem-1024` for such a database.
- Every public key operation in Inillucent is post quantum. There is no RSA or elliptic curve key
  option to choose by mistake.

## Terms

| Term | Meaning |
|---|---|
| **ML-KEM** | Module Lattice Key Encapsulation Mechanism, FIPS 203 (August 2024). Formerly called Kyber |
| **ML-KEM-1024** | The ML-KEM parameter set with module rank 4, NIST security category 5 |
| **Key encapsulation** | The public key holder makes a random shared secret and a ciphertext that carries it. Only the private key recovers the secret from the ciphertext |
| **Encapsulation key, `ek`** | The ML-KEM public key, 1,568 bytes |
| **Decapsulation key, `dk`** | The ML-KEM private key, 3,168 bytes expanded, made from a 64 byte seed `d || z` |
| **Data key** | The random 32 byte key that encrypts every page of a database (task-2142) |
| **Key encryption key** | The key that wraps the data key in each file's header |
| **CNSA 2.0** | NSA's Commercial National Security Algorithm Suite 2.0 |

## Research

### What the agencies say

| Source | What it says |
|---|---|
| NSA CNSA 2.0 | Key establishment uses ML-KEM-1024. ML-KEM-512 and ML-KEM-768 are not approved. Symmetric encryption uses AES-256, hashing uses SHA-384 or SHA-512, signatures use ML-DSA-87, and firmware signing uses LMS or XMSS. New National Security System acquisitions must support CNSA 2.0 from January 1, 2027. CNSA 2.0 does not forbid ML-KEM on its own; hybrid use is allowed during the transition. |
| NSA, October 1, 2026 | NSA opened a Post-Quantum Cryptography resource hub and restated CNSSP 15: new commercial systems for National Security Systems must support quantum resistant algorithms from 2027, and systems that cannot are to be phased out by 2030. |
| NIST FIPS 203, 204, 205 | ML-KEM, ML-DSA and SLH-DSA, published August 13, 2024. |
| NIST IR 8547, final October 27, 2026 | Quantum vulnerable public key algorithms (RSA, elliptic curve Diffie-Hellman, ECDSA) are deprecated after 2030 and disallowed after 2035, at every key size. |
| NIST, March 2025 | HQC selected as a fifth algorithm, a backup key encapsulation, to be FIPS 207. No draft is published yet. |
| ANSSI (France), BSI (Germany) | Recommend combining ML-KEM with a classical key exchange (hybrid) during the transition. |
| IETF RFC 10024 | Hybrid ML-KEM groups for TLS 1.3, including X25519MLKEM768. |
| IETF RFC 9935 (March 2026) | ML-KEM private keys are best stored as the 64 byte seed. |

Sources: [NSA PQC resources](https://www.nsa.gov/Cybersecurity/Post-Quantum-Cybersecurity-Resources/),
[CNSA 2.0 guide](https://postquantum.com/cnsa-2-0/complete-guide/),
[NIST IR 8547 coverage](https://www.helpnetsecurity.com/2026/10/28/nist-post-quantum-cryptography-migration-roadmap/),
[NIST HQC selection](https://www.nist.gov/news-events/news/2025/03/nist-selects-hqc-fifth-algorithm-post-quantum-encryption),
[RFC 9935](https://www.rfc-editor.org/rfc/rfc9935.html),
[RFC 10024](https://datatracker.ietf.org/doc/rfc10024/),
[ANSSI position paper](https://cyber.gouv.fr/sites/default/files/document/follow_up_position_paper_on_post_quantum_cryptography.pdf).

### What a quantum computer breaks in Inillucent

| Part | Algorithm | Against a quantum computer |
|---|---|---|
| page, log and journal encryption | XChaCha20-Poly1305, 256 bit key | Grover's algorithm halves the key strength to about 128 bits. Safe |
| key from a passphrase | PBKDF2-HMAC-SHA256, 600,000 rounds | The weak point is the passphrase, with or without a quantum computer. A 256 bit output keeps 128 bits against Grover |
| key file header integrity | SHA-256 | Collision resistance drops to about 85 bits against the best known quantum attack. The header's tag, not the hash, is what authenticates it |
| a raw key | 32 bytes | Safe |
| public key encryption | none before this change | This is what this design adds |
| TLS to PostgreSQL and MySQL in `inillucent migrate` | the operating system's TLS library | Key exchange is classical unless the library negotiates a hybrid group. OpenSSL 3.5 and later offer X25519MLKEM768 by default, Apple's macOS 26 does too, and Windows Schannel has hybrid ML-KEM groups since KB5089573. Inillucent uses the system library, so it gets these without a change |

The threat the agencies describe is "harvest now, decrypt later": somebody records ciphertext today
and decrypts it when a large quantum computer exists. A database file encrypted with a passphrase
or a raw key is not exposed to that, because nothing in it depends on a public key. A database
encrypted for somebody else's public key would be, if that public key were RSA or elliptic curve.
So the post quantum change is to make the public key option exist, and make it ML-KEM.

### Other embedded databases

SQLCipher, SQLite SEE, Turso and DuckDB offer only symmetric keys. None offers public key
encryption of a database file, so there is no format to follow. `age` (the file encryption tool)
added ML-KEM-768 hybrid recipients in 2025, which is the closest design: a file key wrapped once
per recipient by a key encapsulation.

## Decisions

### 1. ML-KEM-1024 alone, written first party

ML-KEM-1024 is the only parameter set CNSA 2.0 approves, so it is the only one offered. A choice
between 512, 768 and 1024 would be a choice a user could get wrong, and the cost difference is
small next to opening a file.

**Pure ML-KEM, not a hybrid with X25519.** CNSA 2.0 accepts ML-KEM-1024 alone. A hybrid protects
against a flaw in ML-KEM itself or in its implementation. The implementation risk is reduced by
checking every function against NIST's own test vectors (below). A hybrid would add a first party
X25519, which is a second implementation to get right, for a file format whose page encryption is
already symmetric. This is recorded as a possible follow up and is not done here.

**First party, like every other primitive in `inillucent-base::crypt`.** An encrypted database is a
file format, and a file format must not change when a dependency is upgraded.
`docs/dependency-policy.md` already lists SHA-256, SHA-3, ChaCha20, Poly1305 and PBKDF2 for this
reason. ML-KEM needs SHA3-256, SHA3-512, SHAKE128 and SHAKE256. The SHA-3 sponge already existed in
`inillucent-base/src/sha3.rs` for `sha3_query()`; SHAKE is added to it.

| Function | Standard | Checked against |
|---|---|---|
| SHAKE128, SHAKE256 | FIPS 202 | FIPS 202 example values, and a squeeze read in pieces against one read whole |
| ML-KEM-1024 key generation | FIPS 203 Algorithm 16 | all 25 ML-KEM-1024 `keyGen` cases of NIST ACVP |
| ML-KEM-1024 encapsulation | FIPS 203 Algorithm 17 | all 25 ML-KEM-1024 `encapsulation` cases of NIST ACVP |
| ML-KEM-1024 decapsulation | FIPS 203 Algorithm 18 | all 10 ML-KEM-1024 `decapsulation` cases, including changed ciphertexts that must give the implicit rejection secret |
| the key checks | FIPS 203 section 7 | all 20 ML-KEM-1024 `encapsulationKeyCheck` and `decapsulationKeyCheck` cases |
| compression | FIPS 203 section 4.2.1 | every coefficient and width against exact division |

The vectors come from `usnistgov/ACVP-Server`, `gen-val/json-files/ML-KEM-keyGen-FIPS203` and
`ML-KEM-encapDecap-FIPS203`. The ML-KEM-1024 cases are kept in
`crates/inillucent-base/src/crypt/vectors/ml_kem_1024.txt`, with long outputs stored as their
SHA3-256 to keep the file to 281 KB.

**Constant time.** No function branches on or indexes by a secret value. Coefficients are reduced
with Barrett reduction and a masked subtraction. Compression divides by `q` with a multiply and a
shift, never a division instruction, which avoids the KyberSlash timing problem. Decapsulation
compares the ciphertexts with an OR of byte differences and selects the shared secret with a mask.
Only sampling of the public matrix branches, on public bytes, which FIPS 203 allows.

### 2. How a database uses a key pair

The task-2142 design already has one data key per database, wrapped in each file's header under a
key encryption key. Only the way the key encryption key is made changes:

```mermaid
flowchart LR
    Public["ML-KEM-1024 public key"] -->|"Encaps"| Ct["ciphertext, 1,568 bytes<br/>stored in each header"]
    Public -->|"Encaps"| Secret["shared secret"]
    Secret -->|"HMAC-SHA256 with label,<br/>ciphertext, key fingerprint"| Kek["key encryption key"]
    Kek -->|"XChaCha20-Poly1305"| Wrapped["wrapped data key<br/>in each header"]
    Private["ML-KEM-1024 private key"] -->|"Decaps(ciphertext)"| Secret
```

1. When a database is created with an ML-KEM key, the file system makes one encapsulation to the
   public key. The ciphertext goes in the header of every file of the database, the same way the
   PBKDF2 salt does.
2. The key encryption key is `HMAC-SHA256(shared secret, label || ciphertext || fingerprint)`, where
   the label is `inillucent ml-kem-1024 key encryption key, version 1` and the fingerprint is the
   SHA3-256 of the public key (`H(ek)` in FIPS 203). Binding the ciphertext and the key in means a
   header whose ciphertext was swapped gives a different key encryption key, and the data key's tag
   fails.
3. Opening a file decapsulates the header's ciphertext with the private key and makes the same key
   encryption key. A wrong private key gives FIPS 203's implicit rejection secret, a different key
   encryption key, and a failed tag. The fingerprint is checked first, so a wrong key pair is named
   as such before any work is done.
4. The process that created the file holds the data key until it closes, so creating needs only the
   public key. This is what lets a machine that holds only the public key write encrypted copies.

### 3. The header gets a version 2

| Bytes | Version 1 (passphrase, raw key) | Version 2 (ML-KEM-1024) |
|---|---|---|
| 0 to 8 | magic `INLCRYPT` | same |
| 8 to 12 | version 1 | version 2 |
| 16 to 20 | key derivation 0 (raw) or 1 (PBKDF2) | key derivation 2 (ML-KEM-1024) |
| 20 to 160 | iterations, layout, unit, salt, ids, generation, wrap nonce, wrapped key, tag | same |
| 160 to 192 | SHA-256 of bytes 0 to 160 | SHA-256 of bytes 0 to 160 and 192 to 1,792 |
| 192 to 1,760 | unused | ML-KEM-1024 ciphertext |
| 1,760 to 1,792 | unused | SHA3-256 of the public key |

The associated data of the wrapped key is still bytes 0 to 80, which now includes the version. A
slot whose version and key derivation code disagree is torn. A build from before this change reads
a version 2 slot as torn, so it refuses the file with "the file is not encrypted, or its header is
damaged" instead of misreading it. A version 1 file is written and read exactly as before. The
header fits in the 4,096 byte slot that task-2142 already reserved, so no unit moves.

### 4. Keys in text

| Kind | Text | Where |
|---|---|---|
| private key | `ml-kem-1024-private:` followed by 128 hex digits, the seed `d || z` | `<name>.private.key`, mode 0600 on Unix |
| public key | `ml-kem-1024-public:` followed by 3,136 hex digits, `ek` | `<name>.public.key` |

`EncryptionKey::parse` already turns every key text into a key, and every program and driver calls
it: `--key-file`, `INILLUCENT_KEY`, `INILLUCENT_KEY_FILE`, `INILLUCENT_NEW_KEY`, `-key-file` on the
shell, `ATTACH ... KEY`, `PRAGMA rekey`, the C library's `inillucent_open_with_key`, and the `key`
option of every package. So an ML-KEM key works in all of them with no change to any of them.

The seed form follows RFC 9935's recommendation. Whitespace inside the hex is ignored, so a key file
can wrap its lines. Text that starts with an ML-KEM prefix and does not hold a key of the right
length, or a public key that fails FIPS 203's modulus check, is never read as a passphrase. It
fails with a sentence, and no file is created.

### 5. Errors

All of these are `SQLITE_NOTADB`, status `corrupt`, as a wrong key already is, except the damaged
key text, which is refused before any file is opened.

| Case | Message |
|---|---|
| a public key opens an existing database | an ML-KEM-1024 public key can write an encrypted database but cannot open one. Open it with the private key |
| the private key of another key pair | this database was encrypted for a different ML-KEM-1024 key |
| a passphrase or raw key opens an ML-KEM database | this database was encrypted for an ML-KEM-1024 public key. Open it with the matching private key |
| a private key opens a passphrase or raw key database | this database was encrypted with a passphrase or a raw key, not an ML-KEM-1024 key |
| damaged private key text | the ML-KEM-1024 private key must be ml-kem-1024-private: followed by 128 hex digits |

A passphrase given to a raw key database, and the other way round, still say "file is not a
database, or the key is wrong", as before.

### 6. `inillucent keygen`

`inillucent keygen <name>` writes both files and refuses to replace either one, because replacing a
private key locks its owner out of every database encrypted for it. It is not served over MCP, for
the same reason `encrypt`, `decrypt` and `rekey` are not: the person who will hold a private key
should be the one who makes it.

### 7. "By default"

Every Inillucent build has ML-KEM-1024. There is no feature flag and no classical public key
option. `keygen` makes ML-KEM-1024 keys and nothing else. A passphrase and a raw key keep working
as before, because a symmetric key is already at the 128 bit post quantum level and changing the
default would make every existing script create a different kind of database.

### 8. What this does not do

- **AES-256 for the pages.** CNSA 2.0 lists AES-256, not ChaCha20. XChaCha20-Poly1305 with a 256
  bit key has the same post quantum strength. Offering AES-256-GCM would need a first party AES
  that is constant time without AES-NI, which task-2142 decided against. A follow up could add it
  as a choice for deployments that must be CNSA 2.0 compliant on paper.
- **SHA-384 for the header digest and PBKDF2.** Same reason: CNSA 2.0 lists SHA-384 and SHA-512.
  The header digest only detects torn slots, and the authentication is the AEAD tag.
- **More than one key per database.** A database is encrypted for one key. Several recipients, as
  `age` does, would need one wrapped data key per recipient in the header.
- **Signatures.** Release artifacts are signed by the release process, which is outside this
  repository's engine. ML-DSA for that is a separate question.
- **Hybrid ML-KEM with X25519.** See decision 1.

## Tests

| Test | What it checks |
|---|---|
| `inillucent-base` `crypt::mlkem::tests` | all 80 ML-KEM-1024 ACVP cases, the NTT tables, compression rounding, a round trip, a changed ciphertext |
| `inillucent-base` `sha3::tests::shake_matches_its_published_vectors` | SHAKE128 and SHAKE256 |
| `inillucent-vfs` `crypt::header::tests` | a version 2 slot round trips, its ciphertext and fingerprint are covered by the digest, a mismatched version is torn |
| `inillucent-vfs` `crypt::key::tests` | key text round trips, damaged text is reported, only the private key opens what the public key made |
| `inillucent-vfs` `tests/crypt.rs` | the public key writes what only the private key reads, through the file system; the conformance suite with an ML-KEM key; rekey from a passphrase to an ML-KEM key and back |
| `inillucent-compat` `engine::encryption_at_rest` | no row in plaintext in the database file or its log, every index after a reopen, `PRAGMA encryption`, every wrong key refused with its sentence, `export_to`, `VACUUM INTO` and `rekey` with the public key, `ATTACH ... KEY` with a private key |
| `inillucent-compat` `e2e::cli_commands::keygen_makes_a_post_quantum_key_pair` | `keygen`, file mode 0600, refusal to replace, `encrypt` with the public key, the public key refused, the private key through the CLI and the shell |
| `inillucent-compat` `tooling::command_parity` | `keygen` is listed as not served over MCP, with its reason |

## Cost

ML-KEM-1024 adds one key generation from the seed and one decapsulation each time a database is
opened, and one encapsulation each time one is created. Measured on 2026-12-04 on the MacBook Pro
with the CLI build: `SELECT 1` through the whole program took 7 to 8 ms with a raw key and 7 to 8 ms
with an ML-KEM-1024 private key, eight runs each, so the cost is below what a whole process run can
show. A passphrase costs about 200 ms per open in PBKDF2, so an ML-KEM key opens faster than a
passphrase. The ciphertext and fingerprint sit inside the 4,096 byte header slots every encrypted
file already has, so the files are the same size.

## Pages to update

- `docs/encryption.md`: key pairs, `keygen`, the new pragma answer, the errors, the cost.
- `docs/glossary.md`: ML-KEM, key pair, public key.
- `docs/dependency-policy.md`: ML-KEM and SHAKE in the first party list.
- `docs/pragmas.md`, `docs/sql.md`: the `PRAGMA encryption` answer.
- `README.md`, `CHANGELOG.md`, `docs/feature-comparison.md`.
- `agent-skills/inillucent-develop/SKILL.md` and `agent-skills/inillucent-mcp/SKILL.md`: `keygen` is
  not served over MCP.
- inillucent.com: the encryption chapter and the command list. These are on the
  `task-3244-pqc-docs` branch of `black-rainbow-labs-sites` and are merged and deployed only after
  the release that ships key pairs.
