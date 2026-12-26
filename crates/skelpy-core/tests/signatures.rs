//! Hashes, codes under a key, and signatures, as a program asks them (docs/design/library.md, "Hashes and signatures"):
//! what each gives, where a signature is checked, and what it takes. That a signature is told from one that is none is
//! held in `skelpy-runtime`, which checks it.

use skelpy_core::check::compile::compile;
use skelpy_core::errors::CompileError;
use skelpy_core::eval::code::Code;
use skelpy_core::eval::machine::Machine;
use skelpy_core::eval::{Hooks, NoNames, Stop};
use skelpy_core::signature::{ALGORITHMS, Algorithm, in_a_token};
use skelpy_core::syntax::parser::parse;
use skelpy_core::value::Value;

const MOST: u64 = 1_000_000;

// A server that says what it is asked, and takes for good a signature that is its message.
#[derive(Default)]
struct Asked {
    of: Vec<(Algorithm, Value, Vec<u8>)>,
    taken: u64,
}

impl Hooks for Asked {
    fn steps(&self) -> u64 {
        MOST
    }

    fn spent(&mut self, steps: u64) {
        self.taken = steps;
    }

    fn signed(&mut self, by: Algorithm, key: &Value, message: &[u8], signature: &[u8]) -> Result<bool, Stop> {
        self.of.push((by, key.clone(), message.to_vec()));
        Ok(message == signature)
    }
}

// What the pure `p` of a program gives of bytes, as a program writes it, and what it asked.
fn gives(text: &str, given: &[u8]) -> (String, Asked) {
    let prog = parse(text, None).and_then(compile).unwrap_or_else(|why| panic!("{why}\n{text}"));
    let code = Code::new(&prog);
    let mut asked = Asked::default();
    let given = [Value::Bytes(given.into())];
    let gave = Machine::new().run(&code, code.pure("p").expect("a pure p"), given, &mut asked, &NoNames);
    (gave.map_or_else(|stop| format!("{stop:?}"), |value| value.written(4_000)), asked)
}

fn mistakes(text: &str) -> Vec<(String, String)> {
    let Err(first): Result<_, CompileError> = parse(text, None).and_then(compile) else { return Vec::new() };
    first.into_each().into_iter().map(|one| (one.reason, one.help.unwrap_or_default())).collect()
}

#[test]
fn bytes_are_hashed_and_coded_under_a_key() {
    let of = |e: &str, given: &[u8]| gives(&format!("pure p(b: Bytes) -> Text {{ {e} }}"), given).0;
    assert_eq!(of("b.sha256().hex()", b"abc"), "\"ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad\"");
    assert_eq!(
        of("b.sha512().base64_url()", b"abc"),
        "\"3a81oZNherrMQXNJriBBMRLm-k6JqX6iCp7u5ktV05ohkpkqJ0_BqDa6PCOj_uu9RU1EI2Q86A4qmslPpUyknw\""
    );
    // RFC 4231, its case 2.
    assert_eq!(
        of("\"what do ya want for nothing?\".bytes().hmac_sha256(b).hex()", b"Jefe"),
        "\"5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843\""
    );
    assert_eq!(of("\"{b.hmac_sha512(b).length()} {b.sha512().length()} {b.sha256().length()}\"", b""), "\"64 64 32\"");
}

#[test]
fn base64_of_an_address_has_one_text_for_its_bytes() {
    let of = |e: &str| gives(&format!("pure p(b: Bytes) -> Text {{ \"{{{e}}}\" }}"), &[0xfb, 0xff]).0;
    assert_eq!(of("b.base64_url()"), "\"-_8\"");
    assert_eq!(of("b.base64()"), "\"+/8=\"");
    let read = |text: &str| of(&format!("Bytes.of_base64_url(\"{text}\") is some(read) and read == b"));
    assert_eq!(read("-_8"), "\"true\"");
    // With padding, with the letters of the other, and with bits that are nobody's.
    for text in ["-_8=", "+/8", "-_9", "-_ 8"] {
        assert_eq!(read(text), "\"false\"", "{text}");
    }
}

#[test]
fn a_signature_is_asked_of_the_server_by_the_way_the_program_names() {
    for (name, by) in ALGORITHMS {
        let text = format!("pure p(b: Bytes) -> Bool {{ Bytes.of([7]).verify(b, b, \"{name}\") }}");
        let (gave, asked) = gives(&text, b"sea");
        assert_eq!(gave, "true");
        assert_eq!(asked.of, [(by, Value::Bytes([7][..].into()), b"sea".to_vec())]);
        assert_eq!(Algorithm::of(name), Some(by));
    }
    let none = "pure p(b: Bytes) -> Bool { b.verify(b, b + b, \"ed25519\") }";
    assert_eq!(gives(none, b"sea").0, "false");
}

#[test]
fn what_a_token_calls_a_way_is_told_as_a_program_names_it() {
    for (named, ours) in [("ES256", "ecdsa_p256_sha256"), ("RS256", "rsa_pkcs1_sha256"), ("EdDSA", "ed25519")] {
        let text = format!("pure p(b: Bytes) -> Bool {{ b.verify(b, b, \"{named}\") }}");
        let [(reason, help)] = &mistakes(&text)[..] else { panic!("one mistake") };
        assert!(reason.starts_with("verify says how the message is signed, as one of \"ed25519\", "), "{reason}");
        assert_eq!(*help, format!("b.verify(b, b, \"{ours}\")"));
    }
    // Each that a token names is one that a program names.
    for token in ["EdDSA", "ES256", "ES384", "RS256", "PS256", "HS256", "HS512"] {
        assert!(in_a_token(token).and_then(Algorithm::of).is_some(), "{token}");
    }
    assert_eq!(in_a_token("none"), None);
}

