//! `skelpy surface Home`: the contract of a screen, which no one writes and the compiler knows (docs/design/views.md,
//! "The surface of a screen"). Each name the screen reads and where it lives, what of it is a person's, what is a copy
//! that may be old; each pure the window runs; each effect it may call, who may, and what that changes; and the screens
//! it opens. A person, an auditor, or an agent reads what a window receives here, and not in the code.

use crate::End;
use crate::args::Parsed;
use crate::check::{compiled, entry_given};
use crate::map::{EffectMap, Entry, ProgramMap, kept_text, members_text, one_of, program_map};
use crate::reaches::{field_owner, people_in, tied_readers};
use skelpy_core::check::given::Said;
use skelpy_core::check::program::Program;
use skelpy_core::check::pure::pure_reads;
use skelpy_core::check::relation::reads_guests;
use skelpy_core::check::told::told;
use skelpy_core::check::types::show_marked;
use skelpy_core::check::walk::{each_ui, ui_actions, walk_expr, walk_ui};
use skelpy_core::syntax::ast::{self, Action, Expr, ExprKind, StmtKind, UiKind};
use skelpy_core::syntax::show::{show_type, show_written, written_name};
use skelpy_core::value::json::Json;
use std::collections::BTreeSet;

/// Where a value a screen reads lives, and so how it reaches the window, in the order the surface says them.
const LIVES: [&str; 9] = ["address", "server", "flow", "total", "window", "presence", "device", "text", "window state"];

/// A name a screen reads: where it lives, and what the surface says of it.
#[derive(Clone, Debug)]
pub struct Reached {
    pub name: String,
    pub lives: &'static str,
    pub says: String,
}

impl Reached {
    /// Whether it is of the screen's own files: from its address, or kept in its window.
    #[must_use]
    pub fn is_own(&self) -> bool {
        matches!(self.lives, "address" | "window" | "presence" | "device")
    }
}

/// The surface of a screen.
#[derive(Clone, Debug)]
pub struct Surface {
    pub screen: String,
    pub address: String,
    pub allow: String,
    pub reads: Vec<Reached>,
    /// The pures the window runs, and what of the server's state each reads.
    pub runs: Vec<String>,
    pub calls: Vec<EffectMap>,
    pub opens: Vec<String>,
}

impl Surface {
    /// As JSON.
    #[must_use]
    pub fn json(&self) -> Json {
        let texts = |items: &[String]| Json::List(items.iter().cloned().map(Json::Text).collect());
        let reads = self
            .reads
            .iter()
            .map(|one| {
                Json::Object(vec![
                    ("name".into(), Json::Text(one.name.clone())),
                    ("lives".into(), Json::Text(one.lives.into())),
                    ("says".into(), Json::Text(one.says.clone())),
                ])
            })
            .collect();
        Json::Object(vec![
            ("screen".into(), Json::Text(self.screen.clone())),
            ("address".into(), Json::Text(self.address.clone())),
            ("allow".into(), Json::Text(self.allow.clone())),
            ("reads".into(), Json::List(reads)),
            ("runs".into(), texts(&self.runs)),
            ("calls".into(), Json::List(self.calls.iter().map(Entry::json).collect())),
            ("opens".into(), texts(&self.opens)),
        ])
    }
}

