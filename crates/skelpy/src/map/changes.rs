//! What changed between the maps of two programs, for `skelpy map --diff`: one line for each change, as a person who
//! reviews it reads it instead of the code. So nothing a program does is changed without a line, down to a sum of an
//! effect or a pure that a rule reads; and what one change does is said once, where the map says it, however many
//! sections of it say it again.

use super::{EffectMap, Entry, FieldMap, FlowMap, ProgramMap, PureMap, ScreenMap, StateMap, Val, ViewMap};
use skelpy_core::text::own_name;
use std::collections::{BTreeMap, BTreeSet};

/// The lines of one body that are said one by one; of more, how many there are.
const LINES: usize = 12;

/// The changes, as `skelpy map --diff` prints them.
#[must_use]
pub fn diff_text(changes: &[String]) -> String {
    if changes.is_empty() { "no change to the rules".into() } else { changes.join("\n") }
}

/// What changed between two maps.
#[must_use]
pub fn between(before: &ProgramMap, after: &ProgramMap) -> Vec<String> {
    let mut out = Vec::new();
    let names = &Names::of(before, after);
    // Who runs an effect is said of the screen, the effect, the gate, or the clock that does; what changes a value and
    // what shows it, of the effect and the screen.
    let of_effect = [
        "allow",
        "place",
        "domain",
        "params",
        "result",
        "locks",
        "refuses",
        "changes",
        "calls",
        "schedules",
        "copies",
        "reads",
        "writes",
        "sends",
        "forgets",
        "declassifies",
        "bounds",
    ];
    compare(&mut out, names, "effect", [&before.effects, &after.effects], &of_effect, new_effect, |one| {
        one.lines.clone()
    });
    let gives = |one: &PureMap| one.gives.lines().map(str::to_string).collect();
    compare(&mut out, names, "pure", [&before.pures, &after.pures], &["params", "result"], new_pure, gives);
    let start = |one: &StateMap| format!(": {}", one.ty);
    compare(&mut out, names, "state", [&before.state, &after.state], &["type", "start"], start, none);
    compare(
        &mut out,
        names,
        "enum",
        [&before.enums, &after.enums],
        &["tags"],
        |one| format!(": {}", one.tags.join(", ")),
        none,
    );
    fields(&mut out, names, &before.fields, &after.fields);
    let open = |one: &ScreenMap| format!(", open to {}", one.allow);
    let of_screen = ["allow", "shows", "calls", "runs"];
    compare(&mut out, names, "screen", [&before.screens, &after.screens], &of_screen, open, none);
    let rows = |one: &FlowMap| format!(": rows of {} through {}, where {}", one.of, one.view, one.where_);
    let of_flow = ["of", "view", "where", "sort", "rows"];
    compare(&mut out, names, "flow", [&before.flows, &after.flows], &of_flow, rows, none);
    let shows = |one: &ViewMap| format!(" of {}: {}; to {}", one.of, one.fields.join(", "), one.allow);
    compare(&mut out, names, "view", [&before.views, &after.views], &["of", "fields", "allow"], shows, none);
    let own = |map: &ProgramMap| -> Vec<String> {
        map.guarantees.iter().filter(|one| !one.again).map(|one| one.text.clone()).collect()
    };
    for (kind, a, b) in [
        ("migration", &before.migrations, &after.migrations),
        ("clock", &before.clock, &after.clock),
        ("gate", &before.gates, &after.gates),
        ("database", &before.connections, &after.connections),
        ("invariant", &before.invariants, &after.invariants),
        ("guarantee", &own(before), &own(after)),
    ] {
        let a: Vec<String> = a.iter().map(|text| names.now(text)).collect();
        out.extend(others(b, &a).iter().map(|v| format!("+ {kind} {v}")));
        out.extend(others(&a, b).iter().map(|v| format!("- {kind} {v}")));
    }
    out
}

fn none<T>(_: &T) -> Vec<String> {
    Vec::new()
}

fn new_effect(one: &EffectMap) -> String {
    let changes = if one.changes.is_empty() { String::new() } else { format!(", changes {}", one.changes.join(", ")) };
    format!("({}), allowed when {}{changes}", one.params.join(", "), one.allow)
}

fn new_pure(one: &PureMap) -> String {
    format!("({}) -> {}, read by {}", one.params.join(", "), one.result, one.read_by.join(", "))
}

// The name that each declaration of the program before has now, where it has another: by its `was`, or, of one the log
// does not name and that has none, by the module it was in, when that one is another now.
struct Names(BTreeMap<String, String>);

