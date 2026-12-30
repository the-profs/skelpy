//! `skelpy why`: why a value is what it is. `why Home o.note` says through which flow, view, and `allow` a value reaches
//! a screen, which the compiler knows; `why orders[<id>].qty` says which events of the log made it, who called them, and
//! when. A person's value is never printed: the answer says that it changed, and not to what.

use crate::End;
use crate::args::Parsed;
use crate::map::program_map;
use crate::operate::read_logs;
use crate::reaches::{field_owner, tied_readers};
use crate::site::Site;
use crate::surface::{open_to, screen_surface};
use skelpy_core::check::given::Said;
use skelpy_core::check::program::{Program, Relation};
use skelpy_core::check::walk::{each_ui, walk_expr, walk_ui};
use skelpy_core::log::why::{declared, declared_start, held_field};
use skelpy_core::ordered::Ordered;
use skelpy_core::syntax::ast::{Expr, ExprKind, ForHead, PartName, SType, Screen, StmtKind, UiKind, is_named};
use skelpy_core::syntax::show::{is_held, show_names, show_written, written_name};
use skelpy_core::text::own_name;
use skelpy_core::value::json::Json;
use std::iter;

/// Through what a name a screen reads reaches its window: each step one line. A name is what it is in the screen's file:
/// one of its own, or of the program, which it may also write through the program's file, `app.recent`. `file` is that
/// file, or its log.
///
/// # Errors
/// A screen the program does not have, saying which it has.
pub fn why_reaches(prog: &Program, file: &str, screen_name: &str, path: &str) -> Result<Vec<String>, String> {
    let Some(screen) = prog.screen(screen_name) else {
        let screens: Vec<&str> = prog.screens.keys().collect();
        return Err(format!("no screen is named {screen_name}; the screens are {}", screens.join(", ")));
    };
    let entry = file.rsplit(['/', '\\']).next().and_then(|name| name.split(".sky").next()).unwrap_or_default();
    let of_program = path.strip_prefix(entry).and_then(|rest| rest.strip_prefix('.'));
    let mut parts = of_program.unwrap_or(path).split('.').map(str::to_string);
    let mut read = Path { name: parts.next().unwrap_or_default(), steps: parts.collect() };
    let written = read.name.clone();
    if of_program.is_none()
        && let Some(name) = own_named(prog, screen, &written)
    {
        read.name = name;
    }
    let open = format!("screen {screen_name} is open {}", open_to(screen.allow.as_ref()));
    let mut out = Vec::new();
    // What a name is found in is what reaches the window: `row` of `for row in page.rows` is one of `page.rows`. What a
    // shape holds between its parts has a name that no program writes, and is gone past: `within` is the steps in it.
    let (mut name, mut within) = (written, Vec::new());
    while let Some(bound) = bound(screen, &read.name) {
        read.steps.splice(0..0, bound.steps);
        let of = match bound.by {
            By::Flow(row) => {
                out.extend(row_reaches(prog, row, &read.steps, open));
                return Ok(out);
            }
            By::Loop(of) if says_presence(of) => {
                out.push(format!(
                    "{name} is a row of presence: what the windows on the screen say of themselves, and nothing of the server's"
                ));
                out.push(open);
                return Ok(out);
            }
            By::Loop(of) | By::Test(of) => of,
        };
        let Some(mut from) = path_of(of).filter(|from| from.name != read.name) else {
            out.push(format!("{name} is worked out in the window from {}", show_written(of)));
            out.push(open);
            return Ok(out);
        };
        read = Path { name: from.name.clone(), steps: [from.steps.as_slice(), &read.steps].concat() };
        from.steps.append(&mut within);
        if is_held(&from.name) {
            within = from.steps;
            continue;
        }
        let from = from.text(screen);
        out.push(format!("{name} is found in {from}"));
        name = from.split('.').next().unwrap_or_default().to_string();
    }
    let path = read.text(screen);
    let map = program_map(prog);
    let Some(surface) = screen_surface(prog, screen_name, &map) else { return Ok(out) };
    if keeps(prog, screen).any(|name| name == read.name) {
        let own = surface.reads.iter().find(|one| one.is_own() && one.name == written_name(&read.name));
        out.extend(own.map(|own| format!("{}: {}", own.name, own.says)));
        out.push(open);
        return Ok(out);
    }
    let flow = declared(prog.flows.keys(), &path)?;
    let start = declared_start(prog, &path)?;
    let shared = start.map(|(name, _)| name);
    let fields: Vec<String> =
        start.map_or(read.steps, |(_, end)| path[end..].split('.').skip(1).map(str::to_string).collect());
    let found = surface.reads.iter().find(|one| {
        let is = |name: Option<&str>| name == Some(one.name.as_str());
        !one.is_own() && (is(Some(&path)) || is(Some(&read.name)) || is(flow) || is(shared))
    });
    let Some(found) = found else {
        out.push(format!("{screen_name} reads no {path}, so no window of it receives it"));
        return Ok(out);
    };
    let what = match shared {
        Some(shared) if !fields.is_empty() => format!("{} of {shared}", fields.join(".")),
        _ => found.name.clone(),
    };
    out.push(format!("{what}: {}", found.says));
    if let Some(kind) = shared.and_then(|name| prog.kept.get(name)) {
        out.extend(theirs(prog, kind, &fields));
    }
    out.push(open);
    Ok(out)
}

