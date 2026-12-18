//! `skelpy why`: why a value is what it is. `why Home o.note` says through which flow, view, and `allow` a value reaches
//! a screen, which the compiler knows; `why orders[<id>].qty` says which events of the log made it, who called them, and
//! when. A person's value is never printed: the answer says that it changed, and not to what.

use crate::End;
use crate::args::Parsed;
use crate::check::{compiled, entry_of};
use crate::map::{field_owner, program_map, tied_readers};
use crate::surface::{open_to, screen_surface};
use skelpy_core::check::program::{Program, Relation};
use skelpy_core::check::walk::{each_ui, walk_expr};
use skelpy_core::log::why::why_history;
use skelpy_core::syntax::ast::{Expr, ExprKind, ForHead, UiKind};
use skelpy_core::syntax::show::show_written;
use skelpy_runtime::world::World;
use std::path::Path;

// The name of the program a person writes, `stock`, as the program holds it: itself, or a module's, `shop.stock`.
fn declared<'a>(names: impl Iterator<Item = &'a str>, written: &str) -> Option<&'a str> {
    let all: Vec<&str> = names.collect();
    let suffix = format!(".{written}");
    all.iter().find(|name| **name == written).or_else(|| all.iter().find(|name| name.ends_with(&suffix))).copied()
}

/// Through what a name a screen reads reaches its window: each step one line.
///
/// # Errors
/// A screen the program does not have, saying which it has.
pub fn why_reaches(prog: &Program, screen_name: &str, path: &str) -> Result<Vec<String>, String> {
    let Some(screen) = prog.screen(screen_name) else {
        let screens: Vec<&str> = prog.screens.keys().collect();
        return Err(format!("no screen is named {screen_name}; the screens are {}", screens.join(", ")));
    };
    let mut parts = path.split('.');
    let head = parts.next().unwrap_or("");
    let fields: Vec<&str> = parts.collect();
    let open = format!("screen {screen_name} is open {}", open_to(screen.allow.as_ref()));
    let mut row: Option<&ForHead> = None;
    each_ui(&screen.ui, &mut |node| {
        if let UiKind::For { head: found, .. } = &node.kind
            && found.item == head
            && row.is_none()
        {
            row = Some(found);
        }
    });
    if let Some(row) = row {
        if row.source.is_none() {
            return Ok(row_reaches(prog, row, &fields, open));
        }
        return Ok(vec![
            format!(
                "{head} is a row of presence: what the windows on the screen say of themselves, and nothing of the server's"
            ),
            open,
        ]);
    }
    let map = program_map(prog);
    let Some(surface) = screen_surface(prog, screen_name, &map) else { return Ok(Vec::new()) };
    let flow = declared(prog.flows.keys(), path);
    let shared = declared(prog.shared.keys(), head);
    let read = surface.reads.iter().find(|one| {
        one.name == path || Some(one.name.as_str()) == flow || shared.is_some_and(|shared| one.name == shared)
    });
    let Some(read) = read else {
        return Ok(vec![format!("{screen_name} reads no {path}, so no window of it receives it")]);
    };
    let what = match shared {
        Some(shared) if !fields.is_empty() => format!("{} of {shared}", fields.join(".")),
        _ => read.name.clone(),
    };
    Ok(vec![format!("{what}: {}", read.says), open])
}

