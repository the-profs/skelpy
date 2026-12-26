//! The signatures a program asks after (docs/design/library.md, "Hashes and signatures"), held to those that the standards
//! print: each is one of its message by its key, in each form a key and a signature come in, and nothing near it is.

use skelpy_core::signature::{ALGORITHMS, Algorithm};
use skelpy_core::value::unhex;
use skelpy_runtime::signature::is_signed;

// The key and the signature of each way, in hex, and the message: what the standards print, and of PSS, whose signatures are
// made with chance, one that OpenSSL made.
const SIGNED: [(Algorithm, &str, &str, &[u8]); 5] = [
    // RFC 8032, 7.1, its test 3.
    (
        Algorithm::Ed25519,
        "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
        "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac18ff9b538d16f290ae67f760984dc659\
         4a7c15e9716ed28dc027beceea1ec40a",
        &[0xaf, 0x82],
    ),
    // RFC 6979, A.2.5.
    (
        Algorithm::EcdsaP256Sha256,
        "0460fed4ba255a9d31c961eb74c6356d68c049b8923b61fa6ce669622e60f29fb67903fe1008b8bc99a41ae9e95628bc\
         64f2f1b20c2d7e9f5177a3c294d4462299",
        "efd48b2aacb6a8fd1140dd9cd45e81d69d2c877b56aaf991c34d0ea84eaf3716f7cb1c942d657c41d436c7a1b6e29f65\
         f3e900dbb9aff4064dc4ab2f843acda8",
        b"sample",
    ),
    // RFC 6979, A.2.6.
    (
        Algorithm::EcdsaP384Sha384,
        "04ec3a4e415b4e19a4568618029f427fa5da9a8bc4ae92e02e06aae5286b300c64def8f0ea9055866064a254515480bc\
         138015d9b72d7d57244ea8ef9ac0c621896708a59367f9dfb9f54ca84b3f1c9db1288b231c3ae0d4fe7344fd25332647\
         20",
        "94edbb92a5ecb8aad4736e56c691916b3f88140666ce9fa73d64c4ea95ad133c81a648152e44acf96e36dd1e80fabe46\
         99ef4aeb15f178cea1fe40db2603138f130e740a19624526203b6351d0a3a94fa329c145786e679e7b82c71a38628ac8",
        b"sample",
    ),
    // RFC 7515, A.2, the key as X.509 writes it.
    (
        Algorithm::RsaPkcs1Sha256,
        "30820122300d06092a864886f70d01010105000382010f003082010a0282010100a1f8160ae2e3c9b465ce8d2d656263\
         362b927dbe29e1f02477fc1625cc90a136e38bd93497c5b6ea63dd7711e67c7429f956b0fb8a8f089adc4b69893cc133\
         3f53edd019b87784252fec914fe4857769594bea4280d32c0f55bf62944f130396bc6e9bdf6ebdd2bda3678eeca0c668\
         f701b38dbffb38c8342ce2fe6d27fade4a5a4874979dd4b9cf9adec4c75b05852c2c0f5ef8a5c1750392f944e8ed64c1\
         10c6b647609aa4783aeb9c6c9ad755313050638b83665c6f6f7a82a396702a1f641b82d3ebf2392219491fb686872c57\
         16f50af8358d9a8b9d17c340728f7f87d89a18d8fcab67ad84590c2ecf759339363c07034d6f606f9e21e05456cae5e9\
         a10203010001",
        "702e218943e88fd11eb5d82dbf7845f34106ae1b81fff7731116add1717d83656d420afd3c96eedd73a2663e5166687b\
         000b87226e0187ed1073f945e582adfcef16d85a798ee8c66ddb3db8975b17d09402beedd5d9d97007108db28160d5f8\
         040ca7445762b81fbe7ff9d92e0ae76f24f25b33bbe6f44ae61eb1040acb20044d3ef9128ed40130795bd4bd3b41eeca\
         d066ab651981fde48df77f372dc38b9fafdd3befb18b5da3cc3c2eb02f9e3a41d612caad15911273a05f23b9e838faaf\
         849d698429ef5a1e88798236c3d40e604522a544c8f27a7a2db80663d16cf7caea56de405cb2215a45b2c25566b55ac1\
         a748a070dfc8a32a469543d019eefb47",
        b"eyJhbGciOiJSUzI1NiJ9.\
          eyJpc3MiOiJqb2UiLA0KICJleHAiOjEzMDA4MTkzODAsDQogImh0dHA6Ly9leGFtcGxlLmNvbS9pc19yb290Ijp0cnVlfQ",
    ),
    (
        Algorithm::RsaPssSha256,
        "30820122300d06092a864886f70d01010105000382010f003082010a0282010100c62a7b04c6287f6c1ccdb963dca8aa\
         856a18ba8ec404e2a37c2142fe074a25e610e5b6d526fe06472d96ca8bf10f94ea92ca80f1b73b5f9a83d6b7b8eb4a2b\
         ce07daf73d234e24367b53e6dabc56b57dbe8a5d2f3bafc1b5110427a2981d6b76bd4e59ed72f34246b4f06966db5da6\
         9fe87c17fbf90ca98748ebb6d118078f9a65902b828a099236869cad401da32a2d0b13327e8dbd504af5c78b896f5056\
         83401ebc5f4d7faaa77a6fe924cc82120ae3df8d8713984c815a253c51f07ed2e76116ab661e73e43eeea2c39b179ac0\
         407791412b3792ebaa54783bfd7880a922be1db7afb4c1984738a449b86202e02e2f314a90c8868f81f3a590d52856ee\
         650203010001",
        "8b1db35da76482fd2c1f116d6a75d6f222203df73b15c982545819522f6cddd228c034674739fc7b0b71fa38488bc79b\
         765d0ebb398990e5db15004182703ea9bac1f98a34a123a485a02999f605cea079c0c590549960b5ee1f875e7739b0dd\
         6b7fb4d774e3444d985a1009933866ae398d9394b87429239e3d5359635ba54f31c9358cdff962921146cf0b1e79a83c\
         edd452703f77753d5eb55478364548f8ea2b5963f38f6752c4bcf19a99faab47cf8be8252e8c61cff1913c5648881364\
         f75533e7f8a891cffe076e8d18ff2029fe67a30aaa9b148fe30f257d64938b0f29c428d0ab7a2a7e4c5de0e46d4cb6fd\
         97b82004d366f86dcbf3edfdb7c878ab",
        b"the tide turns at 6:42",
    ),
];

