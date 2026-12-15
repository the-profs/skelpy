//! The versions of the records: each `migrate` steps a record from one version to the next, from 1.

use super::program::Program;
use crate::errors::{Result, fail};
use crate::syntax::ast::ItemKind;

/// Checks the migrations of each record, and keeps the version each record is at.
///
/// # Errors
///
/// A migration of a record that is not one, or one that does not step from the version before it to the next.
pub fn check_migrates(prog: &mut Program) -> Result<()> {
    let mut by_record: Vec<(String, Vec<usize>)> = Vec::new();
    for &at in &prog.migrates {
        let ItemKind::Migrate(step) = &prog.items[at].kind else { continue };
        match by_record.iter_mut().find(|(name, _)| *name == step.record) {
            Some((_, steps)) => steps.push(at),
            None => by_record.push((step.record.clone(), vec![at])),
        }
    }
    let names: Vec<String> = prog.records.keys().map(str::to_string).collect();
    for name in names {
        prog.version.insert(name, 1);
    }
    for (name, mut steps) in by_record {
        if !prog.records.contains(&name) {
            return fail(prog.span(steps[0]), format!("unknown record {name}"));
        }
        let step_of = |at: usize| match &prog.items[at].kind {
            ItemKind::Migrate(step) => (step.from, step.to),
            _ => unreachable!(),
        };
        steps.sort_by_key(|at| step_of(*at).0);
        let mut expect = 1;
        for at in steps {
            let (from, to) = step_of(at);
            if from != expect || to != from + 1 {
                return fail(prog.span(at), format!("migrate {name} must step from {expect} to {}", expect + 1));
            }
            expect = to;
        }
        prog.version.insert(name, expect);
    }
    Ok(())
}