/// The surface of one screen of a program, or none when it has no screen of that name.
#[must_use]
pub fn screen_surface(prog: &Program, name: &str, map: &ProgramMap) -> Option<Surface> {
    let screen = prog.screen(name)?;
    let mut reads = Reads::default();
    for param in &screen.params {
        let says = format!("from the address, of kind {}, which the screen's allow checks again", show_type(&param.ty));
        reads.add(Reached { name: written_name(&param.name).to_string(), lives: "address", says });
    }
    for (server, fields) in prog.reads.get(name).into_iter().flat_map(skelpy_core::ordered::Ordered::iter) {
        if let Some(flow) = prog.flow(server) {
            // On a screen a guest may open, a flow whose view lets in members alone sends a guest's window nothing.
            let shut = prog.tenant.is_some()
                && reads_guests(prog, screen.allow.as_ref())
                && !reads_guests(prog, prog.view(&flow.view).and_then(|view| view.allow.as_ref()));
            let says = format!(
                "{}{}",
                flow_text(prog, flow),
                if shut { "; a guest's window is sent none of them" } else { "" }
            );
            reads.add(Reached { name: server.to_string(), lives: "flow", says });
        } else if prog.shared.contains(server) {
            reads.add(Reached {
                name: server.to_string(),
                lives: "server",
                says: shared_text(prog, map, server, &format!("{}, kept current", sent_of(fields.as_deref()))),
            });
        }
    }
    let read_whole = |name: &str| prog.reads.get(&screen.name).is_some_and(|reads| reads.contains(name));
    for start in prog.starts.get(name).into_iter().flatten().filter(|start| !read_whole(start)) {
        let says =
            shared_text(prog, map, start, "only what is worked out from it to start a name that the screen keeps");
        reads.add(Reached { name: start.clone(), lives: "server", says });
    }
    for total in prog.totals.values().filter(|total| total.screen == name) {
        let says = format!(
            "the {} of flow {}, worked out on the server over every row the window may see, and sent as the one value, kept current",
            total.says(),
            total.flow
        );
        reads.add(Reached { name: show_written(&total.expr), lives: "total", says });
    }
    let told = told(prog, screen);
    for (local, window) in prog.windows.get(name).into_iter().flat_map(skelpy_core::ordered::Ordered::iter) {
        let across = screen
            .presence
            .iter()
            .any(|stmt| matches!(&stmt.kind, StmtKind::Presence { name, across: true, .. } if name == local));
        let (lives, says) = if window.presence {
            let who = if across { "of the person, on every screen," } else { "on this screen" };
            ("presence", format!("presence, of kind {}, which the other windows {who} see", show_marked(&window.ty)))
        } else {
            let when = if told.contains(&local) { "as it changes" } else { "only when the window connects again" };
            (
                "window",
                format!(
                    "in the window, of kind {}, which the server is told {when}, and no other window receives",
                    show_marked(&window.ty)
                ),
            )
        };
        reads.add(Reached { name: written_name(local).to_string(), lives, says });
    }
    for stmt in &screen.own {
        if let StmtKind::Derived { name, expr, .. } = &stmt.kind {
            let says = format!("derived, {}, worked out again where it is read, and read only", show_written(expr));
            reads.add(Reached { name: written_name(name).to_string(), lives: "window", says });
        }
    }
    let runs = window_reads(prog, screen, &mut reads);
    let (mut calls, mut opens): (BTreeSet<String>, BTreeSet<String>) = (BTreeSet::new(), BTreeSet::new());
    each_ui(&screen.ui, &mut |node| {
        for action in ui_actions(node) {
            match action {
                Action::Call { name, .. } => {
                    calls.insert(name.clone());
                }
                Action::Go { name, .. } => {
                    opens.insert(name.clone());
                }
                _ => {}
            }
        }
    });
    let allow = match members_text(prog, screen) {
        Some(members) => match &screen.allow {
            Some(_) => format!("to {members}, {}", open_to(screen.allow.as_ref())),
            None => format!("to {members}"),
        },
        None => open_to(screen.allow.as_ref()),
    };
    Some(Surface {
        screen: name.to_string(),
        address: address_text(prog, screen),
        allow,
        reads: reads.0,
        runs: pures_text(prog, &runs),
        calls: calls
            .iter()
            .flat_map(|call| map.effects.iter().filter(move |effect| effect.name == *call).cloned())
            .collect(),
        opens: opens.into_iter().collect(),
    })
}

