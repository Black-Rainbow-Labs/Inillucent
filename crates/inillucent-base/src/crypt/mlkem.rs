//! ML-KEM-1024, the module lattice key encapsulation mechanism of FIPS 203.
//!
//! Invariant: every function here matches the NIST ACVP test vectors for
//! ML-KEM-1024 (`vectors/ml_kem_1024.txt`, checked below), and none of them
//! branches on or indexes by a secret value. Rejection sampling of the public
//! matrix branches on public bytes only, which FIPS 203 allows.
//!
//! ML-KEM-1024 is the one parameter set here because it is the one NSA's
//! CNSA 2.0 approves. ML-KEM-512 and ML-KEM-768 differ only in `K` and the
//! compression widths, and nothing in Inillucent needs them.
//!
//! How an encrypted database uses it is in `inillucent-vfs/src/crypt`: a
//! database encrypted for a public key stores one ciphertext in each file's
//! header, and the shared secret it encapsulates is what wraps the data key.
//!
//! The arithmetic is on coefficients in `[0, q)` held in `u16`, with Barrett
//! reduction and constant time conditional subtraction. There is no division
//! by `q` anywhere a secret value reaches, which is the timing problem known as
//! KyberSlash.

use crate::sha3::{sha3_256, sha3_512_halves, Shake};

/// The bytes of an ML-KEM-1024 encapsulation (public) key.
pub const PUBLIC_KEY_BYTES: usize = 1_568;

/// The bytes of an ML-KEM-1024 decapsulation (private) key in its expanded form.
pub const PRIVATE_KEY_BYTES: usize = 3_168;

/// The bytes of an ML-KEM-1024 ciphertext.
pub const CIPHERTEXT_BYTES: usize = 1_568;

/// The bytes of a shared secret.
pub const SHARED_SECRET_BYTES: usize = 32;

/// The bytes of the seed `d || z` a key pair is made from, which is the form
/// RFC 9935 recommends a private key be stored in.
pub const SEED_BYTES: usize = 64;

/// Coefficients per polynomial.
const N: usize = 256;

/// The modulus.
const Q: u32 = 3_329;

/// Half the modulus, rounded down.
const HALF_Q: u32 = 1_664;

/// The module rank of ML-KEM-1024.
const K: usize = 4;

/// The compression width of `u`.
const DU: u32 = 11;

/// The compression width of `v`.
const DV: u32 = 5;

/// `floor(2^32 / q)`, the Barrett constant.
const BARRETT: u64 = 1_290_167;

/// `128^-1 mod q`, the scale of the inverse NTT.
const INVERSE_128: u16 = 3_303;

/// Bytes of one polynomial at 12 bits a coefficient.
const POLY_BYTES: usize = 384;

/// Bytes of the encoded vector `t` in a public key.
const VECTOR_BYTES: usize = 1_536;

/// Bytes of `c1`, the compressed `u`.
const C1_BYTES: usize = 1_408;

/// Bytes of one compressed polynomial of `u`.
const U_POLY_BYTES: usize = 352;

/// Bytes of the expanded private key's ciphertext part, `dk_pke`.
const PKE_PRIVATE_BYTES: usize = 1_536;

/// A polynomial, coefficients in `[0, q)`.
type Poly = [u16; N];

/// A vector of `K` polynomials.
type Vector = [Poly; K];

/// The matrix `A` in the NTT domain, row by row.
type Matrix = [Vector; K];

/// Reverses the low seven bits of `value`.
///
/// Evaluated by the compiler only; an overflow here is a build error, never a
/// run time one.
///
/// @param value - a number below 128
#[allow(clippy::arithmetic_side_effects)]
const fn bit_reverse_7(value: usize) -> usize {
    let mut out = 0usize;
    let mut bit = 0usize;
    while bit < 7 {
        out = (out << 1) | ((value >> bit) & 1);
        bit += 1;
    }
    out
}