#[test]
fn a_signature_is_checked_by_an_effect_and_the_pures_it_calls() {
    let ok = "pure ok(b: Bytes) -> Bool { b.verify(b, b, \"ed25519\") }\npure two(b: Bytes) -> Bool { ok(b) }\n";
    let fine =
        "effect open(b: Bytes) -> Bool {\n  allow two(b)\n  ok(b)\n}\ntest \"t\" { expect not two(Bytes.of([])) }";
    assert_eq!(mistakes(&format!("{ok}{fine}")), []);
    let help = "let an effect check it, write in the state what it found, and read it there";
    for (item, by) in [
        ("shared good = two(Bytes.of([]))", "two checks a signature with verify, which"),
        ("shared n = 0\ninvariant n >= 0 and ok(Bytes.of([]))", "ok checks a signature with verify, which"),
        ("invariant Bytes.of([]).verify(Bytes.of([]), Bytes.of([]), \"ed25519\")", "verify"),
    ] {
        let want = (format!("{by} is only available inside an effect"), help.to_string());
        assert_eq!(mistakes(&format!("{ok}{item}")), [want], "{item}");
    }
    // A pure of an interface may have the name, and is asked anywhere.
    let other = "record Seal { id: Id, of: Int }
interface Checked { pure verify(self, n: Int) -> Bool }
implement Checked for Seal { pure verify(self, n: Int) -> Bool { self.of == n } }
shared seals: List[Seal] = []
invariant seals.all(|seal| seal.verify(1))";
    assert_eq!(mistakes(other), []);
}

#[test]
fn a_secret_signs_with_a_code_and_is_no_public_key() {
    let effect = |line: &str| {
        format!(
            "secret pin = env(\"PIN\")\neffect f(pin: secret, b: Bytes, t: Text) -> Bool {{\n  allow anyone\n  {line}\n}}"
        )
    };
    for line in ["pin.verify(t)", "pin.verify(b, b, \"hmac_sha256\")", "pin.verify(b, b, \"hmac_sha512\")"] {
        assert_eq!(mistakes(&effect(line)), [], "{line}");
    }
    let reason = |line: &str| mistakes(&effect(line)).into_iter().map(|(reason, _)| reason).collect::<Vec<_>>();
    assert_eq!(
        reason("pin.verify(b, b, \"ed25519\")"),
        ["a signature of ed25519 is checked with the public key, which is Bytes and no secret"]
    );
    let takes = "verify takes the Bytes of a message, those of its code, and how it is made, \"hmac_sha256\" or \"hmac_sha512\"";
    for line in ["pin.verify(b, b)", "pin.verify(t, b, \"hmac_sha256\")", "pin.verify(b, b, t)"] {
        assert_eq!(reason(line), [takes], "{line}");
    }
    assert_eq!(reason("pin.verify(b)"), ["verify takes the Text to compare with the secret"]);
}

// The hash of what one of a few may be says which it is, and a check says something of what it checked.
#[test]
fn what_is_made_of_a_personal_value_is_personal() {
    let says = |line: &str| {
        mistakes(&format!(
            "record Diary {{ id: Id, owner: Id, personal note of owner: Text, title: Text, seal: Bytes }}
shared diaries: List[Diary] = []
shared last: Bytes = Bytes.of([])
shared good: Bool = false
effect f(id: Id, key: Bytes) locks last locks good {{
  allow anyone
  let some(diary) = diaries[id] else {{ reject \"none\" }}
  {line}
}}"
        ))
        .into_iter()
        .map(|(reason, _)| reason)
        .collect::<Vec<_>>()
    };
    for fine in
        ["last <- diary.title.bytes().sha256()", "good <- key.verify(diary.title.bytes(), diary.seal, \"ed25519\")"]
    {
        assert_eq!(says(fine), Vec::<String>::new(), "{fine}");
    }
    for of_one in [
        "last <- diary.note.bytes().sha256()",
        "last <- key.hmac_sha512(diary.note.bytes())",
        "good <- key.verify(diary.note.bytes(), diary.seal, \"ed25519\")",
    ] {
        assert_eq!(says(of_one), ["a personal value needs a personal field"], "{of_one}");
    }
}

#[test]
fn hashing_takes_steps_by_the_bytes_and_a_check_by_its_way() {
    let taken = |e: &str, size: usize| gives(&format!("pure p(b: Bytes) -> Bytes {{ {e} }}"), &vec![0; size]).1.taken;
    for e in ["b.sha256()", "b.sha512()", "Bytes.of([1]).hmac_sha256(b)", "b.hmac_sha512(Bytes.of([1]))"] {
        assert_eq!(taken(e, 16_000) - taken(e, 0), 1_000, "{e}");
    }
    let check = |by: &str, size: usize| {
        let text = format!("pure p(b: Bytes) -> Bool {{ Bytes.of([1]).verify(b, b, \"{by}\") }}");
        gives(&text, &vec![0; size]).1.taken
    };
    assert_eq!(check("ed25519", 16_000) - check("ed25519", 0), 1_000);
    assert!(check("ed25519", 0) >= 500 && check("ecdsa_p384_sha384", 0) >= 5_000 && check("hmac_sha256", 0) < 50);
    // A key that is no key takes no more than the longest that is one.
    assert!(Algorithm::RsaPkcs1Sha256.steps(1 << 24) < 4_000);
}
