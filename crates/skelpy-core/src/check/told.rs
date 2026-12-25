//! What a window tells the server of what its screen keeps for it (docs/design/foundation.md, "Sessions"). The value of
//! a `local` is the window's: the server is told it as it changes only where it reads it, to work out rows or a total,
//! to choose the texts of a language, or to close a dialog on `back`; and a `presence` is for the others to see.

use super::draws::{Around, Draws};
use super::program::Program;
use super::pure::read_by_pures;
use super::walk::{free_names, inner_uis};
use crate::syntax::ast::{Expr, ExprKind, Screen, StmtKind, Ui, UiKind};
use crate::syntax::show::written_name;
use std::collections::BTreeSet;

/// The names a screen keeps for its window that the window tells the server as they change, in the order it keeps them.
#[must_use]
pub fn told<'p>(prog: &'p Program, screen: &'p Screen) -> Vec<&'p str> {
    let mut read: BTreeSet<String> = BTreeSet::new();
    let mut reads = |e: &Expr| {
        read.extend(free_names(e, &BTreeSet::new()));
        read.extend(read_by_pures(prog, e).into_iter().map(str::to_string));
    };
    for draw in &Draws::of(&screen.ui).list {
        for arg in draw.args {
            reads(arg);
        }
        for one in &draw.around {
            match one {
                Around::Items { source: e, .. } | Around::Found { cond: e, .. } => reads(e),
                Around::Rows { .. } => {}
            }
        }
    }
    prog.totals.values().filter(|total| total.screen == screen.name).for_each(|total| reads(&total.expr));
    let (layers, language) = (layers(screen), language(prog, screen));
    let Some(kept) = prog.windows.get(&screen.name) else { return Vec::new() };
    let is_read = |name: &str| read.contains(name) || layers.contains(&name) || language == Some(name);
    kept.iter().filter(|(name, window)| window.presence || is_read(name)).map(|(name, _)| name).collect()
}

/// The `local` that says the language a screen's texts are in, when it has one.
#[must_use]
pub fn language<'p>(prog: &'p Program, screen: &Screen) -> Option<&'p str> {
    if prog.texts.is_empty() {
        return None;
    }
    let mut kept = prog.windows.get(&screen.name)?.iter();
    kept.find(|(name, window)| !window.presence && written_name(name) == "language").map(|(name, _)| name)
}

/// The `local`s that each show a dialog of the screen, those of a dialog inside another after its own: `back` closes the
/// last that is open, by setting it to false, before it goes back.
#[must_use]
pub fn layers(screen: &Screen) -> Vec<&str> {
    fn walk<'u>(screen: &Screen, nodes: &'u [Ui], shows: Option<&'u str>, found: &mut Vec<&'u str>) {
        for node in nodes {
            if let UiKind::If { cond, then, els } = &node.kind {
                let own = match &cond.kind {
                    ExprKind::Name(name) if is_local(screen, name) => Some(name.as_str()),
                    _ => shows,
                };
                walk(screen, then, own, found);
                walk(screen, els, shows, found);
                continue;
            }
            let is_dialog = matches!(&node.kind, UiKind::El(el) if el.tag == "dialog");
            found.extend(shows.filter(|name| is_dialog && !found.contains(name)));
            // What a dialog holds is shown with it, and is a layer of its own only by a condition of its own.
            let inside = if is_dialog { None } else { shows };
            for inner in inner_uis(node) {
                walk(screen, inner, inside, found);
            }
        }
    }
    let mut found = Vec::new();
    walk(screen, &screen.ui, None, &mut found);
    found
}

fn is_local(screen: &Screen, name: &str) -> bool {
    screen.locals.iter().any(|stmt| matches!(&stmt.kind, StmtKind::Local { name: held, .. } if held == name))
}