/// Builds the table of `17^BitRev7(i)` (or `17^(2 BitRev7(i) + 1)` when `odd`)
/// mod `q`, which FIPS 203 Appendix A lists.
///
/// Evaluated by the compiler only.
///
/// @param odd - true for the base case multiplication's gammas
#[allow(clippy::arithmetic_side_effects, clippy::indexing_slicing)]
const fn power_table(odd: bool) -> [u16; 128] {
    let mut out = [0u16; 128];
    let mut index = 0usize;
    while index < 128 {
        let reversed = bit_reverse_7(index);
        let exponent = if odd { 2 * reversed + 1 } else { reversed };
        let mut value: u32 = 1;
        let mut step = 0usize;
        while step < exponent {
            value = value * 17 % Q;
            step += 1;
        }
        out[index] = value as u16;
        index += 1;
    }
    out
}

/// The NTT's twiddle factors, `17^BitRev7(i) mod q`.
const ZETAS: [u16; 128] = power_table(false);

/// The base case multiplication's factors, `17^(2 BitRev7(i) + 1) mod q`.
const GAMMAS: [u16; 128] = power_table(true);

/// Subtracts `q` once when `value >= q`, without a branch.
///
/// @param value - a number below `2q`
fn reduce_once(value: u32) -> u16 {
    let less = value.wrapping_sub(Q);
    let mask = 0u32.wrapping_sub(less >> 31);
    less.wrapping_add(Q & mask) as u16
}

/// Reduces a number below `2^26` mod `q` by Barrett's method.
///
/// @param value - the number
fn barrett(value: u32) -> u16 {
    let quotient = (u64::from(value).wrapping_mul(BARRETT) >> 32) as u32;
    reduce_once(value.wrapping_sub(quotient.wrapping_mul(Q)))
}

/// `a + b mod q`.
///
/// @param a - a coefficient
/// @param b - a coefficient
fn add(a: u16, b: u16) -> u16 {
    reduce_once(u32::from(a).wrapping_add(u32::from(b)))
}

/// `a - b mod q`.
///
/// @param a - a coefficient
/// @param b - a coefficient
fn sub(a: u16, b: u16) -> u16 {
    reduce_once(u32::from(a).wrapping_add(Q).wrapping_sub(u32::from(b)))
}

/// `a * b mod q`.
///
/// @param a - a coefficient
/// @param b - a coefficient
fn mul(a: u16, b: u16) -> u16 {
    barrett(u32::from(a).wrapping_mul(u32::from(b)))
}

/// The number theoretic transform, FIPS 203 Algorithm 9, in place.
///
/// @param f - the polynomial
fn ntt(f: &mut Poly) {
    let mut zetas = ZETAS.iter().skip(1);
    for len in [128usize, 64, 32, 16, 8, 4, 2] {
        for chunk in f.chunks_exact_mut(len.wrapping_mul(2)) {
            let zeta = zetas.next().copied().unwrap_or(0);
            let (low, high) = chunk.split_at_mut(len);
            for (a, b) in low.iter_mut().zip(high.iter_mut()) {
                let t = mul(zeta, *b);
                *b = sub(*a, t);
                *a = add(*a, t);
            }
        }
    }
}

/// The inverse transform, FIPS 203 Algorithm 10, in place.
///
/// @param f - the polynomial in the NTT domain
fn inverse_ntt(f: &mut Poly) {
    let mut zetas = ZETAS.iter().rev();
    for len in [2usize, 4, 8, 16, 32, 64, 128] {
        for chunk in f.chunks_exact_mut(len.wrapping_mul(2)) {
            let zeta = zetas.next().copied().unwrap_or(0);
            let (low, high) = chunk.split_at_mut(len);
            for (a, b) in low.iter_mut().zip(high.iter_mut()) {
                let t = *a;
                *a = add(t, *b);
                *b = mul(zeta, sub(*b, t));
            }
        }
    }
    for coefficient in f.iter_mut() {
        *coefficient = mul(*coefficient, INVERSE_128);
    }
}

/// Multiplies two polynomials in the NTT domain, FIPS 203 Algorithms 11 and 12.
///
/// @param f - a polynomial in the NTT domain
/// @param g - a polynomial in the NTT domain
fn multiply_ntts(f: &Poly, g: &Poly) -> Poly {
    let mut h = [0u16; N];
    let pairs = h
        .chunks_exact_mut(2)
        .zip(f.chunks_exact(2))
        .zip(g.chunks_exact(2))
        .zip(GAMMAS.iter());
    for (((out, a), b), gamma) in pairs {
        if let ([c0, c1], [a0, a1], [b0, b1]) = (out, a, b) {
            *c0 = add(mul(*a0, *b0), mul(mul(*a1, *b1), *gamma));
            *c1 = add(mul(*a0, *b1), mul(*a1, *b0));
        }
    }
    h
}

