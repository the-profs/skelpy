//! A step of a migration that says only what changed, `migrate Job 1 -> 2 { urgent: false }`: the other fields are as
//! they were. They are written here as the program would write them, `Job { id: id, title: title, urgent: false }`, from
//! the last step, which makes the record as it is declared, to the first, which reads each from the log as the kind the
//! record says it is. So each rule that reads a step reads one that says every field, and so does the hash a log keeps.

use super::names::declared_name;
use super::walk::free_names;
use crate::errors::CompileError;
use crate::errors::suggest::nearest;
use crate::syntax::ast::{Expr, ExprKind, Field, FieldValue, Item, ItemKind, Migrate, Param};
use crate::text::starts_upper;
use std::collections::{BTreeSet, HashMap, HashSet};

// A field a row holds between two steps, with what the record declares of it when no step after says another: its kind
// is then the one it has in the log.
type Held = (String, Option<Field>);

/// Writes the fields that the steps of a file leave as they were.
pub(super) fn settle_steps(items: &mut [Item]) -> Vec<CompileError> {
    let mut found = Vec::new();
    let mut by_record: HashMap<String, Vec<usize>> = HashMap::new();
    for (at, item) in items.iter().enumerate() {
        if let ItemKind::Migrate(step) = &item.kind {
            by_record.entry(step.record.clone()).or_default().push(at);
        }
    }
    by_record.retain(|_, steps| steps.iter().any(|at| step_of(&items[*at]).rest));
    let names = names_of(items);
    let mut by_record: Vec<(String, Vec<usize>)> = by_record.into_iter().collect();
    by_record.sort();
    for (record, mut steps) in by_record {
        let declared = items.iter().find_map(|item| match &item.kind {
            ItemKind::Record(one) if one.name == record => Some(one.fields.clone()),
            _ => None,
        });
        let Some(declared) = declared else {
            if record.contains('.') || names.contains(&record) {
                found.extend(steps.iter().filter(|at| step_of(&items[**at]).rest).map(|at| {
                    CompileError::new(
                        items[*at].span.clone(),
                        format!("a step of {record} that says only what changed is written in the file of the record"),
                    )
                    .help(format!("write it beside record {record}, or say every field here, {record} {{ ... }}"))
                }));
            }
            continue;
        };
        steps.sort_by_key(|at| std::cmp::Reverse(step_of(&items[*at]).from));
        let mut held: Vec<Held> = declared.into_iter().map(|field| (field.name.clone(), Some(field))).collect();
        // The fields that the step after leaves as they were, with where it is and what it is called.
        let mut after: Option<(usize, Vec<String>)> = None;
        for (nth, at) in steps.into_iter().enumerate() {
            let made: Option<HashSet<String>> = match &step_of(&items[at]).body.kind {
                ExprKind::Record { fields, .. } => Some(fields.iter().map(|field| field.name.clone()).collect()),
                _ => None,
            };
            if let (Some((later, left)), Some(made), false) = (&after, &made, step_of(&items[at]).rest) {
                found.extend(left.iter().filter(|name| !made.contains(*name)).map(|name| lacks(&items[*later], name)));
            }
            let ItemKind::Migrate(step) = &mut items[at].kind else { unreachable!("a step") };
            let left;
            (held, left) = before(step, held, nth == 0, &names);
            after = step.rest.then_some((at, left));
        }
    }
    found
}

fn step_of(item: &Item) -> &Migrate {
    let ItemKind::Migrate(step) = &item.kind else { unreachable!("a step") };
    step
}

// The names a file has of its own and from others, which a step reads as what they are and not as fields.
fn names_of(items: &[Item]) -> HashSet<String> {
    let brought = items.iter().flat_map(|item| match &item.kind {
        ItemKind::Import { names, .. } => names.iter().flatten().map(|one| one.as_.clone()).collect(),
        _ => Vec::new(),
    });
    items.iter().filter_map(|item| declared_name(&item.kind)).map(str::to_string).chain(brought).collect()
}

// What a row holds before a step, so that it holds this after it, and the fields the step leaves as they were, which
// are written into it, in the order the record declares them.
fn before(step: &mut Migrate, mut after: Vec<Held>, last: bool, names: &HashSet<String>) -> (Vec<Held>, Vec<String>) {
    let mut held: Vec<Held> = Vec::new();
    let mut left = Vec::new();
    let read = free_names(&step.body, &BTreeSet::new());
    let span = step.body.span.clone();
    let mut said = match &mut step.body.kind {
        ExprKind::Record { fields, .. } if step.rest => std::mem::take(fields),
        ExprKind::Record { fields, .. } => fields.clone(),
        _ => Vec::new(),
    };
    let mut made = Vec::new();
    // What the first step reads goes to the next, which may need it, unless the record is made here.
    let taken: Vec<String> =
        step.reads.iter().flatten().filter(|_| step.rest && !last).map(|p| p.name.clone()).collect();
    for name in &taken {
        if !after.iter().any(|(one, _)| one == name) {
            after.push((name.clone(), None));
        }
    }
    for (name, field) in after {
        // A name near one the step makes or reads is a slip of the step after, which is said there.
        let known = said.iter().map(|one| one.name.as_str()).chain(taken.iter().map(String::as_str));
        let slip = field.is_none() && !taken.contains(&name) && nearest(&name, known).is_some();
        if let Some(place) = said.iter().position(|one| one.name == name) {
            let one = said.remove(place);
            if matches!(&one.value.kind, ExprKind::Name(value) if *value == name) {
                held.push((name, field));
            }
            made.push(one);
        } else if step.rest && !slip {
            let value = Expr::new(span.clone(), ExprKind::Name(name.clone()));
            made.push(FieldValue { name: name.clone(), value, at: Some(span.clone()), copied: false });
            left.push(name.clone());
            held.push((name, field));
        }
    }
    made.append(&mut said);
    for name in read {
        if !starts_upper(&name) && !names.contains(&name) && !held.iter().any(|(one, _)| *one == name) {
            held.push((name, None));
        }
    }
    if !step.rest {
        return (held, left);
    }
    if let ExprKind::Record { fields, .. } = &mut step.body.kind {
        *fields = made;
    }
    if step.from == 1 {
        let reads = step.reads.get_or_insert_default();
        for (name, field) in held.iter().filter_map(|(name, field)| Some((name, field.as_ref()?))) {
            if !reads.iter().any(|param| param.name == *name) {
                let (name, ty, personal) = (name.clone(), field.ty.clone(), field.personal.clone());
                reads.push(Param { name, ty, span: span.clone(), personal, secret: false });
            }
        }
    }
    (held, left)
}

// A step that leaves a field as it was, where the step before it makes none.
fn lacks(item: &Item, name: &str) -> CompileError {
    let step = step_of(item);
    let reason = format!(
        "migrate {} {} -> {} leaves {name} as it was, and the step before it makes no {name}",
        step.record, step.from, step.to
    );
    CompileError::new(item.span.clone(), reason)
        .help(format!("say what it starts as, migrate {} {} -> {} {{ {name}: ... }}", step.record, step.from, step.to))
}

/// What the first step of a migration says it reads, without the fields that it leaves as they were.
pub(super) fn said(step: &Migrate) -> impl Iterator<Item = &Param> {
    let left = step.body.span.clone();
    step.reads.iter().flatten().filter(move |param| !step.rest || param.span != left)
}
