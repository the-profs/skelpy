//! What a program decides of what its windows hold (docs/spec/protocols.md, "Versions"): the state as it starts and as a
//! log is read into it, the rows of each flow and what a view shows of them, and each screen. Two programs of which this
//! says the same send a window the same of one log, so what a window holds of one is good for the other; what an effect
//! does, a job, a gate, or a test is in none of it. Each declaration is taken apart whole, so one that is given a new part
//! does not compile here until it is said whether the part is one.

use super::program::Program;
use crate::syntax::ast::{Enum, Expr, Field, Flow, ItemKind, Migrate, Param, Pure, Record, Screen, Shared};
use crate::syntax::ast::{Stmt, StmtKind, View, WasName};
use crate::syntax::show::{quoted, show_expr, show_kinds, show_param, show_said, show_type};
use crate::value::codec;
use crate::wire::ui_value;
use std::fmt::Write as _;

fn params(params: &[Param]) -> String {
    params.iter().map(show_param).collect::<Vec<_>>().join(", ")
}

fn maybe(expr: Option<&Expr>) -> String {
    expr.map(show_expr).unwrap_or_default()
}

fn was(names: Option<&Vec<WasName>>) -> String {
    names.into_iter().flatten().map(|was| was.name.as_str()).collect::<Vec<_>>().join(", ")
}

fn field(field: &Field) -> String {
    let Field { name, ty, personal, purposes: _, keep, implicit, span: _ } = field;
    format!("{name}: {} {personal:?} {keep:?} {implicit}", show_type(ty))
}

// The start of a name a screen keeps.
fn start(stmt: &Stmt) -> String {
    match &stmt.kind {
        StmtKind::Local { name, ty, expr } => format!("local {name}{} = {}", show_said(ty.as_ref()), show_expr(expr)),
        StmtKind::Presence { name, ty, expr, across } => {
            format!("presence {name}{} = {} {across}", show_said(ty.as_ref()), show_expr(expr))
        }
        _ => String::new(),
    }
}

// A screen, whose nodes are written as a window is sent them: the own values of its components are in them.
fn screen(screen: &Screen) -> String {
    let Screen { name, params: takes, sees, allow, locals, presence, own: _, ui, home, was: known, outside } = screen;
    let nodes = codec::encode(&ui_value(ui)).unwrap_or_default();
    let kept: Vec<String> = locals.iter().chain(presence).map(start).collect();
    format!(
        "screen {name}({}) {sees:?} {} {home} {outside} was {} {} {}",
        params(takes),
        maybe(allow.as_ref()),
        was(known.as_ref()),
        kept.join("; "),
        crate::hash::sha256_hex(nodes)
    )
}