/// Adds `g` into `f`, coefficient by coefficient.
///
/// @param f - the polynomial added to
/// @param g - the polynomial added
fn add_into(f: &mut Poly, g: &Poly) {
    for (a, b) in f.iter_mut().zip(g.iter()) {
        *a = add(*a, *b);
    }
}

/// The sum over `i` of `left[i] * right[i]` in the NTT domain.
///
/// @param left - a vector in the NTT domain
/// @param right - a vector in the NTT domain
fn inner_product(left: &Vector, right: &Vector) -> Poly {
    let mut sum = [0u16; N];
    for (a, b) in left.iter().zip(right.iter()) {
        add_into(&mut sum, &multiply_ntts(a, b));
    }
    sum
}

/// Packs 256 coefficients of `bits` bits each, FIPS 203 Algorithm 5.
///
/// @param poly - the coefficients, each below `2^bits`
/// @param bits - the width, 1 to 12
/// @param out - where the bytes are appended
fn byte_encode(poly: &Poly, bits: u32, out: &mut Vec<u8>) {
    let mut held: u32 = 0;
    let mut count: u32 = 0;
    for coefficient in poly {
        held |= u32::from(*coefficient).wrapping_shl(count);
        count = count.wrapping_add(bits);
        while count >= 8 {
            out.push(held as u8);
            held >>= 8;
            count = count.wrapping_sub(8);
        }
    }
}

/// Unpacks 256 coefficients of `bits` bits each, FIPS 203 Algorithm 6. Twelve
/// bit values are reduced mod `q`, as the standard says.
///
/// @param bytes - `32 * bits` bytes
/// @param bits - the width, 1 to 12
fn byte_decode(bytes: &[u8], bits: u32) -> Poly {
    let mut poly = [0u16; N];
    let mask = 1u32.wrapping_shl(bits).wrapping_sub(1);
    let mut slots = poly.iter_mut();
    let mut held: u32 = 0;
    let mut count: u32 = 0;
    for byte in bytes {
        held |= u32::from(*byte).wrapping_shl(count);
        count = count.wrapping_add(8);
        while count >= bits {
            if let Some(slot) = slots.next() {
                let value = held & mask;
                *slot = match bits {
                    12 => reduce_once(value),
                    _ => value as u16,
                };
            }
            held = held.wrapping_shr(bits);
            count = count.wrapping_sub(bits);
        }
    }
    poly
}

/// `round(2^bits / q * x) mod 2^bits`, without dividing by `q`.
///
/// @param x - a coefficient
/// @param bits - the width
fn compress(x: u16, bits: u32) -> u16 {
    let scaled = u32::from(x).wrapping_shl(bits).wrapping_add(HALF_Q);
    let quotient = (u64::from(scaled).wrapping_mul(BARRETT) >> 32) as u32;
    let rest = scaled.wrapping_sub(quotient.wrapping_mul(Q));
    let over = (rest.wrapping_sub(Q) >> 31) ^ 1;
    let mask = 1u32.wrapping_shl(bits).wrapping_sub(1);
    (quotient.wrapping_add(over) & mask) as u16
}

/// `round(q / 2^bits * y)`.
///
/// @param y - a compressed value
/// @param bits - the width
fn decompress(y: u16, bits: u32) -> u16 {
    let scaled = u32::from(y)
        .wrapping_mul(Q)
        .wrapping_add(1u32.wrapping_shl(bits.wrapping_sub(1)));
    scaled.wrapping_shr(bits) as u16
}

/// Compresses and packs one polynomial.
///
/// @param poly - the polynomial
/// @param bits - the width
/// @param out - where the bytes are appended
fn compress_encode(poly: &Poly, bits: u32, out: &mut Vec<u8>) {
    let mut squeezed = [0u16; N];
    for (slot, coefficient) in squeezed.iter_mut().zip(poly.iter()) {
        *slot = compress(*coefficient, bits);
    }
    byte_encode(&squeezed, bits, out);
}