// What a screen keeps on the device and in the window's state, the texts it reads, and the pures it runs.
fn window_reads(prog: &Program, screen: &ast::Screen, reads: &mut Reads) -> BTreeSet<String> {
    let name = screen.name.as_str();
    let mut runs: BTreeSet<String> = BTreeSet::new();
    each_ui(&screen.ui, &mut |node| {
        let UiKind::Given { component, owns, .. } = &node.kind else { return };
        let each = if component == name { "window of the screen".to_string() } else { format!("{component} it shows") };
        for (own, _) in owns {
            let bare = written_name(own);
            let says = format!("on the device only, for each {each}; the server never receives it");
            reads.add(Reached { name: bare.to_string(), lives: "device", says });
        }
    });
    walk_ui(&screen.ui, &mut |e| match &e.kind {
        ExprKind::Phrase { set, key, .. } => {
            let languages = prog.texts.get(set).map(|texts| format!(": {}", texts.languages.join(", ")));
            let says = format!("a text of the language of the window{}", languages.unwrap_or_default());
            reads.add(Reached { name: format!("t.{key}"), lives: "text", says });
        }
        ExprKind::Pending(effect) => reads.add(Reached {
            name: format!("pending {effect}"),
            lives: "window state",
            says: format!("whether a call of {effect} waits for the server"),
        }),
        ExprKind::Refusal { name: effect, err } => reads.add(Reached {
            name: format!("refusal {effect}"),
            lives: "window state",
            says: if *err {
                format!("the err that the last call of {effect} gave")
            } else {
                format!("why the server refused the last call of {effect}")
            },
        }),
        ExprKind::Offline => reads.add(Reached {
            name: "offline".into(),
            lives: "window state",
            says: "whether the window has lost the server".into(),
        }),
        ExprKind::Forgotten(subject) => reads.add(Reached {
            name: format!("forgotten {}", show_written(subject)),
            lives: "window state",
            says: "whether that person was forgotten".into(),
        }),
        ExprKind::Call { name, .. } if prog.pures.contains(name) => {
            runs.insert(name.clone());
        }
        _ => {}
    });
    runs
}

/// The names a screen reads, each once for where it lives.
#[derive(Default)]
struct Reads(Vec<Reached>);

impl Reads {
    fn add(&mut self, one: Reached) {
        if !self.0.iter().any(|other| other.name == one.name && other.lives == one.lives) {
            self.0.push(one);
        }
    }
}

/// The surface of each screen, or of the one named.
///
/// # Errors
/// A name that is no screen, saying which there are.
pub fn surfaces_of(prog: &Program, name: Option<&str>) -> Result<Vec<Surface>, String> {
    let map = program_map(prog);
    let Some(name) = name else {
        return Ok(prog.screens.keys().filter_map(|screen| screen_surface(prog, screen, &map)).collect());
    };
    let Some(one) = screen_surface(prog, name, &map) else {
        let screens: Vec<&str> = prog.screens.keys().collect();
        return Err(format!("no screen is named {name}; the screens are {}", screens.join(", ")));
    };
    Ok(vec![one])
}

/// Who a condition lets in: `to anyone`, or `when` it holds.
#[must_use]
pub fn open_to(allow: Option<&Expr>) -> String {
    match allow {
        Some(allow) if !matches!(&allow.kind, ExprKind::Name(name) if name == "anyone") => {
            format!("when {}", show_written(allow))
        }
        _ => "to anyone".into(),
    }
}

// `/Seats/<room>`, or `/` for the home screen when it takes nothing.
fn address_text(prog: &Program, screen: &ast::Screen) -> String {
    let first = prog.screens.keys().next();
    if screen.params.is_empty() && first == Some(screen.name.as_str()) {
        return "/".into();
    }
    let organisation = members_text(prog, screen).map(|_| format!("<{}>", one_of(prog)));
    let params = screen.params.iter().map(|param| format!("<{}>", written_name(&param.name)));
    let parts: Vec<String> =
        organisation.into_iter().chain(std::iter::once(screen.name.clone())).chain(params).collect();
    format!("/{}", parts.join("/"))
}

