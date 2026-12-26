//! What an effect may fail with, `-> Result[T, Reason]`, and a page that calls it: the `err` it gives reaches the window,
//! which reads it as `refusal store`, and what is of a kind of the program's no one but the page can put in words.

use super::personal::carries;
use super::program::Program;
use super::walk::{each_ui, ui_actions, walk_ui};
use crate::errors::{Result, fail_help};
use crate::syntax::ast::{Action, ExprKind, SType};
use crate::syntax::show::{show_type, written_name};
use std::collections::HashSet;

/// Checks that each screen says why an effect it calls may fail, and is told nothing of a person's by it. Checked once
/// the kinds are known.
///
/// # Errors
///
/// The first refusal of the screen that holds what is personal, or the first call whose `err` it reads nowhere.
pub fn check_refusals(prog: &Program, screen: &str) -> Result<()> {
    let ui = &prog.screen(screen).expect("a screen").ui;
    let mut said: HashSet<&str> = HashSet::new();
    let mut wrong = Ok(());
    walk_ui(ui, &mut |e| {
        let ExprKind::Refusal { name, .. } = &e.kind else { return };
        said.insert(name);
        if wrong.is_ok() && carries(prog, e) {
            wrong = fail_help(
                &e.span,
                "a personal value cannot be given to a window by err",
                "say what is wrong without the value, which its person's window reads in a view",
            );
        }
    });
    each_ui(ui, &mut |node| {
        for action in ui_actions(node) {
            let Action::Call { name, span, .. } = action else { continue };
            let Some(why) = prog.gives.get(name).filter(|gives| gives.name == "Result").and_then(|of| of.args.get(1))
            else {
                continue;
            };
            // A text is said by the window, as what a `reject` says is.
            if wrong.is_ok() && why.name != "Text" && !said.contains(name.as_str()) {
                let effect = written_name(name);
                wrong = fail_help(
                    span,
                    format!(
                        "{effect} may give err, which holds {}, and nothing in {} says why",
                        show_type(why),
                        written_name(screen)
                    ),
                    format!(
                        "say it in the view: <p s-if=\"refusal {effect} is some(why)\" role=\"alert\">{}</p>",
                        words(prog, why)
                    ),
                );
            }
        }
    });
    wrong
}

// The hole of a page that says why, to be written on: a case for each tag of an enum of few, or the value itself.
fn words(prog: &Program, why: &SType) -> String {
    let Some(one) = prog.enum_of(&why.name).filter(|one| one.tags.len() <= 4) else { return "{why}".into() };
    let cases: Vec<String> = one
        .tags
        .iter()
        .map(|tag| {
            let held = vec!["_"; tag.holds.len()].join(", ");
            let name = written_name(&tag.name);
            if held.is_empty() { format!("{name} -> \"...\"") } else { format!("{name}({held}) -> \"...\"") }
        })
        .collect();
    format!("{{match why {{ {} }}}}", cases.join(", "))
}