/// Unpacks and decompresses one polynomial.
///
/// @param bytes - the packed bytes
/// @param bits - the width
fn decode_decompress(bytes: &[u8], bits: u32) -> Poly {
    let mut poly = byte_decode(bytes, bits);
    for coefficient in poly.iter_mut() {
        *coefficient = decompress(*coefficient, bits);
    }
    poly
}

/// Samples a polynomial in the NTT domain from SHAKE128, FIPS 203 Algorithm 7.
///
/// The branches here are on the public seed's output, which is allowed.
///
/// @param rho - the public seed
/// @param j - the column index byte
/// @param i - the row index byte
fn sample_ntt(rho: &[u8; 32], j: u8, i: u8) -> Poly {
    let mut xof = Shake::shake128();
    xof.update(rho);
    xof.update(&[j, i]);
    let mut poly = [0u16; N];
    let mut filled = 0usize;
    let mut block = [0u8; 168];
    while filled < N {
        xof.squeeze(&mut block);
        for triple in block.chunks_exact(3) {
            let [c0, c1, c2] = [triple.first(), triple.get(1), triple.get(2)]
                .map(|byte| u16::from(byte.copied().unwrap_or(0)));
            let d1 = c0 | ((c1 & 0x0f) << 8);
            let d2 = (c1 >> 4) | (c2 << 4);
            for candidate in [d1, d2] {
                if u32::from(candidate) < Q && filled < N {
                    if let Some(slot) = poly.get_mut(filled) {
                        *slot = candidate;
                    }
                    filled = filled.wrapping_add(1);
                }
            }
        }
    }
    poly
}

/// Samples a polynomial from the centered binomial distribution with
/// `eta = 2`, FIPS 203 Algorithm 8.
///
/// @param bytes - 128 bytes from the PRF
fn sample_cbd2(bytes: &[u8]) -> Poly {
    let mut poly = [0u16; N];
    for (pair, byte) in poly.chunks_exact_mut(2).zip(bytes.iter()) {
        for (slot, nibble) in pair.iter_mut().zip([byte & 0x0f, byte >> 4]) {
            let plus = (nibble & 1).wrapping_add((nibble >> 1) & 1);
            let minus = ((nibble >> 2) & 1).wrapping_add((nibble >> 3) & 1);
            *slot = sub(u16::from(plus), u16::from(minus));
        }
    }
    poly
}

/// `PRF_2(seed, counter)`: 128 bytes of SHAKE256, sampled into a polynomial.
///
/// @param seed - the 32 byte seed
/// @param counter - the domain separating counter `N`
fn sample_noise(seed: &[u8; 32], counter: u8) -> Poly {
    let mut prf = Shake::shake256();
    prf.update(seed);
    prf.update(&[counter]);
    let mut bytes = [0u8; 128];
    prf.squeeze(&mut bytes);
    let poly = sample_cbd2(&bytes);
    bytes.fill(0);
    poly
}

/// Samples `K` noise polynomials with counters `start` to `start + K - 1`.
///
/// @param seed - the 32 byte seed
/// @param start - the first counter
fn sample_noise_vector(seed: &[u8; 32], start: u8) -> Vector {
    let mut vector = [[0u16; N]; K];
    for (offset, poly) in (0u8..).zip(vector.iter_mut()) {
        *poly = sample_noise(seed, start.wrapping_add(offset));
    }
    vector
}

/// Expands the public matrix `A` from its seed: `A[i][j] = SampleNTT(rho || j || i)`.
///
/// @param rho - the public seed
fn expand_matrix(rho: &[u8; 32]) -> Matrix {
    let mut matrix = [[[0u16; N]; K]; K];
    for (i, row) in (0u8..).zip(matrix.iter_mut()) {
        for (j, entry) in (0u8..).zip(row.iter_mut()) {
            *entry = sample_ntt(rho, j, i);
        }
    }
    matrix
}

/// Applies the NTT to every polynomial of a vector.
///
/// @param vector - the vector, transformed in place
fn ntt_vector(vector: &mut Vector) {
    for poly in vector.iter_mut() {
        ntt(poly);
    }
}

/// Encodes a vector at 12 bits a coefficient.
///
/// @param vector - the vector
/// @param out - where the bytes are appended
fn encode_vector(vector: &Vector, out: &mut Vec<u8>) {
    for poly in vector {
        byte_encode(poly, 12, out);
    }
}