fn shared_text(prog: &Program, map: &ProgramMap, name: &str, sent: &str) -> String {
    let state = map.state.iter().find(|item| item.name == name);
    let changed = match state {
        Some(state) if !state.changed_by.is_empty() => format!(", changed by {}", state.changed_by.join(", ")),
        _ => ", which nothing changes".into(),
    };
    let ty = state.map_or("a value", |state| state.ty.as_str());
    let within = prog.kept.get(name).and_then(|kind| people_in(prog, kind));
    let within = within.map(|within| format!("; in it {within}")).unwrap_or_default();
    format!("on the server, of kind {ty}; the window receives {sent}{changed}{within}")
}

// What of a shared value a window is sent: these fields of it, or it whole.
fn sent_of(fields: Option<&[String]>) -> String {
    let Some(fields) = fields else { return "it whole".into() };
    let mut fields = fields.to_vec();
    fields.sort();
    fields.dedup();
    format!("the fields {} of it", fields.join(", "))
}

// The rows of a flow as a window receives them: the view and its fields, whose of them is a person's, what is a copy
// that may be old, to whom, which rows, and how many.
fn flow_text(prog: &Program, flow: &ast::Flow) -> String {
    let Some(view) = prog.view(&flow.view) else { return String::new() };
    let record = prog.record(&view.of.name);
    let used = Said::new(&view.of).used(prog.kinds_of(&view.of.name));
    let fields = view.fields.iter().map(|ast::Named { name: field, .. }| {
        let found = record.and_then(|record| record.fields.iter().find(|item| item.name == *field));
        let owner = found.and_then(|found| field_owner(view, found));
        let tied = found.and_then(|found| tied_readers(prog, view, found));
        let within = found.and_then(|found| people_in(prog, &used.place(&found.ty).whole()));
        let whole = match (owner, tied) {
            (Some(owner), _) if found.is_some_and(|found| found.personal.is_none()) => {
                Some(format!("to the person {owner} names only"))
            }
            (Some(owner), tied) => Some(format!(
                "personal data of {owner}, to that person{} only",
                tied.map(|tied| format!(" and {tied}")).unwrap_or_default()
            )),
            (None, Some(tied)) => Some(format!("to {tied} only")),
            (None, None) => None,
        };
        let said: Vec<String> = whole.into_iter().chain(within.map(|within| format!("in it {within}"))).collect();
        if said.is_empty() { field.clone() } else { format!("{field} ({})", said.join("; ")) }
    });
    let copies = view
        .lookups
        .iter()
        .map(|lookup| format!("{} (a copy read from {}, which may be old)", lookup.name, lookup.replica));
    let all: Vec<String> = fields.chain(copies).collect();
    let own = flow.where_.as_ref().map(show_written);
    let rows = match (kept_text(prog, &flow.collection), own) {
        (Some(kept), Some(own)) => format!("{kept}, where {own}"),
        (Some(kept), None) => kept,
        (None, Some(own)) => format!("rows where {own}"),
        (None, None) => "every row".into(),
    };
    let ties = relations_in(view.allow.as_ref());
    let again = if ties.is_empty() {
        String::new()
    } else {
        format!(", and found again when the rows of {} that tie the window's person change", ties.join(", "))
    };
    format!(
        "rows of {} through view {}: {}; open {}; {rows}, at most {}, kept current{again}",
        flow.collection,
        view.name,
        all.join(", "),
        open_to(view.allow.as_ref()),
        flow.rows()
    )
}

