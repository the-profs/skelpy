//! Whether a signature is one of a message by a key (docs/design/library.md, "Hashes and signatures"), as `ring` checks it, and a
//! code under a key that both sides have, as `skelpy_core::hash` makes it.

use ring::signature::{self as by, UnparsedPublicKey, VerificationAlgorithm};
use skelpy_core::hash::{Hash, same};
use skelpy_core::signature::Algorithm;

/// Whether this is the signature of the message by the key. A key that is none of the algorithm signs nothing: a public
/// key is read as X.509 writes one, a `SubjectPublicKeyInfo`, which is what is between the lines of a file `PUBLIC KEY`,
/// or by itself, the 32 bytes of Ed25519, the point of a curve, or the `RSAPublicKey` of PKCS #1.
#[must_use]
pub fn is_signed(algorithm: Algorithm, key: &[u8], message: &[u8], signature: &[u8]) -> bool {
    let public = |named: &[u8], ways: &[&'static dyn VerificationAlgorithm]| {
        let key = in_x509(key, named).unwrap_or(key);
        ways.iter().any(|way| UnparsedPublicKey::new(*way, key).verify(message, signature).is_ok())
    };
    match algorithm {
        Algorithm::Ed25519 => public(ED25519, &[&by::ED25519]),
        // The two numbers of a signature are one after the other, as a token has them, or as ASN.1 writes them, as a
        // certificate has them.
        Algorithm::EcdsaP256Sha256 => public(P256, &[&by::ECDSA_P256_SHA256_FIXED, &by::ECDSA_P256_SHA256_ASN1]),
        Algorithm::EcdsaP384Sha384 => public(P384, &[&by::ECDSA_P384_SHA384_FIXED, &by::ECDSA_P384_SHA384_ASN1]),
        Algorithm::RsaPkcs1Sha256 => public(RSA, &[&by::RSA_PKCS1_2048_8192_SHA256]),
        Algorithm::RsaPssSha256 => public(RSA, &[&by::RSA_PSS_2048_8192_SHA256]),
        Algorithm::HmacSha256 => same(&Hash::Sha256.keyed(key, message), signature),
        Algorithm::HmacSha512 => same(&Hash::Sha512.keyed(key, message), signature),
    }
}

// What a key of each algorithm is named in X.509, the bytes of its `AlgorithmIdentifier`.
const ED25519: &[u8] = &[0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70];
const P256: &[u8] = &[
    0x30, 0x13, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03,
    0x01, 0x07,
];
const P384: &[u8] =
    &[0x30, 0x10, 0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x05, 0x2b, 0x81, 0x04, 0x00, 0x22];
const RSA: &[u8] = &[0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05, 0x00];

// The key in a `SubjectPublicKeyInfo` of this algorithm: a sequence of the algorithm and of the key's bits.
fn in_x509<'k>(whole: &'k [u8], named: &[u8]) -> Option<&'k [u8]> {
    let held = all_of(0x30, whole)?.strip_prefix(named)?;
    // The bits are whole bytes, so none of the last is left out.
    all_of(0x03, held)?.strip_prefix(&[0])
}

// What a value of ASN.1 holds, when it is of this kind and nothing follows it: its length is in one byte, or in as many as
// the first says.
fn all_of(kind: u8, bytes: &[u8]) -> Option<&[u8]> {
    let [first, length, rest @ ..] = bytes else { return None };
    let (length, held) = match length {
        0..=0x7f => (usize::from(*length), rest),
        0x81..=0x84 => {
            let (digits, held) = rest.split_at_checked(usize::from(length - 0x80))?;
            (digits.iter().fold(0, |sum, digit| sum << 8 | usize::from(*digit)), held)
        }
        _ => return None,
    };
    (*first == kind && held.len() == length).then_some(held)
}