fn row_reaches(prog: &Program, row: &ForHead, fields: &[&str], open: String) -> Vec<String> {
    let flow = prog.flow(&row.flow).expect("a flow the checker found");
    let view = prog.view(&flow.view).expect("a view the checker found");
    let record = prog.record(&view.of);
    let rows = match &flow.where_ {
        Some(condition) => format!("the rows of {} where {}", flow.collection, show_written(condition)),
        None => format!("every row of {}", flow.collection),
    };
    let mut out =
        vec![format!("{} is a row of flow {}: {rows}, at most {}, kept current", row.item, flow.name, flow.rows())];
    let to = open_to(view.allow.as_ref());
    let Some(name) = fields.first() else {
        out.push(format!("through view {}, open {to}, which shows {}", view.name, view.fields.join(", ")));
        out.push(open);
        return out;
    };
    if let Some(lookup) = view.lookups.iter().find(|one| one.name == *name) {
        out.push(format!(
            "{name} is a copy view {} reads from {}[{}].{}, which may be old; the view is open {to}",
            view.name, lookup.replica, lookup.key, lookup.field
        ));
        out.push(open);
        return out;
    }
    if !view.fields.iter().any(|one| one == name) {
        out.push(format!("view {} does not show {name}, so no window receives it", view.name));
        return out;
    }
    out.push(format!("view {} shows {name}, and is open {to}", view.name));
    for relation in relations_of(prog, view.allow.as_ref()) {
        let short = relation.name.rsplit('.').next().unwrap_or(&relation.name);
        out.push(format!(
            "{short} is a relation: a row of {} ties the person to the {} its {} names, and the window receives the row again when such a row comes or goes",
            relation.collection, relation.record, relation.by
        ));
    }
    let found = record.and_then(|record| record.fields.iter().find(|one| one.name == *name));
    let owner = found.and_then(|found| field_owner(view, found));
    let tied = found.and_then(|found| tied_readers(prog, view, found));
    match (owner, tied) {
        (Some(owner), tied) => {
            let receive =
                tied.map_or_else(|| " receives".to_string(), |tied| format!(", and those of {tied}, receive"));
            out.push(format!(
                "{name} is personal data of {owner}: only the window of the person {owner} names{receive} it, and every other receives it sealed"
            ));
        }
        (None, Some(tied)) => {
            out.push(format!("only the windows of {tied} receive {name}, and every other receives it sealed"));
        }
        (None, None) => {}
    }
    out.push(open);
    out
}

// The relations a condition reads, each once, in the order it reads them.
fn relations_of<'p>(prog: &'p Program, expr: Option<&Expr>) -> Vec<&'p Relation> {
    let mut found: Vec<&Relation> = Vec::new();
    if let Some(expr) = expr {
        walk_expr(expr, &mut |e| {
            if let ExprKind::Related { relation, .. } = &e.kind
                && let Some(one) = prog.relations.get(relation)
                && !found.iter().any(|seen| seen.name == one.name)
            {
                found.push(one);
            }
        });
    }
    found
}

/// Runs `skelpy why`: with a screen, how a name reaches it; without, which events of the log changed a value, who
/// called them, and when.
pub fn run(args: &Parsed) -> End {
    let sky = match entry_of(&args.pos[0]) {
        Ok(sky) => sky,
        Err(why) => return End::Failed(why),
    };
    let prog = match compiled(&sky, false) {
        Ok(prog) => std::sync::Arc::new(prog),
        Err(end) => return end,
    };
    if args.pos.len() == 3 {
        return match why_reaches(&prog, &args.pos[1], &args.pos[2]) {
            Ok(lines) => {
                println!("{}", lines.join("\n"));
                End::Code(0)
            }
            Err(why) => End::Failed(why),
        };
    }
    let log = format!("{sky}.log");
    if !Path::new(&log).exists() {
        return End::Failed(format!("{log} is not there: the program has no events yet"));
    }
    // Read as a server opens it, without its lock, also while a server holds it.
    let world = match World::reading(&prog, Path::new(&log)) {
        Ok(world) => world,
        Err(why) => return End::Failed(why.join("\n")),
    };
    let events = match world.history() {
        Ok(events) => events,
        Err(why) => return End::Failed(why),
    };
    match why_history(&prog, &events, &args.pos[1], &world.named()) {
        Ok(lines) => {
            println!("{}", lines.join("\n"));
            End::Code(0)
        }
        Err(why) => End::Failed(why),
    }
}