/// Decodes a vector at 12 bits a coefficient.
///
/// @param bytes - 1,536 bytes
fn decode_vector(bytes: &[u8]) -> Vector {
    let mut vector = [[0u16; N]; K];
    for (poly, chunk) in vector.iter_mut().zip(bytes.chunks_exact(POLY_BYTES)) {
        *poly = byte_decode(chunk, 12);
    }
    vector
}

/// Copies a slice into a fixed size array, leaving zeros where it is short.
///
/// @param bytes - the source
fn to_array<const M: usize>(bytes: &[u8]) -> [u8; M] {
    let mut out = [0u8; M];
    for (slot, byte) in out.iter_mut().zip(bytes.iter()) {
        *slot = *byte;
    }
    out
}

/// K-PKE.KeyGen, FIPS 203 Algorithm 13: the public key and the encoded `s`.
///
/// @param d - the 32 byte seed
fn pke_key_gen(d: &[u8; 32]) -> (Vec<u8>, Vec<u8>) {
    let mut input = d.to_vec();
    input.push(K as u8);
    let (rho, mut sigma) = sha3_512_halves(&input);
    input.fill(0);
    let matrix = expand_matrix(&rho);
    let mut s = sample_noise_vector(&sigma, 0);
    let mut e = sample_noise_vector(&sigma, K as u8);
    sigma.fill(0);
    ntt_vector(&mut s);
    ntt_vector(&mut e);
    let mut t = [[0u16; N]; K];
    for ((slot, row), noise) in t.iter_mut().zip(matrix.iter()).zip(e.iter()) {
        *slot = inner_product(row, &s);
        add_into(slot, noise);
    }
    let mut public = Vec::with_capacity(PUBLIC_KEY_BYTES);
    encode_vector(&t, &mut public);
    public.extend_from_slice(&rho);
    let mut private = Vec::with_capacity(PKE_PRIVATE_BYTES);
    encode_vector(&s, &mut private);
    s = [[0u16; N]; K];
    std::hint::black_box(&s);
    (public, private)
}

/// K-PKE.Encrypt, FIPS 203 Algorithm 14.
///
/// @param public - the public key
/// @param message - the 32 byte message
/// @param randomness - the 32 byte seed `r`
fn pke_encrypt(public: &[u8], message: &[u8; 32], randomness: &[u8; 32]) -> Vec<u8> {
    let t = decode_vector(public.get(..VECTOR_BYTES).unwrap_or(&[]));
    let rho: [u8; 32] = to_array(public.get(VECTOR_BYTES..).unwrap_or(&[]));
    let matrix = expand_matrix(&rho);
    let mut y = sample_noise_vector(randomness, 0);
    let e1 = sample_noise_vector(randomness, K as u8);
    let e2 = sample_noise(randomness, (2 * K) as u8);
    ntt_vector(&mut y);
    let mut u = [[0u16; N]; K];
    for (row, y_poly) in matrix.iter().zip(y.iter()) {
        for (sum, entry) in u.iter_mut().zip(row.iter()) {
            add_into(sum, &multiply_ntts(entry, y_poly));
        }
    }
    for (poly, noise) in u.iter_mut().zip(e1.iter()) {
        inverse_ntt(poly);
        add_into(poly, noise);
    }
    let mu = decode_decompress(message, 1);
    let mut v = inner_product(&t, &y);
    inverse_ntt(&mut v);
    add_into(&mut v, &e2);
    add_into(&mut v, &mu);
    let mut ciphertext = Vec::with_capacity(CIPHERTEXT_BYTES);
    for poly in &u {
        compress_encode(poly, DU, &mut ciphertext);
    }
    compress_encode(&v, DV, &mut ciphertext);
    ciphertext
}

