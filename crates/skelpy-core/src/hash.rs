//! SHA-256 (FIPS 180-4), which a package's hash, the address of a file a view imports, and the hash of a message's
//! arguments are made with: the `sha2` crate's, which uses the processor's instructions for it where it has them, and is held
//! here to the standard's examples and to what the TypeScript build's hash gives.

use sha2::Digest as _;

/// A hash being made, given its bytes in parts.
#[derive(Clone, Debug, Default)]
pub struct Sha256(sha2::Sha256);

impl Sha256 {
    /// A hash of nothing yet.
    #[must_use]
    pub fn new() -> Sha256 {
        Sha256::default()
    }

    /// More bytes.
    pub fn update(&mut self, bytes: impl AsRef<[u8]>) {
        self.0.update(bytes.as_ref());
    }

    /// The hash of every byte given.
    #[must_use]
    pub fn finish(self) -> [u8; 32] {
        self.0.finalize().into()
    }

    /// The hash of every byte given, as 64 hex digits in lower case.
    #[must_use]
    pub fn hex(self) -> String {
        crate::value::hex(&self.finish())
    }
}

/// The SHA-256 of bytes, as 64 hex digits in lower case.
#[must_use]
pub fn sha256_hex(bytes: impl AsRef<[u8]>) -> String {
    let mut hash = Sha256::new();
    hash.update(bytes);
    hash.hex()
}

#[cfg(test)]
mod tests {
    use super::{Sha256, sha256_hex};

    #[test]
    fn the_hashes_are_those_of_the_standard() {
        assert_eq!(sha256_hex(""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_hex("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        assert_eq!(
            sha256_hex("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "248d6a61d20638b8e5c026930c3e6039a33ce45964ff2167f6ecedd419db06c1"
        );
        assert_eq!(
            sha256_hex("a".repeat(1_000_000)),
            "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
        );
    }

    #[test]
    fn bytes_given_in_parts_hash_as_bytes_given_whole() {
        let mut hash = Sha256::new();
        for part in ["skelpy package 2", "\0", "é😀"] {
            hash.update(part);
        }
        // What the TypeScript build's hash gives of the same bytes.
        assert_eq!(hash.hex(), "c35cd7db7b72f758f904ce0ab65f977b4e02eb42181f18d8aa5aab43297e429b");
    }
}
