//! What is personal is a field of a record, and a value of a record that holds one carries it. The type checker writes
//! on each field it reads the record it is read from, so the passes here that read it run after it and ask the record.

use super::program::{Mode, Program, QueueNeed};
use super::walk::inner_blocks;
use crate::errors::{Result, fail, fail_help};
use crate::syntax::ast::{self, ExprKind, Owned, Step, Stmt, StmtKind};
use crate::syntax::show::show_type;

/// Whether the field `name` of the record `rec` is personal. Where the checker could not know the record (a value of
/// no known kind, as a field of an older record in a migrate), any record that declares a personal field of that name
/// counts, so that what is not known is taken as personal where that is the careful side.
#[must_use]
pub fn personal_access(prog: &Program, rec: Option<&str>, name: &str) -> bool {
    personal_of(prog, rec, name).unwrap_or_else(|| {
        prog.records.keys().any(|record| {
            prog.record(record)
                .expect("a record")
                .fields
                .iter()
                .any(|field| field.name == name && field.personal.is_some())
        })
    })
}

/// The same, none where the record is not known: a write is accepted into a personal field only when it is known to
/// be one.
#[must_use]
pub fn personal_of(prog: &Program, rec: Option<&str>, name: &str) -> Option<bool> {
    let record = prog.record(rec?)?;
    Some(record.fields.iter().any(|field| field.name == name && field.personal.is_some()))
}

/// What an effect holds of the people whose values it files, by the parameter or the name that names each: one person
/// at a time, so a `forget` of them waits for it.
#[must_use]
pub fn personal_locks(prog: &Program, effect: &ast::Effect) -> Vec<QueueNeed> {
    fn walk(stmts: &[Stmt], prog: &Program, needs: &mut Vec<QueueNeed>) {
        for stmt in stmts {
            if let StmtKind::Forget(subject) = &stmt.kind
                && let ExprKind::Name(n) = &subject.kind
            {
                needs.push(lock(n));
            }
            if let StmtKind::Write { path, expr, .. } = &stmt.kind {
                let index = path.steps.iter().find_map(|step| match step {
                    Step::Index(i) => Some(i),
                    Step::Field { .. } => None,
                });
                let field = path.steps.iter().find_map(|step| match step {
                    Step::Field { name, rec, .. } => Some((name, rec)),
                    Step::Index(_) => None,
                });
                let literal = match &expr.kind {
                    ExprKind::Record { name, .. } => prog.record(name),
                    _ => None,
                };
                let marked = field.is_some_and(|(name, rec)| personal_access(prog, rec.as_deref(), name))
                    || literal.is_some_and(|record| record.fields.iter().any(|field| field.personal.is_some()));
                if marked && let Some(ExprKind::Name(n)) = index.map(|index| &index.kind) {
                    needs.push(lock(n));
                }
            }
            for block in inner_blocks(stmt) {
                walk(block, prog, needs);
            }
        }
    }
    fn lock(param: &str) -> QueueNeed {
        QueueNeed {
            level: 1,
            key: format!("1:{param}"),
            name: param.to_string(),
            mode: Mode::Exclusive,
            param: Some(param.to_string()),
        }
    }
    let mut needs: Vec<QueueNeed> =
        effect.params.iter().filter_map(|param| param.personal.as_deref()).map(lock).collect();
    walk(&effect.body, prog, &mut needs);
    needs
}

/// Whom a field a view gives to some people reaches, as the program writes it: `author`, or `course.teachers`.
#[must_use]
pub fn show_owned(owned: &Owned) -> String {
    match &owned.relation {
        Some(relation) => format!("{}.{}", owned.to, relation.rsplit('.').next().unwrap_or(relation)),
        None => owned.to.clone(),
    }
}

/// `note to author` in a view: the field reaches the window of the person the row's `author` names, and every other
/// window receives it empty, so a screen reads it as an Option. A personal field already reaches only its subject.
///
/// # Errors
///
/// The first field that names no one, or that would reach someone without a purpose.
pub fn check_owned(prog: &Program, view: &ast::View) -> Result<()> {
    let Some(record) = prog.record(&view.of) else { return Ok(()) };
    for owned in &view.owned {
        let Some(found) = record.fields.iter().find(|field| field.name == owned.name) else { continue };
        let span = &owned.span;
        let Some(to) = record.fields.iter().find(|field| field.name == owned.to) else {
            return fail(span, format!("{} is not a field of {}", owned.to, record.name));
        };
        if let Some(relation) = &owned.relation {
            let of = prog.relations.get(relation).map_or("row", |relation| relation.record.as_str());
            if to.ty.name != "Id" {
                return fail(
                    span,
                    format!(
                        "{} reaches the people {} names, and {} is {}, not the Id of a {of}",
                        owned.name,
                        show_owned(owned),
                        owned.to,
                        show_type(&to.ty)
                    ),
                );
            }
        } else {
            if to.ty.name != "Id" {
                return fail(
                    span,
                    format!(
                        "{} reaches the window of the person {} names, an Id, and {} is {}",
                        owned.name,
                        owned.to,
                        owned.to,
                        show_type(&to.ty)
                    ),
                );
            }
            if owned.to == owned.name {
                return fail(
                    span,
                    format!("{} names the person it reaches, and is not hidden from the others", owned.name),
                );
            }
            if found.personal.as_deref() == Some(owned.to.as_str()) {
                return fail_help(
                    span,
                    format!("{} is personal, and reaches only the window of {} already", owned.name, owned.to),
                    owned.name.clone(),
                );
            }
        }
        // A person's value shown to someone else is shown for a reason, which the record of processing names with them;
        // the view says it, as each use of the field does.
        if let Some(subject) = &found.personal
            && found.purposes.as_ref().is_none_or(Vec::is_empty)
        {
            let whom = if owned.relation.is_some() {
                format!("the people {} names", show_owned(owned))
            } else {
                format!("the person {} names", owned.to)
            };
            return fail_help(
                span,
                format!(
                    "{} is personal data of {subject}, and is shown to {whom} only for a purpose it is kept for",
                    owned.name
                ),
                format!(
                    "personal {} of {subject}: {} for teaching, and view {}({}) for teaching",
                    owned.name,
                    show_type(&found.ty),
                    view.name,
                    view.of
                ),
            );
        }
    }
    Ok(())
}