impl Names {
    fn of(before: &ProgramMap, after: &ProgramMap) -> Names {
        fn by_was<T: Entry>(a: &[T], b: &[T], out: &mut BTreeMap<String, String>) {
            let has = |of: &[T], name: &str| of.iter().any(|one| one.name() == name);
            for item in b.iter().filter(|item| !has(a, item.name())) {
                if let Some(was) = item.was().iter().find(|was| has(a, was) && !has(b, was)) {
                    out.insert(was.clone(), item.name().to_string());
                }
            }
        }
        fn by_module<T: Entry>(
            a: &[T],
            b: &[T],
            moved: &BTreeSet<(String, String)>,
            out: &mut BTreeMap<String, String>,
        ) {
            let has = |of: &[T], name: &str| of.iter().any(|one| one.name() == name);
            for was in a.iter().map(Entry::name).filter(|name| !has(b, name)) {
                let from = moved.iter().filter(|(from, _)| *from == module_of(was));
                let mut now = from.map(|(_, to)| format!("{to}{}", own_name(was)));
                if let Some(now) = now.find(|now| has(b, now) && !has(a, now)) {
                    out.insert(was.to_string(), now);
                }
            }
        }
        let mut names = BTreeMap::new();
        by_was(&before.effects, &after.effects, &mut names);
        by_was(&before.state, &after.state, &mut names);
        by_was(&before.enums, &after.enums, &mut names);
        by_was(&before.fields, &after.fields, &mut names);
        // A field's record has the names, and its own is the same.
        let records: Vec<(String, String)> = (before.fields.iter())
            .filter_map(|field| Some((record_of(&field.name), record_of(names.get(&field.name)?))))
            .map(|(was, now)| (was.to_string(), now.to_string()))
            .collect();
        names.extend(records);
        let moved: BTreeSet<(String, String)> = (names.iter())
            .filter(|(was, now)| own_name(was) == own_name(now))
            .map(|(was, now)| (module_of(was).to_string(), module_of(now).to_string()))
            .collect();
        by_module(&before.pures, &after.pures, &moved, &mut names);
        by_module(&before.flows, &after.flows, &moved, &mut names);
        by_module(&before.views, &after.views, &moved, &mut names);
        by_module(&before.screens, &after.screens, &moved, &mut names);
        Names(names)
    }

    // The name a declaration of the program before has now.
    fn name<'n>(&'n self, was: &'n str) -> &'n str {
        self.0.get(was).map_or(was, String::as_str)
    }

    // A text of the map before, with each declaration under the name it has now: a line that says the same of one that
    // was renamed did not change.
    fn now(&self, text: &str) -> String {
        if self.0.is_empty() {
            return text.to_string();
        }
        let of_name = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(start) = rest.find(of_name) {
            let end = rest[start..].find(|c| !of_name(c)).map_or(rest.len(), |len| start + len);
            out.push_str(&rest[..start]);
            out.push_str(&self.path(&rest[start..end]));
            rest = &rest[end..];
        }
        out + rest
    }

    // A name with what is read of it, `orders.line.length`: the longest part that is a declaration's.
    fn path(&self, path: &str) -> String {
        let mut ends = std::iter::once(path.len()).chain(path.rmatch_indices('.').map(|(at, _)| at));
        let found = ends.find_map(|end| Some((end, self.0.get(&path[..end])?)));
        found.map_or_else(|| path.to_string(), |(end, now)| format!("{now}{}", &path[end..]))
    }
}

// The module of a name with the dot after it, and nothing of one of the program's own file.
fn module_of(name: &str) -> &str {
    &name[..name.len() - own_name(name).len()]
}

fn record_of(field: &str) -> &str {
    field.rsplit_once('.').expect("the field of a record").0
}

// Each entry of the second list with the one of the first that it was; and those of the first that no entry is any more.
fn pairs<'e, T: Entry>(names: &Names, [a, b]: [&'e [T]; 2]) -> (Vec<(Option<&'e T>, &'e T)>, Vec<&'e T>) {
    let was = |item: &T| a.iter().find(|one| names.name(one.name()) == item.name());
    let gone = a.iter().filter(|one| !b.iter().any(|item| item.name() == names.name(one.name())));
    (b.iter().map(|item| (was(item), item)).collect(), gone.collect())
}

fn compare<T: Entry>(
    out: &mut Vec<String>,
    of: &Names,
    kind: &str,
    lists: [&[T]; 2],
    names: &[&str],
    new: impl Fn(&T) -> String,
    lines: impl Fn(&T) -> Vec<String>,
) {
    let (pairs, gone) = pairs(of, lists);
    for (was, item) in pairs {
        let Some(was) = was else {
            out.push(format!("+ {kind} {}{}", item.name(), new(item)));
            continue;
        };
        let renamed = (was.name() != item.name()).then(|| format!("was called {}", was.name()));
        let old: Vec<String> = lines(was).iter().map(|line| of.now(line)).collect();
        let said = renamed.into_iter().chain(changed(of, was, item, names)).chain(changed_lines(&old, &lines(item)));
        out.extend(said.map(|said| format!("~ {kind} {}: {said}", item.name())));
    }
    out.extend(gone.into_iter().map(|was| format!("- {kind} {}", was.name())));
}

