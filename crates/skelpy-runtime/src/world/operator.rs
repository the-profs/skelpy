//! What the operator's route asks of a world (docs/spec/protocols.md, "The operator"): a call of an effect, signed with
//! an operator key when it comes from another machine, and the reads of an agent, `state`, `events`, `logs`,
//! `status`, and `why`, each answered as JSON.

use super::tenant::Given;
use super::{Outcome, World};
use crate::log::keys::person_of;
use skelpy_core::hash::{Hash, same, sha256_hex};
use skelpy_core::log::why::{fields_at, part_of, value_path};
use skelpy_core::value::json::{Json, Private, json_of};
use skelpy_core::value::{Value, codec};
use skelpy_core::zones::iso_instant;

/// The reads of the operator, and of an agent, of a running server.
pub const READS: [&str; 5] = ["state", "events", "logs", "status", "why"];
/// The most a read gives back: events and lines of the log.
const READ_MAX: i64 = 100;
/// How far from this server's clock a stamp's time may be, and how long its nonce is kept.
const STAMP_WINDOW_MS: i64 = 300_000;
const PERSON: &str = "a person's value";

// What waits to run: its effect, the event that sent it, when it is due, how many times it did not run, and the node of a
// cluster it is for.
struct Waits<'w> {
    name: &'w str,
    sent: Option<i64>,
    due: i64,
    tries: u32,
    node: Option<&'w str>,
}

/// An operator key, as `sky.operator.json` holds it: `skelpy call --remote` signs with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperatorKey {
    /// Its name, which a stamp says.
    pub id: String,
    /// Its secret.
    pub secret: String,
    /// Whether it is taken.
    pub active: bool,
}

/// What signs a call of the operator from another machine: the key, a word used once, the time, and the HMAC of the
/// call with the key's secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamp {
    /// The key's name.
    pub key: String,
    /// A word never used before by this key.
    pub nonce: String,
    /// When it was made, in milliseconds since 1970.
    pub time: i64,
    /// The HMAC-SHA-256 of what it signs, in hex.
    pub signature: String,
}

impl Stamp {
    /// The stamp a request holds: none when it holds no record with a key, a nonce, a time, and a signature.
    #[must_use]
    pub fn of(value: &Value) -> Option<Stamp> {
        let text = |name: &str| match value.field(name) {
            Some(Value::Text(text)) if !text.is_empty() => Some(text.to_string()),
            _ => None,
        };
        let Some(Value::Int(time)) = value.field("time") else { return None };
        Some(Stamp { key: text("key")?, nonce: text("nonce")?, time: *time, signature: text("signature")? })
    }
}

/// What a stamp signs: a call's effect, or a read's name, `read:why`; the SHA-256 of its arguments' bytes; the time;
/// the nonce; and the organisation the call runs in, in a program with a tenant.
#[must_use]
pub fn operator_text(name: &str, args: &[Value], time: i64, nonce: &str, tenant: Option<&Value>) -> String {
    let bytes = codec::encode(&Value::List(args.to_vec().into())).unwrap_or_default();
    let digest = sha256_hex(&bytes);
    let place = tenant.map(|tenant| format!(".{}", tenant.key())).unwrap_or_default();
    format!("{name}.{digest}.{time}.{nonce}{place}")
}

/// What a stamp of the operator's key signs for a read: its own name, which no effect can have.
#[must_use]
pub fn read_name(read: &str) -> String {
    format!("read:{read}")
}

/// What the server keeps to check a stamp: the keys, each nonce taken within the window, and when its clock started,
/// before which a stamp's words are not known.
#[derive(Default)]
pub(crate) struct Operator {
    keys: Vec<OperatorKey>,
    nonces: std::collections::HashMap<String, i64>,
    pub(crate) started: i64,
}

impl World {
    /// The operator's keys, read beside the program or the log.
    pub fn set_operator_keys(&mut self, keys: Vec<OperatorKey>) {
        self.operator.keys = keys;
    }