/// K-PKE.Decrypt, FIPS 203 Algorithm 15.
///
/// @param private - the encoded `s`
/// @param ciphertext - the ciphertext
fn pke_decrypt(private: &[u8], ciphertext: &[u8]) -> [u8; 32] {
    let c1 = ciphertext.get(..C1_BYTES).unwrap_or(&[]);
    let c2 = ciphertext.get(C1_BYTES..).unwrap_or(&[]);
    let mut u = [[0u16; N]; K];
    for (poly, chunk) in u.iter_mut().zip(c1.chunks_exact(U_POLY_BYTES)) {
        *poly = decode_decompress(chunk, DU);
        ntt(poly);
    }
    let v = decode_decompress(c2, DV);
    let s = decode_vector(private);
    let mut w = inner_product(&s, &u);
    inverse_ntt(&mut w);
    let mut message_poly = [0u16; N];
    for ((slot, a), b) in message_poly.iter_mut().zip(v.iter()).zip(w.iter()) {
        *slot = compress(sub(*a, *b), 1);
    }
    let mut message = Vec::with_capacity(32);
    byte_encode(&message_poly, 1, &mut message);
    to_array(&message)
}

/// Reports whether a public key passes FIPS 203's modulus check: decoding and
/// re-encoding `t` gives the same bytes, so every coefficient is below `q`.
///
/// @param public - the public key bytes
pub fn public_key_is_valid(public: &[u8]) -> bool {
    if public.len() != PUBLIC_KEY_BYTES {
        return false;
    }
    let encoded = public.get(..VECTOR_BYTES).unwrap_or(&[]);
    let mut again = Vec::with_capacity(VECTOR_BYTES);
    encode_vector(&decode_vector(encoded), &mut again);
    again == encoded
}

/// Reports whether an expanded private key passes FIPS 203's hash check: the
/// stored `H(ek)` is the hash of the stored public key.
///
/// @param private - the expanded private key bytes
pub fn private_key_is_valid(private: &[u8]) -> bool {
    if private.len() != PRIVATE_KEY_BYTES {
        return false;
    }
    let public = private
        .get(PKE_PRIVATE_BYTES..PKE_PRIVATE_BYTES.saturating_add(PUBLIC_KEY_BYTES))
        .unwrap_or(&[]);
    let stored = private
        .get(
            PKE_PRIVATE_BYTES.saturating_add(PUBLIC_KEY_BYTES)
                ..PRIVATE_KEY_BYTES.saturating_sub(32),
        )
        .unwrap_or(&[]);
    sha3_256(public) == stored
}

/// An expanded ML-KEM-1024 private key, overwritten with zeros when dropped.
///
/// Best effort in the way `SecretKey` is: copies the compiler made are out of
/// reach.
pub struct PrivateKey(Box<[u8; PRIVATE_KEY_BYTES]>);

impl PrivateKey {
    /// Returns the expanded key bytes, `dk` in FIPS 203.
    pub fn bytes(&self) -> &[u8; PRIVATE_KEY_BYTES] {
        &self.0
    }

    /// Returns the public key this private key holds.
    pub fn public_key(&self) -> [u8; PUBLIC_KEY_BYTES] {
        to_array(
            self.0
                .get(PKE_PRIVATE_BYTES..PKE_PRIVATE_BYTES.saturating_add(PUBLIC_KEY_BYTES))
                .unwrap_or(&[]),
        )
    }

    /// Wraps expanded key bytes after FIPS 203's hash check, or `None` when
    /// the check fails.
    ///
    /// @param bytes - the expanded key, 3,168 bytes
    pub fn from_bytes(bytes: &[u8]) -> Option<PrivateKey> {
        match private_key_is_valid(bytes) {
            true => Some(PrivateKey(Box::new(to_array(bytes)))),
            false => None,
        }
    }
}

impl Drop for PrivateKey {
    /// Overwrites the key with zeros.
    fn drop(&mut self) {
        self.0.fill(0);
        std::hint::black_box(&self.0);
    }
}

impl std::fmt::Debug for PrivateKey {
    /// Prints that there is a key and nothing about it.
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("PrivateKey(ML-KEM-1024, ..)")
    }
}

/// ML-KEM.KeyGen_internal, FIPS 203 Algorithm 16: the key pair a seed makes.
///
/// The same seed always makes the same pair, which is why the seed is the
/// form a private key is stored in.
///
/// @param d - the first 32 bytes of the seed
/// @param z - the last 32 bytes, the implicit rejection secret
pub fn key_pair_from_seed(d: &[u8; 32], z: &[u8; 32]) -> ([u8; PUBLIC_KEY_BYTES], PrivateKey) {
    let (public, mut pke_private) = pke_key_gen(d);
    let mut expanded = Box::new([0u8; PRIVATE_KEY_BYTES]);
    let hash = sha3_256(&public);
    let pieces = pke_private
        .iter()
        .chain(public.iter())
        .chain(hash.iter())
        .chain(z.iter());
    for (slot, byte) in expanded.iter_mut().zip(pieces) {
        *slot = *byte;
    }
    pke_private.fill(0);
    (to_array(&public), PrivateKey(expanded))
}

