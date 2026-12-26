//! What stands in for the models and the services of a program (docs/design/outside.md): one at `memory://` answers
//! what it is sent, and in a test, which reaches no system of its program, each answers what the test says.

use super::http::status_failed;
use super::{Asked, Fault, Outside};
use skelpy_core::syntax::ast::{Secret, Source};
use std::collections::HashMap;

/// What a test says a model or a service answers.
#[derive(Clone, Debug)]
pub enum Reply {
    /// This text.
    Text(String),
    /// A status it fails with.
    Status(u16),
    /// Nothing: it is not reached.
    Nothing,
}

// What a test says one answers: asked by a method, with these texts, the body of a post as the line of JSON it is; none
// for any.
struct Said {
    system: String,
    method: String,
    with: Vec<Option<String>>,
    reply: Reply,
}

// What one was asked, by a method, with these texts, in a test, and the key a post is done once by, empty when it has
// none.
struct Was {
    system: String,
    method: String,
    with: Vec<String>,
    known: String,
}

/// The stand-ins of a program's models and services. The nodes of a test on many share them, as servers do.
#[derive(Default)]
pub struct StandIns {
    // What was posted to each path of a service at `memory://`, by its name.
    kept: HashMap<String, HashMap<String, String>>,
    // What the test says they answer; of two that say it of one call, the later.
    said: Vec<Said>,
    // What the test says each secret of the environment holds.
    held: HashMap<String, String>,
    // What each was asked, in a test, which reads it.
    asked: Option<Vec<Was>>,
}

// Whether what a test says one is asked with is what it was.
fn as_said(said: &[Option<String>], with: &[String]) -> bool {
    said.iter().zip(with).all(|(said, sent)| said.as_ref().is_none_or(|said| said == sent))
}

impl StandIns {
    /// They stand in a test from now on, which reads what each was asked.
    pub(super) fn of_a_test(&mut self) {
        self.asked = Some(Vec::new());
    }

    /// How many times one was asked so, whatever it answered. A post that came again with the key it is done once by is
    /// one, and what did not reach it is none.
    pub(crate) fn times(&self, system: &str, method: &str, with: &[Option<String>]) -> i64 {
        let asked = self.asked.iter().flatten();
        let times =
            asked.filter(|was| was.system == system && was.method == method && as_said(with, &was.with)).count();
        i64::try_from(times).unwrap_or(i64::MAX)
    }

    // It was asked this, and heard it.
    fn heard(&mut self, system: &str, method: &str, with: &[String], known: &str) {
        let Some(asked) = &mut self.asked else { return };
        if known.is_empty() || !asked.iter().any(|was| was.system == system && was.known == known) {
            let (system, method, known) = (system.to_string(), method.to_string(), known.to_string());
            asked.push(Was { system, method, with: with.to_vec(), known });
        }
    }

    /// A secret of the environment holds this in the test.
    pub(crate) fn hold(&mut self, secret: &str, text: &str) {
        self.held.insert(secret.to_string(), text.to_string());
    }

    /// What a secret of the environment holds in the test; empty when the test does not say, as one that is not set.
    pub(crate) fn held(&self, secret: &str) -> String {
        self.held.get(secret).cloned().unwrap_or_default()
    }

    /// From now on, `system` answers `reply` when it is asked so.
    pub fn say(&mut self, system: &str, method: &str, with: Vec<Option<String>>, reply: Reply) {
        // The one it takes the place of is not asked again.
        self.said.retain(|said| said.system != system || said.method != method || said.with != with);
        self.said.push(Said { system: system.to_string(), method: method.to_string(), with, reply });
    }

    /// What a model or a service answers: what the test says, or, of one at `memory://`, a model the prompt it was
    /// asked and a service what was posted to a path. A delete, which a test says nothing of, is done.
    ///
    /// # Errors
    /// Why it did not answer: the test says so, or says nothing of it, or nothing was posted to the path.
    pub(super) fn answer(&mut self, secret: &Secret, asked: &Asked) -> Result<String, Fault> {
        let name = &secret.name;
        let (method, with) = match asked {
            Asked::Ask(prompt) => ("ask", vec![prompt.clone()]),
            Asked::Get(path) => ("get", vec![path.clone()]),
            Asked::Post(path, body, _) => ("post", vec![path.clone(), body.clone()]),
            Asked::Delete(path) => {
                let within = format!("{path}/");
                if let Some(kept) = self.kept.get_mut(name) {
                    kept.retain(|held, _| held != path && !held.starts_with(&within));
                }
                return Ok(String::new());
            }
        };
        let holds = |said: &&Said| said.system == *name && said.method == method && as_said(&said.with, &with);
        let model = secret.source == Source::Model;
        let reply = self.said.iter().rev().find(holds).map(|said| said.reply.clone());
        if !matches!(reply, Some(Reply::Nothing)) {
            let known = if let Asked::Post(_, _, known) = asked { known } else { "" };
            self.heard(name, method, &with, known);
        }
        if let Some(reply) = reply {
            let who = if model { "the model" } else { "the service" };
            return match &reply {
                Reply::Text(text) => Ok(text.clone()),
                Reply::Status(status) => Err(status_failed(*status, who).fault(asked)),
                Reply::Nothing => Err(Fault::for_now(format!("{who} is not reached"))),
            };
        }
        if Outside::reached(secret) {
            let example = match asked {
                Asked::Ask(_) => format!("{name}.ask(_)"),
                Asked::Post(path, ..) => format!("{name}.post(\"{path}\", _)"),
                Asked::Get(path) | Asked::Delete(path) => format!("{name}.get(\"{path}\")"),
            };
            return Err(Fault::for_now(format!("the test does not say what it answers: {example} -> \"...\"")));
        }
        match asked {
            Asked::Ask(prompt) if model => Ok(prompt.clone()),
            Asked::Get(path) if !model => {
                let kept = self.kept.get(name).and_then(|kept| kept.get(path)).cloned();
                kept.ok_or_else(|| Fault::for_good("the service answered 404"))
            }
            Asked::Post(path, ..) if !model => {
                let sent = with.into_iter().next_back().unwrap_or_default();
                self.kept.entry(name.clone()).or_default().insert(path.clone(), sent.clone());
                Ok(sent)
            }
            _ => Err(Fault::for_good(if model { "a model is asked" } else { "a service is asked by get or post" })),
        }
    }
}