    /// Whether a stamp signs a call or a read with an active key, within the window of this server's clock, with a
    /// nonce not taken before; a stamp that holds is taken, and does not hold again.
    pub fn verify_stamp(&mut self, name: &str, args: &[Value], stamp: &Stamp, tenant: Option<&Value>) -> bool {
        let signed = self.signs(name, args, stamp, tenant);
        if !signed {
            self.server_log(
                "refused a request of an operator: its signature is of no active key, or of something else, or it is late, or was sent before",
            );
        }
        signed
    }

    fn signs(&mut self, name: &str, args: &[Value], stamp: &Stamp, tenant: Option<&Value>) -> bool {
        let Some(key) = self.operator.keys.iter().find(|key| key.id == stamp.key) else { return false };
        if !key.active || key.secret.is_empty() {
            return false;
        }
        let now = self.wall().unwrap_or(self.st.time);
        self.operator.nonces.retain(|_, time| now - *time <= STAMP_WINDOW_MS);
        if self.operator.nonces.contains_key(&stamp.nonce)
            || stamp.time < self.operator.started
            || (now - stamp.time).abs() > STAMP_WINDOW_MS
        {
            return false;
        }
        let signed = operator_text(name, args, stamp.time, &stamp.nonce, tenant);
        let code = Hash::Sha256.keyed(key.secret.as_bytes(), signed.as_bytes());
        if !skelpy_core::value::unhex(&stamp.signature).is_some_and(|given| same(&given, &code)) {
            return false;
        }
        self.operator.nonces.insert(stamp.nonce.clone(), stamp.time);
        true
    }

    /// A call of the operator, in an organisation when the program has a tenant: refused as `forbidden` when a stamp
    /// does not sign it. With the number of who waits for it, a call that waits behind another, or off the world for
    /// another system, is answered when it runs, as a window's is: a server's waits; a command's asks at once.
    pub fn operator_call(
        &mut self,
        effect: &str,
        args: Vec<Value>,
        tenant: Option<&Value>,
        stamp: Option<&Stamp>,
        reply: Option<u64>,
    ) -> Outcome {
        let outer = std::mem::replace(&mut self.given_tenant, tenant.cloned().map_or(Given::Not, Given::In));
        let outcome = if stamp.is_some_and(|stamp| !self.verify_stamp(effect, &args, stamp, tenant)) {
            Outcome::Failed("forbidden".into())
        } else {
            let operator = self.st.operator_id.clone();
            let asked = super::call::Asked {
                waits: reply.is_some(),
                replies: reply.into_iter().collect(),
                ..super::call::Asked::default()
            };
            self.call_asked(effect, "operator", args, Some(operator), asked).0
        };
        self.given_tenant = outer;
        outcome
    }

    /// Where a call of the operator runs when another node holds its domain, in the organisation it names.
    pub fn operator_route(&mut self, effect: &str, args: &[Value], tenant: Option<&Value>) -> Option<super::Elsewhere> {
        let outer = std::mem::replace(&mut self.given_tenant, tenant.cloned().map_or(Given::Not, Given::In));
        let operator = self.st.operator_id.clone();
        let away = self.route_of(effect, "operator", args, Some(operator));
        self.given_tenant = outer;
        away
    }

    /// The Id of the operator, the person of every device linked to the operator's window.
    #[must_use]
    pub fn operator_id(&self) -> &Value {
        &self.st.operator_id
    }

    /// Whether this log holds something personal of a person, in the state, in its events, or in what waits: their key is
    /// made with their first value, and kept until they are forgotten.
    #[must_use]
    pub fn holds_data_of(&self, id: &Value) -> bool {
        let key = id.key();
        self.st.marks.contains_key(&key) || self.keys.subjects().into_iter().any(|subject| person_of(subject) == key)
    }