// The collections of the relations a condition reads.
fn relations_in(expr: Option<&Expr>) -> Vec<String> {
    let mut found: BTreeSet<String> = BTreeSet::new();
    if let Some(expr) = expr {
        walk_expr(expr, &mut |e| {
            if let ExprKind::Related { rows: Some(rows), .. } = &e.kind
                && let ExprKind::Name(name) = &rows.kind
            {
                found.insert(name.clone());
            }
        });
    }
    found.into_iter().collect()
}

// The pures a window runs, each with what it reads. One that is written once for each kind it is used with is said once.
fn pures_text(prog: &Program, runs: &BTreeSet<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(runs.len());
    for name in runs {
        let reads: Vec<&str> = pure_reads(prog, name).iter().map(String::as_str).collect();
        let reading = if reads.is_empty() { String::new() } else { format!(", reading {}", reads.join(", ")) };
        let text = format!("{}, run in the window{reading}", written_name(name));
        if out.last() != Some(&text) {
            out.push(text);
        }
    }
    out
}

/// The surfaces of a program as `skelpy surface` and the agent's tool say them; a program with no screen says so.
#[must_use]
pub fn surfaces_text(surfaces: &[Surface]) -> String {
    if surfaces.is_empty() {
        return "the program has no screen, so no window reaches it".into();
    }
    surfaces.iter().map(surface_text).collect::<Vec<_>>().join("\n\n")
}

/// One surface as a person reads it.
#[must_use]
pub fn surface_text(surface: &Surface) -> String {
    let mut out = vec![
        format!("Screen {}, at {}, open {}", surface.screen, surface.address, surface.allow),
        String::new(),
        "Reads".into(),
    ];
    for lives in LIVES {
        out.extend(
            surface.reads.iter().filter(|item| item.lives == lives).map(|one| format!("- {}: {}", one.name, one.says)),
        );
    }
    if !surface.runs.is_empty() {
        out.extend([String::new(), "Runs".into()]);
        out.extend(surface.runs.iter().map(|line| format!("- {line}")));
    }
    out.extend([String::new(), "Calls".into()]);
    if surface.calls.is_empty() {
        out.push("- nothing".into());
    }
    for effect in &surface.calls {
        let allowed = if effect.allow == "anyone" { "to anyone".to_string() } else { format!("when {}", effect.allow) };
        out.push(format!("- {}({}), allowed {allowed}", effect.name, effect.params.join(", ")));
        let mut does: Vec<String> = Vec::new();
        if !effect.changes.is_empty() {
            does.push(format!("changes {}", effect.changes.join(", ")));
        }
        if effect.forgets {
            does.push("forgets a person".into());
        }
        if !effect.calls.is_empty() {
            does.push(format!("calls {}", effect.calls.join(", ")));
        }
        does.extend(effect.schedules.iter().map(|line| format!("schedules {line}")));
        does.extend(effect.writes.iter().map(|line| format!("writes to {line}")));
        out.push(format!("  {}", if does.is_empty() { "changes nothing".to_string() } else { does.join("; ") }));
    }
    if !surface.opens.is_empty() {
        out.extend([String::new(), "Opens".into()]);
        out.extend(surface.opens.iter().map(|line| format!("- {line}")));
    }
    out.join("\n")
}

/// Runs `skelpy surface`.
pub fn run(args: &Parsed) -> End {
    let file = match entry_given(args) {
        Ok(file) => file,
        Err(why) => return End::Failed(why),
    };
    let prog = match compiled(&file, false) {
        Ok(prog) => prog,
        Err(end) => return end,
    };
    let one = args.pos.first().map(String::as_str);
    let surfaces = match surfaces_of(&prog, one) {
        Ok(surfaces) => surfaces,
        Err(why) => return End::Failed(why),
    };
    if args.has("--json") {
        let json = match (one, surfaces.first()) {
            (Some(_), Some(surface)) => surface.json(),
            _ => Json::List(surfaces.iter().map(Surface::json).collect()),
        };
        println!("{}", json.pretty());
    } else {
        println!("{}", surfaces_text(&surfaces));
    }
    End::Code(0)
}