fn bytes(hex: &str) -> Vec<u8> {
    unhex(hex).expect("hex")
}

// A value of ASN.1, of its kind, its length, and what it holds.
fn asn(kind: u8, held: &[u8]) -> Vec<u8> {
    let size = held.len().to_be_bytes();
    let digits = &size[size.iter().position(|digit| *digit != 0).unwrap_or(size.len() - 1)..];
    let mut out = vec![kind];
    if held.len() >= 0x80 {
        out.push(0x80 + u8::try_from(digits.len()).expect("a few"));
    }
    out.extend(digits);
    out.extend(held);
    out
}

// A key as X.509 writes one, of the identifier of its algorithm, in hex.
fn in_x509(named: &str, key: &[u8]) -> Vec<u8> {
    let bits = asn(0x03, &[&[0], key].concat());
    asn(0x30, &[bytes(named), bits].concat())
}

const NAMED: [(Algorithm, &str); 3] = [
    (Algorithm::Ed25519, "300506032b6570"),
    (Algorithm::EcdsaP256Sha256, "301306072a8648ce3d020106082a8648ce3d030107"),
    (Algorithm::EcdsaP384Sha384, "301006072a8648ce3d020106052b81040022"),
];

#[test]
fn the_signatures_of_the_standards_are_signatures_and_nothing_near_them_is() {
    for (by, key, signature, message) in SIGNED {
        let (key, signature) = (bytes(key), bytes(signature));
        assert!(is_signed(by, &key, message, &signature), "{by:?}");
        // By every bit of a few bytes, and by each byte.
        for at in 0..signature.len() {
            for bit in if at % 16 == 0 { 0..8 } else { 0..1 } {
                let mut other = signature.clone();
                other[at] ^= 1 << bit;
                assert!(!is_signed(by, &key, message, &other), "{by:?}, bit {bit} of byte {at}");
            }
        }
        let (more, less) = ([&signature[..], &[0]].concat(), &signature[..signature.len() - 1]);
        assert!(!is_signed(by, &key, message, &more) && !is_signed(by, &key, message, less));
        assert!(!is_signed(by, &key, &[message, b" "].concat(), &signature) && !is_signed(by, &key, b"", &signature));
        // By no other way, whatever the key is, and by no key cut short.
        for (_, other) in ALGORITHMS.iter().filter(|(_, other)| *other != by) {
            assert!(!is_signed(*other, &key, message, &signature), "{by:?} as {other:?}");
        }
        for at in 0..key.len() {
            let mut other = key.clone();
            other[at] ^= 1;
            assert!(!is_signed(by, &other, message, &signature), "{by:?}, byte {at} of the key");
        }
        for cut in 0..key.len() {
            assert!(!is_signed(by, &key[..cut], message, &signature), "{by:?}, a key of {cut} bytes");
        }
    }
}

