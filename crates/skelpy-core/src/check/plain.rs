//! The tags of a checked program, each by its own name. While a program is checked, a tag that shares its name with
//! another of its file is told apart by its enum, `Token.If`. In the program that runs, and in what it writes, it is
//! `If`: a value is always one of a kind that is known, and a tag of another enum that a file declares later does not
//! change what the log holds.

use super::program::Program;
use super::walk::{each_stmt_mut, line_shapes_mut, shapes_mut, walk_expr_mut, walk_item_mut};
use crate::syntax::ast::{self, Expr, ExprKind, ItemKind, Pattern, Shape, ShapeKind, Stmt};
use crate::text::own_name;
use crate::value::json::JSON;
use std::collections::HashMap;

/// The own name of a tag of an enum in the whole program: `tokens.If`, of the tag `tokens.Token.If`. One of `Json` is
/// told from those of the program by its enum always, `Json.Text`.
#[must_use]
pub fn plain_tag(of: &str, tag: &str) -> String {
    if of == JSON {
        return format!("{JSON}.{}", own_name(tag));
    }
    format!("{}{}", &of[..of.len() - own_name(of).len()], own_name(tag))
}

/// Gives each tag of a checked program its own name.
pub fn plain_tags(prog: &mut Program) {
    let mut plain: HashMap<String, String> = HashMap::new();
    for at in prog.enums.values() {
        let ItemKind::Enum(one) = &mut prog.items[*at].kind else { continue };
        for ast::Tag { name, .. } in &mut one.tags {
            let own = plain_tag(&one.name, name);
            if own != *name {
                plain.insert(std::mem::replace(name, own.clone()), own);
            }
        }
    }
    if plain.is_empty() {
        return;
    }
    let tags = std::mem::take(&mut prog.tags);
    for (tag, of) in tags.iter() {
        prog.tags.insert(plain.get(tag).map_or(tag, String::as_str), of.clone());
    }
    for item in &mut prog.items {
        if let ItemKind::Effect(ast::Effect { body, .. }) | ItemKind::Test(ast::Test { body, .. }) = &mut item.kind {
            in_lines(&plain, body);
        }
        walk_item_mut(item, &mut |e| in_expr(&plain, e));
    }
    for total in prog.totals.values_mut() {
        walk_expr_mut(&mut total.expr, &mut |e| in_expr(&plain, e));
    }
}

// A name of a tag that has another of its own.
fn named(plain: &HashMap<String, String>, name: &mut String) {
    if let Some(own) = plain.get(name) {
        name.clone_from(own);
    }
}

fn in_expr(plain: &HashMap<String, String>, e: &mut Expr) {
    match &mut e.kind {
        ExprKind::Name(name) | ExprKind::Tag { name, .. } | ExprKind::Is { pattern: Pattern::Tag(name, _), .. } => {
            named(plain, name);
        }
        ExprKind::Related { roles: Some(roles), .. } => roles.iter_mut().for_each(|role| named(plain, role)),
        ExprKind::Block(lines) => in_lines(plain, lines),
        _ => {}
    }
    for shape in shapes_mut(e) {
        in_shape(plain, shape);
    }
}

// The tags that the shapes of some lines name, which the map of the program shows.
fn in_lines(plain: &HashMap<String, String>, lines: &mut [Stmt]) {
    each_stmt_mut(lines, &mut |line| line_shapes_mut(line).into_iter().for_each(|shape| in_shape(plain, shape)));
}

fn in_shape(plain: &HashMap<String, String>, shape: &mut Shape) {
    if let ShapeKind::Tag(name, _) = &mut shape.kind {
        named(plain, name);
    }
    shape.parts_mut().into_iter().for_each(|part| in_shape(plain, part));
}