    /// Who has not yet said they deleted a person this log forgot: each service that is sent people's data, by its name,
    /// and each other node of a cluster, `node b`. Each is asked until it says it did.
    #[must_use]
    pub fn erasing(&self, id: &Value) -> Vec<String> {
        let mut who: Vec<String> = Vec::new();
        for (_, job) in self.st.outbox.iter().filter(|(_, job)| job.args.first() == Some(id)) {
            let asked = match (job.erases(), &job.node) {
                (Some(service), _) => service.to_string(),
                (None, Some(node)) if job.kind == "forget" => format!("node {node}"),
                _ => continue,
            };
            if !who.contains(&asked) {
                who.push(asked);
            }
        }
        who
    }

    /// A shared value as a window reads it: on a node of a cluster, with what the other nodes hold of it.
    #[must_use]
    pub fn read_seen(&self, name: &str) -> Option<Value> {
        let at = *self.c.shared_at.get(name)?;
        Some(self.st.seen_value(at))
    }

    /// The callers the program names, by their names: the clock, the operator, and each gate.
    #[must_use]
    pub fn named(&self) -> Vec<(String, Value)> {
        let mut out = vec![
            ("clock".to_string(), self.st.clock_id.clone()),
            ("operator".to_string(), self.st.operator_id.clone()),
        ];
        out.extend(self.st.gates.iter().map(|(name, id)| (name.to_string(), id.clone())));
        out
    }

    /// The name that a window was opened here with, by a person written as their key, or that the program has for them.
    pub(crate) fn opened_as(&self, person: &str) -> Option<String> {
        let opened = self.st.sessions.named().filter(|(name, _)| !name.starts_with('@'));
        let opened = opened.map(|(name, session)| (name.to_string(), session.id.clone()));
        opened.chain(self.named()).find(|(_, id)| id.key() == person).map(|(name, _)| name)
    }

    /// A read of an agent, answered as JSON.
    ///
    /// # Errors
    /// A read that is not one, or whose arguments name nothing the program holds.
    pub fn operator_read(&self, read: &str, args: &[String]) -> Result<Json, String> {
        let named = self.named();
        let who = |caller: &Value| -> String {
            named.iter().find(|(_, id)| id == caller).map_or_else(
                || caller.short().unwrap_or_else(|| "someone".to_string()),
                |(name, _)| format!("the {name}"),
            )
        };
        let count = |word: Option<&String>| -> usize {
            let n = word.and_then(|word| js_parse_int(word)).filter(|n| *n != 0).unwrap_or(20);
            usize::try_from(n.clamp(1, READ_MAX)).unwrap_or(1)
        };
        match read {
            "state" => self.read_state(args.first().map_or("", String::as_str)),
            "events" => self.read_events(args, &who, count(args.get(1))),
            "logs" => {
                let lines = &self.logs.lines;
                let wanted = count(args.first());
                Ok(Json::List(
                    lines
                        .iter()
                        .skip(lines.len().saturating_sub(wanted))
                        .map(|line| Json::Text(line.clone()))
                        .collect(),
                ))
            }
            "status" => Ok(self.read_status()),
            "why" => {
                let lines = self.why(args.first().map_or("", String::as_str))?;
                Ok(Json::List(lines.into_iter().map(Json::Text).collect()))
            }
            _ => Err(format!("a read is one of {}, with texts for its arguments", READS.join(", "))),
        }
    }

    // The value a path names, as a window reads it, with a person's values said as such.
    fn read_state(&self, path: &str) -> Result<Json, String> {
        let found = value_path(&self.prog, path)?;
        let mut value = self.read_seen(&found.name).unwrap_or(Value::None);
        if let Some(id) = &found.id {
            match part_of(&value, id) {
                Some(part) => value = part,
                None => {
                    return Ok(Json::Object(vec![
                        ("path".into(), Json::Text(path.into())),
                        ("found".into(), Json::Bool(false)),
                    ]));
                }
            }
        }
        let shown = json_of(&fields_at(&value, &found.fields), &mut |_| Private::Said(PERSON));
        Ok(Json::Object(vec![
            ("path".into(), Json::Text(path.into())),
            ("found".into(), Json::Bool(true)),
            ("value".into(), shown),
        ]))
    }