#[test]
fn a_key_is_read_as_x509_writes_it_and_by_itself() {
    for (by, named) in NAMED {
        let (_, key, signature, message) = SIGNED.iter().find(|(of, ..)| *of == by).expect("one of each");
        let (key, signature) = (bytes(key), bytes(signature));
        let whole = in_x509(named, &key);
        assert!(is_signed(by, &whole, message, &signature), "{by:?}");
        // Nothing follows it, its bits are whole bytes, and it says the algorithm it is of.
        assert!(!is_signed(by, &[&whole[..], &[0]].concat(), message, &signature));
        let part = asn(0x30, &[bytes(named), asn(0x03, &[&[1], &key[..]].concat())].concat());
        assert!(!is_signed(by, &part, message, &signature));
        for (_, other) in NAMED.iter().filter(|(other, _)| *other != by) {
            assert!(!is_signed(by, &in_x509(other, &key), message, &signature));
        }
    }
    // Of RSA the other form is what X.509 holds, the `RSAPublicKey` of PKCS #1.
    let (by, whole, signature, message) = SIGNED[3];
    let (whole, signature) = (bytes(whole), bytes(signature));
    let alone = &whole[24..];
    assert!(alone.starts_with(&[0x30, 0x82]) && is_signed(by, alone, message, &signature));
}

#[test]
fn a_signature_of_a_curve_is_read_as_a_certificate_has_it_too() {
    for (by, key, signature, message) in &SIGNED[1..3] {
        let (key, signature) = (bytes(key), bytes(signature));
        let number = |digits: &[u8]| {
            let digits = &digits[digits.iter().position(|digit| *digit != 0).expect("not zero")..];
            asn(0x02, &if digits[0] >= 0x80 { [&[0], digits].concat() } else { digits.to_vec() })
        };
        let (r, s) = signature.split_at(signature.len() / 2);
        let written = asn(0x30, &[number(r), number(s)].concat());
        assert!(is_signed(*by, &key, message, &written), "{by:?}");
        let turned = asn(0x30, &[number(s), number(r)].concat());
        assert!(!is_signed(*by, &key, message, &turned));
    }
}

#[test]
fn a_code_is_made_with_the_key_and_no_other() {
    let code = bytes("5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
    let message = b"what do ya want for nothing?";
    assert!(is_signed(Algorithm::HmacSha256, b"Jefe", message, &code));
    for (key, message, code) in [
        (&b"jefe"[..], &message[..], &code[..]),
        (b"Jefe", b"what do ya want for something?", &code),
        (b"Jefe", message, &code[..31]),
        (b"Jefe", message, b""),
    ] {
        assert!(!is_signed(Algorithm::HmacSha256, key, message, code));
    }
    assert!(!is_signed(Algorithm::HmacSha512, b"Jefe", message, &code));
}

// Bytes that are nobody's key and nobody's signature, of each length near those of one, are refused and stop nothing.
#[test]
fn what_is_no_key_signs_nothing() {
    let mut seed = 7u64;
    let mut any = |many: usize| -> Vec<u8> {
        (0..many)
            .map(|_| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
                seed.to_be_bytes()[0]
            })
            .collect()
    };
    for (name, by) in ALGORITHMS {
        for many in [0, 1, 2, 3, 31, 32, 33, 44, 64, 65, 91, 97, 120, 270, 294, 1_100] {
            let (key, signature) = (any(many), any(many));
            assert!(!is_signed(by, &key, b"sea", &signature), "{name} of {many} bytes");
            let written = asn(0x30, &key);
            assert!(!is_signed(by, &written, b"sea", &signature), "{name} of {many} bytes");
        }
    }
}