// The names that a screen takes and keeps, and the own values of what it shows, as the checker holds them.
fn keeps<'p>(prog: &'p Program, screen: &'p Screen) -> impl Iterator<Item = &'p str> {
    let mut owns = Vec::new();
    each_ui(&screen.ui, &mut |node| {
        if let UiKind::Given { owns: given, .. } = &node.kind {
            owns.extend(given.iter().map(|own| own.name.as_str()));
        }
    });
    let params = screen.params.iter().map(|param| param.name.as_str());
    let window = prog.windows.get(&screen.name).into_iter().flat_map(Ordered::keys);
    let derived = screen.own.iter().filter_map(|stmt| match &stmt.kind {
        StmtKind::Derived { name, .. } => Some(name.as_str()),
        _ => None,
    });
    params.chain(window).chain(derived).chain(owns)
}

// The name, as the checker holds it, of what the files of a screen call `written`: a row of a loop, what a test finds,
// or what the screen or a component of it keeps. None when it is of the program.
fn own_named(prog: &Program, screen: &Screen, written: &str) -> Option<String> {
    let is = |held: &str| written_name(held) == written && !is_held(held);
    let mut found: Option<String> = None;
    each_ui(&screen.ui, &mut |node| {
        if let UiKind::For { head, .. } = &node.kind
            && found.is_none()
        {
            let parts = head.shape.iter().flat_map(|shape| shape.names()).map(|part| part.name);
            found = iter::once(head.item.clone()).chain(parts).find(|name| is(name));
        }
    });
    walk_ui(&screen.ui, &mut |e| {
        if let ExprKind::Is { pattern, .. } = &e.kind
            && let Some(name) = pattern.named().find(|name| is(name))
        {
            found.get_or_insert_with(|| name.clone());
        }
    });
    found.or_else(|| keeps(prog, screen).find(|name| is(name)).map(str::to_string))
}

// A name, as the checker holds it, and the steps from what it names to a part of it.
struct Path {
    name: String,
    steps: Vec<String>,
}

impl Path {
    // As the program wrote it: a part of a row that a shape names is said by the name it gives.
    fn text(&self, screen: &Screen) -> String {
        let part = bound(screen, &self.name).and_then(|bound| match bound.by {
            By::Flow(row) => part_named(row, &self.steps),
            _ => None,
        });
        let (name, steps) = match &part {
            Some(part) => (part.name.as_str(), &self.steps[part.steps.len()..]),
            None => (written_name(&self.name), self.steps.as_slice()),
        };
        iter::once(name).chain(steps.iter().map(String::as_str)).collect::<Vec<_>>().join(".")
    }
}

// The name that the shape of a loop gives to a part of its row, or to what the part is in.
fn part_named(row: &ForHead, steps: &[String]) -> Option<PartName> {
    row.shape.as_ref()?.names().into_iter().find(|part| steps.starts_with(&part.steps))
}

// What gives a name of a screen's nodes what it holds, and the steps to it from there, for one a shape gives.
struct Bound<'p> {
    by: By<'p>,
    steps: Vec<String>,
}

enum By<'p> {
    // A loop over the rows of a flow.
    Flow(&'p ForHead),
    // One over a value.
    Loop(&'p Expr),
    // An `is`, of what is asked: `page.best is some(item)`.
    Test(&'p Expr),
}

fn bound<'p>(screen: &'p Screen, name: &str) -> Option<Bound<'p>> {
    let mut found: Option<Bound> = None;
    each_ui(&screen.ui, &mut |node| {
        if let UiKind::For { head, .. } = &node.kind
            && found.is_none()
        {
            let part = head.shape.iter().flat_map(|shape| shape.names()).find(|part| part.name == name);
            if let Some(steps) = part.map(|part| part.steps).or_else(|| (head.item == name).then(Vec::new)) {
                found = Some(Bound { by: head.source.as_ref().map_or(By::Flow(head), By::Loop), steps });
            }
        }
    });
    walk_ui(&screen.ui, &mut |e| {
        if let ExprKind::Is { a, pattern } = &e.kind
            && pattern.named().any(|held| held == name)
        {
            found.get_or_insert(Bound { by: By::Test(a), steps: Vec::new() });
        }
    });
    found
}