/// ML-KEM.Encaps_internal, FIPS 203 Algorithm 17: the shared secret and the
/// ciphertext that carries it, or `None` when the public key fails its
/// modulus check.
///
/// @param public - the public key
/// @param message - 32 random bytes, `m` in FIPS 203
pub fn encapsulate(
    public: &[u8],
    message: &[u8; 32],
) -> Option<([u8; CIPHERTEXT_BYTES], [u8; SHARED_SECRET_BYTES])> {
    if !public_key_is_valid(public) {
        return None;
    }
    let mut input = message.to_vec();
    input.extend_from_slice(&sha3_256(public));
    let (shared, mut randomness) = sha3_512_halves(&input);
    input.fill(0);
    let ciphertext = pke_encrypt(public, message, &randomness);
    randomness.fill(0);
    Some((to_array(&ciphertext), shared))
}

/// ML-KEM.Decaps_internal, FIPS 203 Algorithm 18: the shared secret a
/// ciphertext carries.
///
/// A ciphertext that was changed decapsulates to a pseudorandom secret made
/// from `z` instead of failing, which is FIPS 203's implicit rejection. The
/// choice between the two is made without a branch.
///
/// @param private - the expanded private key
/// @param ciphertext - the ciphertext, 1,568 bytes
pub fn decapsulate(private: &PrivateKey, ciphertext: &[u8]) -> [u8; SHARED_SECRET_BYTES] {
    let dk = private.bytes();
    let pke_private = dk.get(..PKE_PRIVATE_BYTES).unwrap_or(&[]);
    let public = dk
        .get(PKE_PRIVATE_BYTES..PKE_PRIVATE_BYTES.saturating_add(PUBLIC_KEY_BYTES))
        .unwrap_or(&[]);
    let hash_at = PKE_PRIVATE_BYTES.saturating_add(PUBLIC_KEY_BYTES);
    let hash = dk.get(hash_at..hash_at.saturating_add(32)).unwrap_or(&[]);
    let z = dk.get(hash_at.saturating_add(32)..).unwrap_or(&[]);
    let mut message = pke_decrypt(pke_private, ciphertext);
    let mut input = message.to_vec();
    input.extend_from_slice(hash);
    let (mut shared, mut randomness) = sha3_512_halves(&input);
    input.fill(0);
    let mut rejection = Shake::shake256();
    rejection.update(z);
    rejection.update(ciphertext);
    let mut rejected = [0u8; SHARED_SECRET_BYTES];
    rejection.squeeze(&mut rejected);
    let again = pke_encrypt(public, &message, &randomness);
    message.fill(0);
    randomness.fill(0);
    let mut difference = u8::from(again.len() != ciphertext.len());
    for (a, b) in again.iter().zip(ciphertext.iter()) {
        difference |= a ^ b;
    }
    // 0xff when the ciphertexts differ, 0x00 when they match.
    let differs = 0u8.wrapping_sub((u16::from(difference).wrapping_add(0xff) >> 8) as u8);
    for (slot, other) in shared.iter_mut().zip(rejected.iter()) {
        *slot ^= differs & (*slot ^ *other);
    }
    rejected.fill(0);
    shared
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypt::hex_bytes;

    /// The ML-KEM-1024 cases of NIST's ACVP vectors for FIPS 203, from
    /// `usnistgov/ACVP-Server`, `gen-val/json-files/ML-KEM-keyGen-FIPS203` and
    /// `ML-KEM-encapDecap-FIPS203`. Long outputs are kept as their SHA3-256 to
    /// keep the file small; inputs are kept whole.
    const VECTORS: &str = include_str!("vectors/ml_kem_1024.txt");

    /// Renders bytes as uppercase hex, the case the vectors use.
    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|byte| format!("{byte:02X}")).collect()
    }

    /// Returns the lines of one kind, split into fields.
    fn cases(kind: &str) -> Vec<Vec<&'static str>> {
        VECTORS
            .lines()
            .filter(|line| line.starts_with(kind))
            .map(|line| line.split_whitespace().skip(1).collect())
            .collect()
    }

    /// The zeta table matches the first values FIPS 203 Appendix A lists.
    #[test]
    fn the_tables_match_the_standard() {
        assert_eq!(&ZETAS[..8], &[1, 1729, 2580, 3289, 2642, 630, 1897, 848]);
        assert_eq!(&GAMMAS[..4], &[17, 3312, 2761, 568]);
    }

    /// Every key pair NIST lists comes out of its seed.
    #[test]
    fn key_generation_matches_acvp() {
        let all = cases("keygen");
        assert_eq!(all.len(), 25);
        for case in all {
            let (public, private) = key_pair_from_seed(
                &crate::crypt::from_hex(case[0]),
                &crate::crypt::from_hex(case[1]),
            );
            assert_eq!(hex(&sha3_256(&public)), case[2], "ek");
            assert_eq!(hex(&sha3_256(private.bytes())), case[3], "dk");
            assert!(public_key_is_valid(&public));
            assert!(private_key_is_valid(private.bytes()));
        }
    }

    /// Every encapsulation NIST lists gives its ciphertext and shared secret.
    #[test]
    fn encapsulation_matches_acvp() {
        let all = cases("encap");
        assert_eq!(all.len(), 25);
        for case in all {
            let public = hex_bytes(case[0]);
            let message: [u8; 32] = crate::crypt::from_hex(case[1]);
            let (ciphertext, shared) = encapsulate(&public, &message).expect("a valid key");
            assert_eq!(hex(&sha3_256(&ciphertext)), case[2], "c");
            assert_eq!(hex(&shared), case[3], "k");
        }
    }

    /// Every decapsulation NIST lists gives its shared secret, including the
    /// changed ciphertexts, which must give the implicit rejection secret.
    #[test]
    fn decapsulation_matches_acvp() {
        let all = cases("decap");
        assert_eq!(all.len(), 10);
        for case in all {
            let private = PrivateKey::from_bytes(&hex_bytes(case[0])).expect("a valid key");
            let shared = decapsulate(&private, &hex_bytes(case[1]));
            assert_eq!(hex(&shared), case[2]);
        }
    }

    /// The key checks accept and refuse what NIST says they should.
    #[test]
    fn key_checks_match_acvp() {
        let public_cases = cases("ekcheck");
        let private_cases = cases("dkcheck");
        assert_eq!(public_cases.len(), 10);
        assert_eq!(private_cases.len(), 10);
        for case in public_cases {
            assert_eq!(public_key_is_valid(&hex_bytes(case[0])), case[1] == "pass");
        }
        for case in private_cases {
            assert_eq!(private_key_is_valid(&hex_bytes(case[0])), case[1] == "pass");
        }
    }

    /// A round trip with a fresh pair gives the same secret on both sides, and
    /// a changed ciphertext gives a different one.
    #[test]
    fn a_round_trip_agrees_and_a_changed_ciphertext_does_not() {
        let (public, private) = key_pair_from_seed(&[7; 32], &[9; 32]);
        let (ciphertext, shared) = encapsulate(&public, &[3; 32]).expect("valid");
        assert_eq!(decapsulate(&private, &ciphertext), shared);
        let mut changed = ciphertext;
        changed[100] ^= 1;
        assert_ne!(decapsulate(&private, &changed), shared);
        assert_eq!(private.public_key(), public);
    }

    /// Compression and decompression agree with the rounding FIPS 203 defines,
    /// computed here with plain division, for every coefficient and width used.
    #[test]
    fn compression_matches_exact_rounding() {
        for bits in [1u32, 5, 11] {
            for x in 0..Q {
                let exact = ((x << bits) + Q / 2) / Q % (1 << bits);
                assert_eq!(
                    u32::from(compress(x as u16, bits)),
                    exact,
                    "x {x} bits {bits}"
                );
            }
            for y in 0..(1u32 << bits) {
                let exact = (y * Q + (1 << (bits - 1))) >> bits;
                assert_eq!(u32::from(decompress(y as u16, bits)), exact);
            }
        }
    }
}
