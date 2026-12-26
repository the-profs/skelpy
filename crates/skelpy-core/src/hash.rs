//! The hashes of the SHA-2 family (FIPS 180-4) and the codes made of them with a key (HMAC, RFC 2104). SHA-256 is what a
//! package's hash, the address of a file a view imports, and the hash of a message's arguments are made with; a program
//! asks both, `bytes.sha256()`. They are the `sha2` crate's, which uses the processor's instructions for them where it has
//! them, held here to the standards' examples.

use sha2::Digest;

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

/// A hash a program asks by its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hash {
    /// SHA-256, of 32 bytes.
    Sha256,
    /// SHA-512, of 64.
    Sha512,
}

impl Hash {
    /// The hash of bytes.
    #[must_use]
    pub fn of(self, bytes: &[u8]) -> Vec<u8> {
        self.of_all(&[bytes])
    }

    // The hash of bytes that come in parts, as if they were one after the other.
    fn of_all(self, parts: &[&[u8]]) -> Vec<u8> {
        fn made<H: Digest>(parts: &[&[u8]]) -> Vec<u8> {
            let mut hash = H::new();
            for part in parts {
                hash.update(part);
            }
            hash.finalize().to_vec()
        }
        match self {
            Hash::Sha256 => made::<sha2::Sha256>(parts),
            Hash::Sha512 => made::<sha2::Sha512>(parts),
        }
    }

    // How many bytes it takes in at a time.
    fn block(self) -> usize {
        match self {
            Hash::Sha256 => 64,
            Hash::Sha512 => 128,
        }
    }

    /// The code of a message under a key, which only one who has the key makes: the hash of the key and the message, hashed
    /// with the key again. A key longer than a block is its hash.
    #[must_use]
    pub fn keyed(self, key: &[u8], message: &[u8]) -> Vec<u8> {
        let mut block = if key.len() > self.block() { self.of(key) } else { key.to_vec() };
        block.resize(self.block(), 0);
        let with = |byte: u8| block.iter().map(|held| held ^ byte).collect::<Vec<u8>>();
        let inner = self.of_all(&[&with(0x36), message]);
        self.of_all(&[&with(0x5c), &inner])
    }
}

/// Whether two values are the same bytes, in a time that does not say where they differ.
#[must_use]
pub fn same(a: &[u8], b: &[u8]) -> bool {
    // Compared by their hashes, which take as long whatever the bytes are.
    let (a, b) = (Hash::Sha256.of(a), Hash::Sha256.of(b));
    a.iter().zip(&b).fold(0u8, |differ, (x, y)| differ | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::value::hex;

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
        assert_eq!(hex(&Hash::Sha256.of(b"abc")), sha256_hex("abc"));
        assert_eq!(
            hex(&Hash::Sha512.of(b"abc")),
            "ddaf35a193617abacc417349ae20413112e6fa4e89a97ea20a9eeee64b55d39a\
             2192992a274fc1a836ba3c23a3feebbd454d4423643ce80e2a9ac94fa54ca49f"
        );
    }

    #[test]
    fn the_codes_under_a_key_are_those_of_the_standard() {
        // RFC 4231, its cases 1, 2, and 6, whose key is longer than a block of SHA-256 and of SHA-512.
        let cases: [(&[u8], &[u8], &str, &str); 3] = [
            (
                &[0x0b; 20],
                b"Hi There",
                "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7",
                "87aa7cdea5ef619d4ff0b4241a1d6cb02379f4e2ce4ec2787ad0b30545e17cde\
                 daa833b7d6b8a702038b274eaea3f4e4be9d914eeb61f1702e696c203a126854",
            ),
            (
                b"Jefe",
                b"what do ya want for nothing?",
                "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843",
                "164b7a7bfcf819e2e395fbe73b56e0a387bd64222e831fd610270cd7ea250554\
                 9758bf75c05a994a6d034f65f8f0e6fdcaeab1a34d4a6b4b636e070a38bce737",
            ),
            (
                &[0xaa; 131],
                b"Test Using Larger Than Block-Size Key - Hash Key First",
                "60e431591ee0b67f0d8a26aacbf5b77f8e0bc6213728c5140546040f0ee37f54",
                "80b24263c7c1a3ebb71493c1dd7be8b49b46d1f41b4aeec1121b013783f8f352\
                 6b56d037e05f2598bd0fd2215d6a1e5295e64f73f63f0aec8b915a985d786598",
            ),
        ];
        for (key, message, by_256, by_512) in cases {
            assert_eq!(hex(&Hash::Sha256.keyed(key, message)), by_256);
            assert_eq!(hex(&Hash::Sha512.keyed(key, message)), by_512);
        }
    }

    #[test]
    fn the_same_bytes_are_the_same_and_no_others() {
        assert!(same(b"abc", b"abc") && same(b"", b""));
        for other in [&b"abd"[..], b"ab", b"abcd", b""] {
            assert!(!same(b"abc", other));
        }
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