fn says_presence(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Name(name) => name == "presence",
        ExprKind::Field { a, .. } => says_presence(a),
        _ => false,
    }
}

// The names that lead to what an expression is a part of, `page.rows` of `page.rows.filter(|row| row.open)`; none when
// it is worked out from more than one value.
fn path_of(e: &Expr) -> Option<Path> {
    match &e.kind {
        ExprKind::Name(name) => Some(Path { name: name.clone(), steps: Vec::new() }),
        ExprKind::Field { a, name, .. } => path_of(a).map(|mut path| {
            path.steps.push(name.clone());
            path
        }),
        ExprKind::Method { recv, .. } => path_of(recv),
        ExprKind::Index { a, .. } => path_of(a),
        _ => None,
    }
}

// Whose each field of a path into a value of this kind is, of those that are a person's.
fn theirs(prog: &Program, kind: &SType, fields: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut kind = kind.clone();
    for name in fields {
        let Some((field, of)) = held_field(prog, Said::new(&kind), name) else { break };
        if let Some(owner) = &field.personal {
            out.push(personal_text(name, owner, None));
        }
        kind = of;
    }
    out
}

fn personal_text(name: &str, owner: &str, tied: Option<String>) -> String {
    let receive = tied.map_or_else(|| " receives".to_string(), |tied| format!(", and those of {tied}, receive"));
    format!(
        "{name} is personal data of {owner}: only the window of the person {owner} names{receive} it, and every other receives it sealed"
    )
}

fn row_reaches(prog: &Program, row: &ForHead, fields: &[String], open: String) -> Vec<String> {
    let flow = prog.flow(&row.flow).expect("a flow the checker found");
    let view = prog.view(&flow.view).expect("a view the checker found");
    let record = prog.record(&view.of.name);
    let rows = match &flow.where_ {
        Some(condition) => format!("the rows of {} where {}", flow.collection, show_written(condition)),
        None => format!("every row of {}", flow.collection),
    };
    let what = match part_named(row, fields) {
        Some(part) if part.steps == [part.name.as_str()] => format!("{} is a field of a row", part.name),
        Some(part) => format!("{} is {} of a row", part.name, part.steps.join(".")),
        None => format!("{} is a row", written_name(&row.item)),
    };
    let mut out = vec![format!("{what} of flow {}: {rows}, at most {}, kept current", flow.name, flow.rows())];
    let to = open_to(view.allow.as_ref());
    let Some(name) = fields.first() else {
        out.push(format!("through view {}, open {to}, which shows {}", view.name, show_names(&view.fields)));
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
    if !is_named(&view.fields, name) {
        out.push(format!("view {} does not show {name}, so no window receives it", view.name));
        return out;
    }
    out.push(format!("view {} shows {name}, and is open {to}", view.name));
    for relation in relations_of(prog, view.allow.as_ref()) {
        let short = own_name(&relation.name);
        out.push(format!(
            "{short} is a relation: a row of {} ties the person to the {} its {} names, and the window receives the row again when such a row comes or goes",
            relation.collection, relation.record, relation.by
        ));
    }
    let found = record.and_then(|record| record.fields.iter().find(|one| one.name == *name));
    let owner = found.and_then(|found| field_owner(view, found));
    let tied = found.and_then(|found| tied_readers(prog, view, found));
    match (owner, tied) {
        (Some(owner), tied) if found.is_some_and(|found| found.personal.is_some()) => {
            out.push(personal_text(name, &owner, tied));
        }
        (Some(owner), _) => out.push(format!(
            "only the window of the person {owner} names receives {name}, and every other receives it sealed"
        )),
        (None, Some(tied)) => {
            out.push(format!("only the windows of {tied} receive {name}, and every other receives it sealed"));
        }
        (None, None) => {}
    }
    if let Some(found) = found {
        let used = Said::new(&view.of).used(prog.kinds_of(&view.of.name));
        out.extend(theirs(prog, &used.place(&found.ty).whole(), &fields[1..]));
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
pub fn run(site: &Site, args: &Parsed) -> Result<End, End> {
    if let [screen, name] = args.pos.as_slice() {
        let lines = why_reaches(&site.prog, &site.log, screen, name).map_err(End::Failed)?;
        println!("{}", lines.join("\n"));
        return Ok(End::Code(0));
    }
    site.has_log()?;
    // Read as a server opens it, from its last checkpoint, without its lock, also while a server holds it: of the events
    // before, only those that wrote the value are read.
    let log = std::path::Path::new(&site.log);
    if let Json::List(lines) = read_logs(&site.prog, log, "why", &args.pos[..1]).map_err(End::Failed)? {
        for line in lines {
            if let Json::Text(line) = line {
                println!("{line}");
            }
        }
    }
    Ok(End::Code(0))
}