// What is another between the fields of two entries, each a sentence that starts with the field.
fn changed<T: Entry>(of: &Names, was: &T, item: &T, names: &[&str]) -> Vec<String> {
    let field = |entry: &T, name: &str| {
        entry.fields().into_iter().find(|(held, _)| *held == name).map_or(Val::Missing, |(_, val)| val)
    };
    let mut out = Vec::new();
    for name in names {
        let old = match field(was, name) {
            Val::Text(text) => Val::Text(of.now(&text)),
            Val::List(texts) => Val::List(texts.iter().map(|text| of.now(text)).collect()),
            other => other,
        };
        match (old, field(item, name)) {
            (old, now) if old == now => {}
            (Val::List(old), Val::List(now)) => {
                let (gone, new) = (others(&old, &now), others(&now, &old));
                if gone.is_empty() && new.is_empty() {
                    out.push(format!("{name} in another order, {}", now.join(", ")));
                }
                out.extend(gone.into_iter().map(|v| format!("{name} - {v}")));
                out.extend(new.into_iter().map(|v| format!("{name} + {v}")));
            }
            (old, now) => out.push(format!("{name} was {}, is {}", old.shown(), now.shown())),
        }
    }
    out
}

// Those of a list that another does not hold, as many times as it holds them less.
fn others(of: &[String], than: &[String]) -> Vec<String> {
    let mut left: Vec<&String> = than.iter().collect();
    let other = |one: &&String| match left.iter().position(|held| held == one) {
        Some(at) => {
            left.swap_remove(at);
            false
        }
        None => true,
    };
    of.iter().filter(other).cloned().collect()
}

// What is another between the lines of two bodies: each line that went and each that came, or that they are in another
// order.
fn changed_lines(old: &[String], now: &[String]) -> Vec<String> {
    if old == now {
        return Vec::new();
    }
    let said = |lines: &[String]| -> Vec<String> {
        lines
            .iter()
            .map(|line| line.trim())
            .filter(|line| line.contains(char::is_alphanumeric))
            .map(str::to_string)
            .collect()
    };
    let (old, now) = (said(old), said(now));
    let (gone, new) = (others(&old, &now), others(&now, &old));
    if gone.is_empty() && new.is_empty() {
        return vec!["the same lines in another order".into()];
    }
    if gone.len() + new.len() > LINES {
        return vec![format!("{} of its lines are gone and {} are new, so read it whole", gone.len(), new.len())];
    }
    let gone = gone.into_iter().map(|line| format!("- {line}"));
    gone.chain(new.into_iter().map(|line| format!("+ {line}"))).collect()
}

// The fields of the records, those of one record that changed alike in one line: what a flow or a view comes to show is
// so of each field that it shows.
fn fields(out: &mut Vec<String>, names: &Names, before: &[FieldMap], after: &[FieldMap]) {
    let (pairs, gone) = pairs(names, [before, after]);
    let mut alike: Vec<(char, String, String, Vec<String>)> = Vec::new();
    let mut add = |sign: char, field: &FieldMap, said: String| {
        let (of, own) = (record_of(&field.name).to_string(), own_name(&field.name).to_string());
        match alike.iter_mut().find(|(s, r, what, _)| *s == sign && *r == of && *what == said) {
            Some((.., names)) => names.push(own),
            None => alike.push((sign, of, said, vec![own])),
        }
    };
    for (was, item) in pairs {
        let Some(was) = was else {
            let whose = item.personal.as_ref().map(|whose| format!(", personal data of {whose}")).unwrap_or_default();
            let seen = if item.seen.is_empty() {
                "no window sees it".into()
            } else {
                format!("seen by {}", item.seen.join("; "))
            };
            add('+', item, format!("{whose}: {seen}"));
            continue;
        };
        let (old, now) = (record_of(&was.name), record_of(&item.name));
        if old != now {
            add('~', item, format!(": was of {old}"));
        }
        for said in changed(names, was, item, &["type", "personal", "kept", "seen"]) {
            add('~', item, format!(": {said}"));
        }
    }
    for was in gone {
        add('-', was, String::new());
    }
    out.extend(alike.into_iter().map(|(sign, of, said, names)| match &names[..] {
        [one] => format!("{sign} field {of}.{one}{said}"),
        _ => format!("{sign} fields {} of {of}{said}", names.join(", ")),
    }));
}
