//! What a person says yes to before an agent changes a running server (docs/design/operate.md). The tool asks through
//! the protocol's request for input and gives a state with it, which the client sends back unchanged with the answer.
//! The state is signed with a key of this process, so a client cannot make one; it names the call it was given for and
//! what the person was shown, it lives five minutes, and it is taken once.

use ring::hmac;
use ring::rand::{SecureRandom as _, SystemRandom};
use skelpy_core::hash::Sha256;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::{base64_url, unbase64_url};
use std::collections::HashMap;

/// How long a person has to answer, in milliseconds.
pub const CONFIRM_MS: i64 = 5 * 60_000;

/// Why a state is not taken: made by someone else, too old, given for another call, taken before, or given for what
/// the call no longer says, when the person is asked again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    Forged,
    Stale,
    Other,
    Used,
    Changed,
}

fn digest(text: &str) -> String {
    let mut hash = Sha256::new();
    hash.update(text);
    base64_url(&hash.finish())
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    SystemRandom::new().fill(&mut bytes).expect("the system's randomness");
    bytes
}

/// The states this process gave, and those taken.
pub struct Confirmations {
    key: hmac::Key,
    // The states taken, by their nonce, until they would be too old anyway.
    taken: HashMap<String, i64>,
    now: Box<dyn Fn() -> i64 + Send>,
}

impl Confirmations {
    /// The states of a process, read against its clock.
    #[must_use]
    pub fn new(now: Box<dyn Fn() -> i64 + Send>) -> Confirmations {
        Confirmations { key: hmac::Key::new(hmac::HMAC_SHA256, &random::<32>()), taken: HashMap::new(), now }
    }

    fn sign(&self, body: &str) -> String {
        base64_url(hmac::sign(&self.key, body.as_bytes()).as_ref())
    }

    /// The state given with a question: `call` names the call, as the tool and its arguments; `seen` is what the person
    /// is shown.
    pub fn issue(&self, call: &str, seen: &str) -> String {
        let payload = Json::Object(vec![
            ("call".into(), Json::Text(digest(call))),
            ("seen".into(), Json::Text(digest(seen))),
            ("nonce".into(), Json::Text(base64_url(&random::<16>()))),
            ("until".into(), Json::Int((self.now)() + CONFIRM_MS)),
        ]);
        let body = base64_url(payload.line().as_bytes());
        format!("{body}.{}", self.sign(&body))
    }

    /// A state the client sent back with the person's answer, for the call it comes with. Taken only when all of it
    /// holds.
    ///
    /// # Errors
    /// Why it is not taken.
    pub fn redeem(&mut self, state: &str, call: &str, seen: &str) -> Result<(), Refused> {
        let mut parts = state.split('.');
        let (Some(body), Some(signature), None) = (parts.next(), parts.next(), parts.next()) else {
            return Err(Refused::Forged);
        };
        if body.is_empty() || signature.is_empty() {
            return Err(Refused::Forged);
        }
        let expected = self.sign(body);
        // Compared in a time that does not say how much of it agreed.
        let same = expected.len() == signature.len()
            && expected.bytes().zip(signature.bytes()).fold(0u8, |out, (a, b)| out | (a ^ b)) == 0;
        if !same {
            return Err(Refused::Forged);
        }
        let payload = unbase64_url(body)
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .and_then(|text| parse_json(&text).ok())
            .ok_or(Refused::Forged)?;
        let Json::Object(fields) = payload else { return Err(Refused::Forged) };
        let text = |key: &str| {
            fields.iter().find(|(name, _)| name == key).and_then(|(_, value)| match value {
                Json::Text(text) => Some(text.clone()),
                _ => None,
            })
        };
        let until = fields.iter().find(|(name, _)| name == "until").and_then(|(_, value)| match value {
            Json::Int(n) => Some(*n),
            _ => None,
        });
        let (Some(called), Some(shown), Some(nonce), Some(until)) = (text("call"), text("seen"), text("nonce"), until)
        else {
            return Err(Refused::Forged);
        };
        let now = (self.now)();
        self.taken.retain(|_, kept| *kept >= now);
        if until < now {
            return Err(Refused::Stale);
        }
        if called != digest(call) {
            return Err(Refused::Other);
        }
        if self.taken.contains_key(&nonce) {
            return Err(Refused::Used);
        }
        if shown != digest(seen) {
            return Err(Refused::Changed);
        }
        self.taken.insert(nonce, until);
        Ok(())
    }
}