/// What a program decides of what its windows hold, as a text: a line for each declaration that does.
#[must_use]
pub fn decided(prog: &Program) -> String {
    let mut out = String::new();
    for item in &prog.items {
        let line = match &item.kind {
            ItemKind::Shared(Shared { name, ty, init, replica_of, was: known }) => format!(
                "shared {name}: {} = {} {replica_of:?} was {}",
                ty.as_ref().map(show_type).unwrap_or_default(),
                show_expr(init),
                was(known.as_ref())
            ),
            ItemKind::Record(Record { name, kinds, of, fields, was: known }) => format!(
                "record {name}{} of {of:?} {{ {} }} was {}",
                show_kinds(kinds),
                fields.iter().map(field).collect::<Vec<_>>().join(", "),
                was(known.as_ref())
            ),
            ItemKind::Enum(Enum { name, kinds, tags, was: known }) => {
                format!("enum {name}{} {tags:?} was {}", show_kinds(kinds), was(known.as_ref()))
            }
            ItemKind::Migrate(Migrate { record, from, to, reads, body, rest: _ }) => format!(
                "migrate {record} {from} -> {to} ({}) {}",
                params(reads.as_deref().unwrap_or_default()),
                show_expr(body)
            ),
            ItemKind::View(View { name, of, fields, lookups, owned, allow, purposes: _ }) => {
                let read: Vec<[&str; 4]> =
                    lookups.iter().map(|one| [&*one.name, &*one.replica, &*one.key, &*one.field]).collect();
                let theirs: Vec<(&str, &str, Option<&str>)> =
                    owned.iter().map(|one| (&*one.name, &*one.to, one.relation.as_deref())).collect();
                let fields: Vec<&str> = fields.iter().map(|field| &*field.name).collect();
                format!("view {name}({}) {fields:?} {read:?} {theirs:?} {}", show_type(of), maybe(allow.as_ref()))
            }
            ItemKind::Pure(Pure { name, kinds, params: takes, ret, body, purposes: _, declassify_rows: _ }) => {
                let kinds = show_kinds(kinds);
                format!("pure {name}{kinds}({}) -> {} {}", params(takes), show_type(ret), show_expr(body))
            }
            ItemKind::Flow(flow) => {
                let Flow { name, collection, params: takes, view, limit: _, from_end, where_, sort, desc } = flow;
                let sort = sort.as_ref().map(|by| &by.name);
                format!(
                    "flow {name}({collection}, {}) as {view} {} {from_end} {} {sort:?} {desc}",
                    params(takes),
                    flow.rows(),
                    maybe(where_.as_ref())
                )
            }
            ItemKind::Tenant { record, members } => format!("tenant {record} {members}"),
            ItemKind::Relation { name, record, collection, by, across } => {
                format!("relation {name} {record} {collection} {by} {across}")
            }
            ItemKind::Screen(one) => screen(one),
            // What changes the state, and what is asked and sent elsewhere, is known by the commits it makes. The texts
            // of a view and its look are sent and loaded anew, and a component is in the screens that show it.
            // An interface is in what the pures of its implementations are, each a pure of the program.
            ItemKind::Interface(_)
            | ItemKind::Implement(_)
            | ItemKind::Versioned(_)
            | ItemKind::Effect(_)
            | ItemKind::Every(_)
            | ItemKind::Gate(_)
            | ItemKind::Message(_)
            | ItemKind::Secret(_)
            | ItemKind::Purpose(_)
            | ItemKind::Retired(_)
            | ItemKind::LogKeep(_)
            | ItemKind::Invariant(_)
            | ItemKind::Test(_)
            | ItemKind::Component(_)
            | ItemKind::OldScreen(_)
            | ItemKind::OldComponent { .. }
            | ItemKind::Asset { .. }
            | ItemKind::Widget(_)
            | ItemKind::Sheet { .. }
            | ItemKind::Texts { .. }
            | ItemKind::Use { .. }
            | ItemKind::Import { .. } => continue,
        };
        let _ = writeln!(out, "{}", quoted(&line));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::decided;
    use crate::check::compile::compile;
    use crate::syntax::parser::parse;

    const SOURCE: &str = "record Item {
  id: Id
  title: Text
}
view Row(Item) {
  allow anyone
  id
  title
}
shared items: List[Item] = []
shared stock = 5
pure low(n: Int) -> Bool { n < 3 }
flow all(items) as Row limit 10 sort title
effect buy() {
  allow anyone
  stock <- stock - 1
}
";

    fn of(source: &str) -> String {
        decided(&compile(parse(source, None).expect("it parses")).expect("it compiles"))
    }

    #[test]
    fn it_is_the_same_while_nothing_that_decides_what_a_window_holds_changes() {
        let was = of(SOURCE);
        assert_eq!(of(SOURCE), was);
        assert_eq!(of(&format!("// a line above\n{SOURCE}")), was);
        assert_eq!(of(&SOURCE.replace("stock - 1", "stock - 2")), was);
        for (from, to) in [
            ("sort title", "sort title desc"),
            ("limit 10", "limit 11"),
            ("limit 10 sort", "limit 10 where title == \"a\" sort"),
            ("  allow anyone\n  id\n", "  allow caller == operator\n  id\n"),
            ("  id\n  title\n}\nshared", "  title\n}\nshared"),
            ("stock = 5", "stock = 7"),
            ("n < 3", "n < 4"),
        ] {
            let changed = SOURCE.replace(from, to);
            assert_ne!(changed, SOURCE, "{from}");
            assert_ne!(of(&changed), was, "{to}");
        }
    }
}
