//! The signatures a program checks, `key.verify(message, signature, "ed25519")`: each by the name of its algorithm, which
//! the program writes, so that what a message says of itself never chooses how it is checked. The check itself is the
//! server's (`skelpy_runtime::signature`).

/// How a message is signed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    /// `Ed25519` (RFC 8032).
    Ed25519,
    /// `ECDSA` over the curve P-256, of the SHA-256 of the message.
    EcdsaP256Sha256,
    /// `ECDSA` over the curve P-384, of the SHA-384 of the message.
    EcdsaP384Sha384,
    /// RSA with the padding of PKCS #1 v1.5, of the SHA-256 of the message.
    RsaPkcs1Sha256,
    /// RSA with the padding PSS, of the SHA-256 of the message.
    RsaPssSha256,
    /// The code of the message under a key that both sides have, by SHA-256.
    HmacSha256,
    /// The same by SHA-512.
    HmacSha512,
}

/// The algorithms, as a program names them: first those of a key that anyone may know.
pub const ALGORITHMS: [(&str, Algorithm); 7] = [
    ("ed25519", Algorithm::Ed25519),
    ("ecdsa_p256_sha256", Algorithm::EcdsaP256Sha256),
    ("ecdsa_p384_sha384", Algorithm::EcdsaP384Sha384),
    ("rsa_pkcs1_sha256", Algorithm::RsaPkcs1Sha256),
    ("rsa_pss_sha256", Algorithm::RsaPssSha256),
    ("hmac_sha256", Algorithm::HmacSha256),
    ("hmac_sha512", Algorithm::HmacSha512),
];

/// The algorithm, as a program names it, that a token names so (RFC 7518).
#[must_use]
pub fn in_a_token(name: &str) -> Option<&'static str> {
    Some(match name.to_ascii_uppercase().as_str() {
        "EDDSA" => "ed25519",
        "ES256" => "ecdsa_p256_sha256",
        "ES384" => "ecdsa_p384_sha384",
        "RS256" => "rsa_pkcs1_sha256",
        "PS256" => "rsa_pss_sha256",
        "HS256" => "hmac_sha256",
        "HS512" => "hmac_sha512",
        _ => return None,
    })
}

impl Algorithm {
    /// The algorithm a program names.
    #[must_use]
    pub fn of(name: &str) -> Option<Algorithm> {
        ALGORITHMS.iter().find(|(named, _)| *named == name).map(|(_, algorithm)| *algorithm)
    }

    /// Whether who checks has the key that signs, so that the key is a secret.
    #[must_use]
    pub fn is_shared(self) -> bool {
        matches!(self, Algorithm::HmacSha256 | Algorithm::HmacSha512)
    }

    /// How many steps a check takes with a key of so many bytes, besides those of hashing the message: a step is about a
    /// tenth of a microsecond, and the arithmetic of a key of RSA grows with its square.
    #[must_use]
    pub fn steps(self, key: usize) -> u64 {
        match self {
            Algorithm::Ed25519 => 500,
            Algorithm::EcdsaP256Sha256 => 600,
            Algorithm::EcdsaP384Sha384 => 5_200,
            // None longer than 8192 bits is a key, which is told before anything is worked out.
            Algorithm::RsaPkcs1Sha256 | Algorithm::RsaPssSha256 => 50 + (key.min(1_100) as u64).pow(2) / 350,
            Algorithm::HmacSha256 | Algorithm::HmacSha512 => 10 + key as u64 / 16,
        }
    }
}