/// The arguments of a call as one text, the same for the same arguments in any order.
#[must_use]
pub fn call_key(tool: &str, args: &Json) -> String {
    fn canon(value: &Json) -> Json {
        match value {
            Json::List(items) => Json::List(items.iter().map(canon).collect()),
            Json::Object(fields) => {
                let mut sorted: Vec<(String, Json)> = Vec::new();
                for (name, value) in fields {
                    match sorted.iter_mut().find(|(one, _)| one == name) {
                        Some(slot) => slot.1 = canon(value),
                        None => sorted.push((name.clone(), canon(value))),
                    }
                }
                sorted.sort_by(|a, b| a.0.encode_utf16().cmp(b.0.encode_utf16()));
                Json::Object(sorted)
            }
            other => other.clone(),
        }
    }
    Json::List(vec![Json::Text(tool.to_string()), canon(args)]).line()
}

#[cfg(test)]
mod tests {
    use super::{CONFIRM_MS, Confirmations, Refused, call_key};
    use skelpy_core::value::json::Json;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicI64, Ordering};

    fn clocked() -> (Confirmations, Arc<AtomicI64>) {
        let clock = Arc::new(AtomicI64::new(1_000));
        let read = clock.clone();
        (Confirmations::new(Box::new(move || read.load(Ordering::SeqCst))), clock)
    }

    #[test]
    fn a_state_is_taken_once_for_the_call_and_the_words_it_was_given_for() {
        let (mut confirmations, _) = clocked();
        let state = confirmations.issue("call", "seen");
        assert_eq!(confirmations.redeem(&state, "other", "seen"), Err(Refused::Other));
        assert_eq!(confirmations.redeem(&state, "call", "changed"), Err(Refused::Changed));
        assert_eq!(confirmations.redeem(&state, "call", "seen"), Ok(()));
        assert_eq!(confirmations.redeem(&state, "call", "seen"), Err(Refused::Used));
    }

    #[test]
    fn a_state_made_elsewhere_or_too_old_is_not_taken() {
        let (mut confirmations, clock) = clocked();
        let state = confirmations.issue("call", "seen");
        let (body, _) = state.split_once('.').expect("a state");
        assert_eq!(confirmations.redeem(&format!("{body}.AAAA"), "call", "seen"), Err(Refused::Forged));
        assert_eq!(confirmations.redeem(&format!("{state}.x"), "call", "seen"), Err(Refused::Forged));
        let (other, _) = clocked();
        assert_eq!(confirmations.redeem(&other.issue("call", "seen"), "call", "seen"), Err(Refused::Forged));
        clock.fetch_add(CONFIRM_MS + 1, Ordering::SeqCst);
        assert_eq!(confirmations.redeem(&state, "call", "seen"), Err(Refused::Stale));
    }

    #[test]
    fn the_key_of_a_call_does_not_hang_on_the_order_of_its_arguments() {
        let a = Json::Object(vec![("b".into(), Json::Int(1)), ("a".into(), Json::Text("x".into()))]);
        let b = Json::Object(vec![("a".into(), Json::Text("x".into())), ("b".into(), Json::Int(1))]);
        assert_eq!(call_key("server_call", &a), call_key("server_call", &b));
        assert_eq!(call_key("t", &a), r#"["t",{"a":"x","b":1}]"#);
    }
}