    // The last events of the log, or those after one, each with when, its effect, who called it, and what it changed.
    fn read_events(&self, args: &[String], who: &impl Fn(&Value) -> String, wanted: usize) -> Result<Json, String> {
        let all = self.history()?;
        let after = match args.first().filter(|word| !word.is_empty()) {
            Some(word) => Some(js_big_int(word)?),
            None => None,
        };
        let chosen: Vec<_> = match after {
            None => all.iter().skip(all.len().saturating_sub(wanted)).collect(),
            Some(after) => all.iter().filter(|event| event.seq > after).take(wanted).collect(),
        };
        Ok(Json::List(
            chosen
                .into_iter()
                .map(|event| {
                    let changed = match &event.writes {
                        Value::Rec(writes) => writes.iter().map(|(name, _)| Json::Text(name.to_string())).collect(),
                        _ => Vec::new(),
                    };
                    Json::Object(vec![
                        ("seq".into(), Json::Int(event.seq)),
                        ("time".into(), Json::Text(iso_instant(event.time))),
                        ("effect".into(), Json::Text(event.name.clone())),
                        ("by".into(), Json::Text(who(&event.caller))),
                        ("changed".into(), Json::List(changed)),
                    ])
                })
                .collect(),
        ))
    }

    /// How it goes: since when this server runs, the last event, whether the disk takes the log, the windows open, the
    /// calls that ask another system now, what waits, a job of `after` or a message, what is due first first, each with
    /// how many times it did not run and why, the jobs of `every`, and the variables of the environment that are not
    /// set.
    #[must_use]
    pub fn read_status(&self) -> Json {
        let time = |at: i64| Json::Text(iso_instant(at));
        let int = |n: usize| Json::Int(i64::try_from(n).unwrap_or(i64::MAX));
        let jobs = self.st.pending.waits().map(|(job, due, tries)| {
            let sent = job.sent.map(|(seq, _)| seq);
            Waits { name: &job.name, sent, due, tries, node: None }
        });
        let messages = self.st.outbox.iter().map(|(_, job)| {
            let tries = self.retries.get(&(job.key.clone(), job.intent)).copied().unwrap_or(0);
            Waits { name: &job.name, sent: Some(job.intent), due: job.at, tries, node: job.node.as_deref() }
        });
        let mut waiting: Vec<Waits<'_>> = jobs.chain(messages).collect();
        let many = waiting.len();
        waiting.sort_by_key(|one| one.due);
        waiting.truncate(usize::try_from(READ_MAX).unwrap_or(usize::MAX));
        let tried = |name: &str, tries: u32| {
            let why = self.logs.why(name).filter(|_| tries > 0).map(|why| ("why".to_string(), Json::Text(why.into())));
            (tries > 0).then(|| ("tries".to_string(), Json::Int(i64::from(tries)))).into_iter().chain(why)
        };
        let first = waiting.iter().map(|one| {
            let mut said = vec![("effect".to_string(), Json::Text(one.name.to_string()))];
            said.extend(one.sent.map(|seq| ("sent_by".to_string(), Json::Int(seq))));
            said.push(("due".into(), time(one.due)));
            said.extend(one.node.map(|node| ("node".to_string(), Json::Text(node.to_string()))));
            said.extend(tried(one.name, one.tries));
            Json::Object(said)
        });
        let first = Json::List(first.collect());
        let mut out: Vec<(String, Json)> = Vec::new();
        if self.devices.clock.is_some() {
            out.push(("since".into(), time(self.operator.started)));
        }
        out.push(("event".into(), Json::Int(self.st.seq)));
        if self.st.seq > 0 {
            out.push(("at".into(), time(self.st.time)));
        }
        out.extend(self.unwritten().map(|why| ("unwritten".to_string(), Json::Text(why.to_string()))));
        out.push(("windows".into(), self.read_windows()));
        out.push(("asking".into(), Json::Object(self.asking().into_iter().map(|(on, n)| (on, int(n))).collect())));
        out.push(("waiting".into(), int(many)));
        out.push(("first".into(), first));
        // What only a server has: the next runs of the clock, and the environment it was started in.
        if self.devices.clock.is_some() {
            let every = self.every_next().map(|(name, job, at, tries)| {
                let job = [("job".to_string(), Json::Text(job)), ("next".to_string(), time(at))];
                Json::Object(job.into_iter().chain(tried(name, tries)).collect())
            });
            let unset = self.unset().into_iter().map(|(env, _)| Json::Text(env));
            out.push(("every".into(), Json::List(every.collect())));
            out.push(("unset".into(), Json::List(unset.collect())));
        }
        Json::Object(out)
    }

