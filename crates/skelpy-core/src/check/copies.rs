//! A record written from another, `Order { ..order, total: 3 }`: each field it does not say is the other's. They are
//! written here as the program would write them, `id: order.id`, once every record is known, so each rule that reads
//! the fields a record is made of, whose each is and what it is kept for, reads these as the others.

use super::program::Program;
use super::walk::{each_ui_mut, renew, ui_exprs_mut, walk_expr_mut, walk_item_mut};
use crate::errors::{Found, Result};
use crate::syntax::ast::{Base, Expr, ExprKind, FieldValue, ItemKind};
use crate::syntax::show::show_expr;
use std::collections::HashMap;

/// Writes the fields that each record takes from another. One of a record that the program does not have is said where
/// its kind is read.
///
/// # Errors
///
/// Each record that takes no field from what it names.
pub(super) fn settle_copies(prog: &mut Program) -> Result<()> {
    let fields_of = |name: &str| prog.record(name).map(|of| of.fields.iter().map(|field| field.name.clone()).collect());
    let records: HashMap<String, Vec<String>> =
        prog.records.keys().filter_map(|name| Some((name.to_string(), fields_of(name)?))).collect();
    let mut found = Found::default();
    let mut settle = |e: &mut Expr| {
        let ExprKind::Record { name, fields, from } = &mut e.kind else { return };
        let Some(all) = records.get(name).filter(|_| from.is_some()) else { return };
        let of = from.take().expect("a record it is written from");
        let rest: Vec<&String> = all.iter().filter(|name| !fields.iter().any(|field| field.name == **name)).collect();
        if rest.is_empty() {
            found.err(
                &of.span,
                format!("..{} gives nothing, as each field of {name} is said", show_expr(&of)),
                Some("take it out".into()),
            );
        }
        fields.extend(rest.into_iter().map(|name| {
            let mut a = of.clone();
            renew(&mut a);
            let at = Some(of.span.clone());
            let kind =
                ExprKind::Field { a, name: name.clone(), at: at.clone(), rec: None, blank: None, base: Base::There };
            FieldValue { name: name.clone(), value: Expr::new(of.span.clone(), kind), at, copied: true }
        }));
    };
    for item in &mut prog.items {
        walk_item_mut(item, &mut settle);
        if let ItemKind::Component(component) = &mut item.kind {
            each_ui_mut(&mut component.ui, &mut |node| {
                for e in ui_exprs_mut(node) {
                    walk_expr_mut(e, &mut settle);
                }
            });
        }
    }
    found.settle()
}