    // How many windows are on each screen, here and on the other nodes.
    fn read_windows(&self) -> Json {
        let mut screens: Vec<(String, (i64, i64))> = Vec::new();
        let mut add = |screen: &str, here: bool| {
            let at = screens.iter().position(|(held, _)| held == screen).unwrap_or_else(|| {
                screens.push((screen.to_string(), (0, 0)));
                screens.len() - 1
            });
            if here {
                screens[at].1.0 += 1;
            } else {
                screens[at].1.1 += 1;
            }
        };
        if let Value::List(windows) = self.presence_summary() {
            for window in windows.iter() {
                // One that has not said its screen yet is on none.
                if let Some(Value::Text(screen)) = window.field("screen").filter(|screen| **screen != Value::text("")) {
                    add(screen, true);
                }
            }
        }
        for (_, state) in self.st.sessions.named() {
            if state.remote.is_some() {
                add(&state.screen, false);
            }
        }
        Json::Object(
            screens
                .into_iter()
                .map(|(screen, (here, elsewhere))| {
                    (
                        screen,
                        Json::Object(vec![
                            ("here".into(), Json::Int(here)),
                            ("elsewhere".into(), Json::Int(elsewhere)),
                        ]),
                    )
                })
                .collect(),
        )
    }
}

// A whole number as JavaScript's `parseInt` reads the start of a word: none when it starts with no digit.
fn js_parse_int(word: &str) -> Option<i64> {
    let word = word.trim_start();
    let (sign, digits) = match word.as_bytes().first() {
        Some(b'-') => (-1, &word[1..]),
        Some(b'+') => (1, &word[1..]),
        _ => (1, word),
    };
    let end = digits.bytes().position(|b| !b.is_ascii_digit()).unwrap_or(digits.len());
    if end == 0 {
        return None;
    }
    Some(sign * digits[..end].parse::<i64>().unwrap_or(i64::MAX))
}

// A whole number as JavaScript's `BigInt` reads a word: the word is the number, or it is a mistake.
fn js_big_int(word: &str) -> Result<i64, String> {
    let trimmed = word.trim();
    let digits = trimmed.strip_prefix(['-', '+']).unwrap_or(trimmed);
    if trimmed.is_empty() {
        return Ok(0);
    }
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return Err(format!("Cannot convert {word} to a BigInt"));
    }
    Ok(trimmed.parse::<i64>().unwrap_or(if trimmed.starts_with('-') { i64::MIN } else { i64::MAX }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_is_read_as_javascript_reads_it() {
        assert_eq!(js_parse_int("12abc"), Some(12));
        assert_eq!(js_parse_int(" -5"), Some(-5));
        assert_eq!(js_parse_int("abc"), None);
        assert_eq!(js_big_int("7"), Ok(7));
        assert!(js_big_int("x").is_err());
    }

    #[test]
    fn a_stamp_signs_the_name_the_arguments_the_time_and_the_nonce() {
        let text = operator_text("write", &[Value::Int(1)], 5, "n", None);
        let parts: Vec<&str> = text.split('.').collect();
        assert_eq!((parts[0], parts[2], parts[3]), ("write", "5", "n"));
        assert_eq!(parts[1].len(), 64);
    }
}
