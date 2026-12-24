//! `skelpy map`: the rules of a program in its own words, computed from the program. Who may call each effect, what it
//! changes, what it schedules, what it reads from a database and writes to one; which effects change each piece of
//! state and which screens show it; whose personal data each field is. A person who reads the logic of a program and
//! not its code reads this, and `--diff` says what a change to the program changed in it.

use crate::End;
use crate::args::Parsed;
use crate::check::{compiled, entry_of};
use skelpy_core::check::personal::show_owned;
use skelpy_core::check::program::Program;
use skelpy_core::check::pure::pure_publishes;
use skelpy_core::check::relation::{allow_of, reads_guests};
use skelpy_core::check::replica::replica_record;
use skelpy_core::check::walk::{each_ui, inner_blocks, ui_actions, walk_expr, walk_stmts};
use skelpy_core::errors::suggest::nearest;
use skelpy_core::syntax::ast::{self, Action, Expr, ExprKind, ItemKind, Place, Source, Stmt, StmtKind, UiKind};
use skelpy_core::syntax::show::{show_duration, show_type, show_written, written_name};
use skelpy_core::value::json::{Json, js_number};
use std::collections::{BTreeMap, BTreeSet};

/// A value of an entry of the map, as `--diff` compares it and the JSON says it: a text, a truth, a list, or none.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Val {
    /// Not said.
    Missing,
    /// A text.
    Text(String),
    /// True or false.
    Bool(bool),
    /// Texts.
    List(Vec<String>),
    /// A whole number.
    Int(i64),
}

impl Val {
    fn json(&self) -> Option<Json> {
        match self {
            Val::Missing => None,
            Val::Text(text) => Some(Json::Text(text.clone())),
            Val::Bool(said) => Some(Json::Bool(*said)),
            Val::List(items) => Some(Json::List(items.iter().cloned().map(Json::Text).collect())),
            Val::Int(n) => Some(Json::Int(*n)),
        }
    }

    // As JavaScript's `String` says it.
    fn shown(&self) -> String {
        match self {
            Val::Missing => "undefined".into(),
            Val::Text(text) => text.clone(),
            Val::Bool(said) => said.to_string(),
            Val::List(items) => items.join(","),
            Val::Int(n) => n.to_string(),
        }
    }
}

/// An entry of the map: its name, and its fields in the order the map writes them.
pub trait Entry {
    /// Its name.
    fn name(&self) -> &str;
    /// Its fields.
    fn fields(&self) -> Vec<(&'static str, Val)>;
    /// As JSON.
    fn json(&self) -> Json {
        Json::Object(
            self.fields()
                .into_iter()
                .filter_map(|(name, val)| val.json().map(|json| (name.to_string(), json)))
                .collect(),
        )
    }
}

fn opt(text: Option<&String>) -> Val {
    text.map_or(Val::Missing, |text| Val::Text(text.clone()))
}

/// What the map says of an effect.
#[derive(Clone, Debug, Default)]
pub struct EffectMap {
    pub name: String,
    pub params: Vec<String>,
    pub result: Option<String>,
    /// The condition of `allow`, as the program writes it.
    pub allow: String,
    /// In a program with a tenant, where it runs.
    pub place: Option<String>,
    /// The domain it works in, a row with the rows of it.
    pub domain: Option<String>,
    pub changes: Vec<String>,
    pub calls: Vec<String>,
    pub schedules: Vec<String>,
    /// What it reads of a replica, a copy that may be old.
    pub copies: Vec<String>,
    pub reads: Vec<String>,
    pub writes: Vec<String>,
    /// The models and services it asks, each with what of a person's it sends them and what for.
    pub sends: Vec<String>,
    pub forgets: bool,
    pub declassifies: bool,
    /// The bounds it says, and the rows each `declassify` counts at least, as the program writes them.
    pub bounds: Vec<String>,
    /// Who runs it besides a window.
    pub from: Vec<String>,
}

impl Entry for EffectMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![
            ("name", Val::Text(self.name.clone())),
            ("params", Val::List(self.params.clone())),
            ("result", opt(self.result.as_ref())),
            ("allow", Val::Text(self.allow.clone())),
            ("place", opt(self.place.as_ref())),
            ("domain", opt(self.domain.as_ref())),
            ("changes", Val::List(self.changes.clone())),
            ("calls", Val::List(self.calls.clone())),
            ("schedules", Val::List(self.schedules.clone())),
            ("copies", Val::List(self.copies.clone())),
            ("reads", Val::List(self.reads.clone())),
            ("writes", Val::List(self.writes.clone())),
            ("sends", Val::List(self.sends.clone())),
            ("forgets", Val::Bool(self.forgets)),
            ("declassifies", Val::Bool(self.declassifies)),
            ("bounds", Val::List(self.bounds.clone())),
            ("from", Val::List(self.from.clone())),
        ]
    }
}

/// A shared value: its kind, the effects that change it, and the screens that show it.
#[derive(Clone, Debug)]
pub struct StateMap {
    pub name: String,
    pub ty: String,
    pub changed_by: Vec<String>,
    pub shown_on: Vec<String>,
}

impl Entry for StateMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![
            ("name", Val::Text(self.name.clone())),
            ("type", Val::Text(self.ty.clone())),
            ("changedBy", Val::List(self.changed_by.clone())),
            ("shownOn", Val::List(self.shown_on.clone())),
        ]
    }
}

/// A record with the fields that are a person's.
#[derive(Clone, Debug)]
pub struct RecordMap {
    pub name: String,
    pub personal: Vec<String>,
}

impl Entry for RecordMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![("name", Val::Text(self.name.clone())), ("personal", Val::List(self.personal.clone()))]
    }
}

/// A field of a record: whose personal data it is, and every way it leaves the server.
#[derive(Clone, Debug)]
pub struct FieldMap {
    pub name: String,
    pub personal: Option<String>,
    pub seen: Vec<String>,
}

impl Entry for FieldMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![
            ("name", Val::Text(self.name.clone())),
            ("personal", opt(self.personal.as_ref())),
            ("seen", Val::List(self.seen.clone())),
        ]
    }
}

/// A screen: who opens it, what it shows and calls, and the code that is not Skelpy's it runs.
#[derive(Clone, Debug)]
pub struct ScreenMap {
    pub name: String,
    pub allow: String,
    pub runs: Option<Vec<String>>,
    pub shows: Vec<String>,
    pub calls: Vec<String>,
}

impl Entry for ScreenMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![
            ("name", Val::Text(self.name.clone())),
            ("allow", Val::Text(self.allow.clone())),
            ("runs", self.runs.clone().map_or(Val::Missing, Val::List)),
            ("shows", Val::List(self.shows.clone())),
            ("calls", Val::List(self.calls.clone())),
        ]
    }
}

/// A flow: the rows of a collection a screen shows, through a view, to whom its condition lets see them.
#[derive(Clone, Debug)]
pub struct FlowMap {
    pub name: String,
    pub of: String,
    pub view: String,
    pub where_: String,
    /// How many rows a window holds of it at once.
    pub rows: i64,
}

impl Entry for FlowMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![
            ("name", Val::Text(self.name.clone())),
            ("of", Val::Text(self.of.clone())),
            ("view", Val::Text(self.view.clone())),
            ("where", Val::Text(self.where_.clone())),
            ("rows", Val::Int(self.rows)),
        ]
    }
}

/// A view: the fields of a record that a window receives through it, and to whom.
#[derive(Clone, Debug)]
pub struct ViewMap {
    pub name: String,
    pub of: String,
    pub fields: Vec<String>,
    pub allow: String,
}

impl Entry for ViewMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![
            ("name", Val::Text(self.name.clone())),
            ("of", Val::Text(self.of.clone())),
            ("fields", Val::List(self.fields.clone())),
            ("allow", Val::Text(self.allow.clone())),
        ]
    }
}

/// The map of a program.
#[derive(Clone, Debug, Default)]
pub struct ProgramMap {
    pub effects: Vec<EffectMap>,
    pub state: Vec<StateMap>,
    pub records: Vec<RecordMap>,
    pub fields: Vec<FieldMap>,
    pub screens: Vec<ScreenMap>,
    pub flows: Vec<FlowMap>,
    pub views: Vec<ViewMap>,
    pub clock: Vec<String>,
    pub gates: Vec<String>,
    pub connections: Vec<String>,
    /// The rules of the state, as they are written.
    pub invariants: Vec<String>,
    /// What the compiler enforces, each a sentence a reviewer reads and `--diff` compares.
    pub guarantees: Vec<String>,
}

impl ProgramMap {
    /// As JSON.
    #[must_use]
    pub fn json(&self) -> Json {
        fn all<T: Entry>(items: &[T]) -> Json {
            Json::List(items.iter().map(Entry::json).collect())
        }
        let texts = |items: &[String]| Json::List(items.iter().cloned().map(Json::Text).collect());
        Json::Object(vec![
            ("effects".into(), all(&self.effects)),
            ("state".into(), all(&self.state)),
            ("records".into(), all(&self.records)),
            ("fields".into(), all(&self.fields)),
            ("screens".into(), all(&self.screens)),
            ("flows".into(), all(&self.flows)),
            ("views".into(), all(&self.views)),
            ("clock".into(), texts(&self.clock)),
            ("gates".into(), texts(&self.gates)),
            ("connections".into(), texts(&self.connections)),
            ("invariants".into(), texts(&self.invariants)),
            ("guarantees".into(), texts(&self.guarantees)),
        ])
    }
}

// The declarations of one kind, in the order the program writes them.
fn declared<'p, T: 'p>(
    prog: &'p Program,
    names: &'p skelpy_core::ordered::Ordered<usize>,
    of: impl Fn(&'p ItemKind) -> Option<&'p T> + 'p,
) -> impl Iterator<Item = &'p T> + 'p {
    names.values().filter_map(move |at| of(&prog.items[*at].kind))
}

fn screens(prog: &Program) -> impl Iterator<Item = &ast::Screen> {
    declared(prog, &prog.screens, |kind| if let ItemKind::Screen(screen) = kind { Some(&**screen) } else { None })
}

fn shared(prog: &Program) -> impl Iterator<Item = &ast::Shared> {
    declared(prog, &prog.shared, |kind| if let ItemKind::Shared(shared) = kind { Some(shared) } else { None })
}

fn flows(prog: &Program) -> impl Iterator<Item = &ast::Flow> {
    declared(prog, &prog.flows, |kind| if let ItemKind::Flow(flow) = kind { Some(flow) } else { None })
}

fn records(prog: &Program) -> impl Iterator<Item = &ast::Record> {
    declared(prog, &prog.records, |kind| if let ItemKind::Record(record) = kind { Some(record) } else { None })
}

fn views(prog: &Program) -> impl Iterator<Item = &ast::View> {
    declared(prog, &prog.views, |kind| if let ItemKind::View(view) = kind { Some(view) } else { None })
}

fn messages(prog: &Program) -> impl Iterator<Item = &ast::Message> {
    declared(prog, &prog.messages, |kind| if let ItemKind::Message(message) = kind { Some(message) } else { None })
}

/// The organisation in a sentence: `company`, after the record of the organisations.
#[must_use]
pub fn one_of(prog: &Program) -> String {
    let record = prog.tenant.as_ref().map_or("", |tenant| tenant.record.as_str());
    let last = record.rsplit('.').next().unwrap_or(record);
    let mut chars = last.chars();
    chars.next().map_or_else(String::new, |first| first.to_lowercase().chain(chars).collect())
}

/// Where an effect runs among the organisations.
#[must_use]
pub fn place_text(prog: &Program, place: Option<Place>) -> String {
    let one = one_of(prog);
    match place {
        Some(Place::Outside) => format!("outside any {one}, where it may make one"),
        Some(Place::Across) => format!("across every {one}"),
        None => format!("inside the {one} of the call"),
    }
}

/// Which rows of a collection a window's flow reads, before its own where; none for a collection of the whole program.
#[must_use]
pub fn kept_text(prog: &Program, collection: &str) -> Option<String> {
    let tenant = prog.tenant.as_ref()?;
    if !tenant.organisations.contains(collection) && !tenant.scoped.contains(collection) {
        return None;
    }
    let one = one_of(prog);
    let own = if tenant.organisations.contains(collection) {
        format!("the {one} the window is in")
    } else {
        format!("rows of the {one} the window is in")
    };
    Some(if collection == tenant.members_collection {
        format!("{own}, or, outside any, rows that name the caller")
    } else {
        own
    })
}

/// Who opens a screen of an organisation, before its own allow; none for a screen outside any, or of a program without
/// a tenant.
#[must_use]
pub fn members_text(prog: &Program, screen: &ast::Screen) -> Option<String> {
    if prog.tenant.is_none() || screen.outside {
        return None;
    }
    let one = one_of(prog);
    let guest = if reads_guests(prog, screen.allow.as_ref()) {
        format!(", or a person of another {one} its allow lets in by a relation across them")
    } else {
        String::new()
    };
    Some(format!("a member of the {one} the window is in{guest}"))
}

/// What keeps the organisations apart, as sentences a reviewer reads and `--diff` compares.
#[must_use]
pub fn tenant_guarantees(prog: &Program) -> Vec<String> {
    let Some(tenant) = &prog.tenant else { return Vec::new() };
    let one = one_of(prog);
    let named = |place: Place| -> Vec<String> {
        prog.effects().filter(|effect| effect.place == Some(place)).map(|effect| effect.name.clone()).collect()
    };
    let (across, outside) = (named(Place::Across), named(Place::Outside));
    let or_nothing = |names: &[String]| if names.is_empty() { "nothing".to_string() } else { names.join(", ") };
    let mut scoped: Vec<&str> = tenant.scoped.keys().collect();
    scoped.sort_unstable();
    let mut out = vec![
        format!(
            "each row of {} is one {one}'s, by {}, which the server fills; an effect reads and writes the rows of the {one} of its call, whose members alone call it",
            scoped.join(", "),
            tenant.field
        ),
        format!("a window sees the rows of the {one} it is in, which its address names and its person belongs to"),
        format!("across every {one}: {}; outside any: {}", or_nothing(&across), or_nothing(&outside)),
    ];
    // A guest, who is not a member, is let in only where a relation across organisations is read.
    let relations: Vec<&str> =
        prog.relations.values().filter(|relation| relation.across).map(|relation| relation.name.as_str()).collect();
    if !relations.is_empty() {
        let list = |names: Vec<String>| if names.is_empty() { "none".to_string() } else { names.join(", ") };
        let screens = screens(prog)
            .filter(|screen| reads_guests(prog, screen.allow.as_ref()))
            .map(|screen| screen.name.clone())
            .collect();
        let views =
            views(prog).filter(|view| reads_guests(prog, view.allow.as_ref())).map(|view| view.name.clone()).collect();
        let calls = prog
            .effects()
            .filter(|effect| reads_guests(prog, allow_of(effect)))
            .map(|effect| effect.name.clone())
            .collect();
        out.push(format!(
            "a person of another {one} is let into this one by {} alone: they open the screens {}, are sent the rows of the views {} and of no other, and call the effects {}, each when its allow holds",
            relations.join(", "),
            list(screens),
            list(views),
            list(calls)
        ));
    }
    out
}

fn init_text(item: &ast::Shared) -> String {
    if let Some(ty) = &item.ty {
        return show_type(ty);
    }
    match &item.init.kind {
        ExprKind::List(_) => "a list".into(),
        ExprKind::Int(_) => "Int".into(),
        ExprKind::Number(value) => value.kind_name(),
        ExprKind::Text(_) | ExprKind::Interp(_) => "Text".into(),
        ExprKind::Bool(_) => "Bool".into(),
        ExprKind::Money { cur, .. } => format!("Money[{}]", cur.to_lowercase()),
        _ => show_written(&item.init),
    }
}

// Texts without the ones said before, in the order they first come.
fn unique(items: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for item in items {
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

// The calls a screen's buttons and inputs make.
fn screen_calls(ui: &[ast::Ui]) -> Vec<String> {
    let mut out = Vec::new();
    each_ui(ui, &mut |node| {
        for action in ui_actions(node) {
            if let Action::Call { name, .. } = action {
                out.push(name.clone());
            }
        }
    });
    unique(out)
}

/// Another system as the record of processing and the map name it: a model or a service by its address, a database by
/// what it is and where its address is read.
#[must_use]
pub fn system_text(prog: &Program, name: &str) -> String {
    let Some(secret) = prog.secret(name) else { return name.to_string() };
    let keeps = if secret.keeps_nothing {
        ", which keeps nothing of it, as the program says".to_string()
    } else if let Some(path) = &secret.forget_path {
        format!(", which deletes a person's data when forget asks it, at {path}")
    } else {
        String::new()
    };
    let address = secret.address.clone().unwrap_or_else(|| "undefined".into());
    match secret.source {
        Source::Model => format!("{name}, a model at {address}{keeps}"),
        Source::Http => format!("{name}, a service at {address}{keeps}"),
        source => {
            let where_ = if source == Source::Connect {
                secret.env.clone()
            } else {
                secret.file.clone().unwrap_or_else(|| format!("the address in {}", secret.env))
            };
            let what = if source == Source::Connect { "memory" } else { source.name() };
            format!("{name}, a database of {what} at {where_}")
        }
    }
}

// A statement of SQL as the map says it: on one line.
fn sql_line(sql: Option<&Expr>) -> String {
    match sql.map(|sql| &sql.kind) {
        Some(ExprKind::Text(text)) => text.split_whitespace().collect::<Vec<_>>().join(" "),
        _ => "?".into(),
    }
}

fn all_shown(exprs: &[Expr]) -> String {
    exprs.iter().map(show_written).collect::<Vec<_>>().join(", ")
}

// What an effect's statements do: what they change, call, schedule, and write, and whether they forget a person.
#[derive(Default)]
struct Statements {
    changes: BTreeSet<String>,
    calls: BTreeSet<String>,
    schedules: Vec<String>,
    writes: Vec<String>,
    forgets: bool,
}

// A message sent in a `for` is said with the list it is sent for, and how many at most.
fn statements(stmts: &[Stmt], each: &str, done: &mut Statements) {
    for stmt in stmts {
        match &stmt.kind {
            StmtKind::Write { path, .. } | StmtKind::Drop(path) => {
                let row = path.steps.iter().any(|step| matches!(step, ast::Step::Index(_)));
                done.changes.insert(if row { format!("{} (a row)", path.root) } else { path.root.clone() });
            }
            StmtKind::Call { name, .. } => {
                done.calls.insert(name.clone());
            }
            StmtKind::Forget(_) => done.forgets = true,
            StmtKind::After(after) => {
                let outcome = format!(
                    "{}{}",
                    after.then.as_ref().map(|then| format!(" then {}", then.name)).unwrap_or_default(),
                    after.compensate.as_ref().map(|els| format!(" else {}", els.name)).unwrap_or_default()
                );
                let key = after.key.as_ref().map(|key| format!(" once by {}", show_written(key))).unwrap_or_default();
                let wait = match &after.wait {
                    ast::Wait::Ms(ms) => format!("{} ms", js_number(*ms)),
                    ast::Wait::Worked(wait) => format!("({})", show_written(wait)),
                };
                match &after.exec {
                    Some(conn) => {
                        done.writes.push(format!("{conn}: {}{key}{outcome}{each}", sql_line(after.args.first())));
                    }
                    None => done.schedules.push(format!(
                        "{}({}) after {wait}{key}{outcome}{each}",
                        after.name,
                        all_shown(&after.args)
                    )),
                }
            }
            StmtKind::Stop { name, args } => done.schedules.push(format!("stops {name}({}){each}", all_shown(args))),
            _ => {}
        }
        let inner = match &stmt.kind {
            StmtKind::For { item, list, limit, .. } => {
                format!(", for each {} in {}, at most {limit}", written_name(item), show_written(list))
            }
            _ => each.to_string(),
        };
        for block in inner_blocks(stmt) {
            statements(block, &inner, done);
        }
    }
}

// Each `declassify` of an effect, in the order it is written, named by what it is written to, `the declassify written to
// total`, or by the pure it is in, `the declassify in payroll`, or by its place among them when it is written to nothing
// the effect names, and when two have one name; with the rows it counts at least.
fn declassify_names(prog: &Program, body: &[Stmt]) -> Vec<(String, i64)> {
    fn of(expr: &Expr, target: Option<&String>, out: &mut Vec<(Option<String>, i64)>) {
        walk_expr(expr, &mut |e| {
            if let ExprKind::Declassify { rows, .. } = &e.kind {
                out.push((target.cloned(), rows.unwrap_or(skelpy_core::bounds::DECLASSIFY_ROWS)));
            }
        });
    }
    fn walk(stmts: &[Stmt], out: &mut Vec<(Option<String>, i64)>) {
        for stmt in stmts {
            let target = match &stmt.kind {
                StmtKind::Write { path, .. } => {
                    Some(format!("written to {}", skelpy_core::syntax::show::show_path(path)))
                }
                StmtKind::Let { name, .. } | StmtKind::Assign { name, .. } => Some(format!("written to {name}")),
                _ => None,
            };
            for expr in skelpy_core::check::walk::stmt_exprs(stmt) {
                of(expr, target.as_ref(), out);
            }
            for block in inner_blocks(stmt) {
                walk(block, out);
            }
        }
    }
    let mut found = Vec::new();
    walk(body, &mut found);
    let mut called: BTreeSet<&str> = BTreeSet::new();
    walk_stmts(body, &mut |e| {
        if let ExprKind::Call { name, .. } = &e.kind
            && prog.pures.contains(name)
        {
            called.extend(pure_publishes(prog, name).iter().map(String::as_str));
        }
    });
    for name in called {
        of(&prog.pure(name).expect("a pure").body, Some(&format!("in {name}")), &mut found);
    }
    let named = |at: usize| found[at].0.as_ref();
    (0..found.len())
        .map(|at| {
            let name = match named(at) {
                Some(target) if (0..found.len()).filter(|other| named(*other) == Some(target)).count() == 1 => {
                    format!("the declassify {target}")
                }
                Some(target) => {
                    let nth = (0..at).filter(|other| named(*other) == Some(target)).count() + 1;
                    format!("declassify {nth} of those {target}")
                }
                None => format!("declassify {} of the effect", at + 1),
            };
            (name, found[at].1)
        })
        .collect()
}

// What one effect does, as the map says it; who runs it is filled in after.
fn effect_map(prog: &Program, effect: &ast::Effect) -> EffectMap {
    let mut done = Statements::default();
    statements(&effect.body, "", &mut done);
    let Statements { changes, calls, schedules, writes, forgets } = done;
    let (mut reads, mut sends) = (Vec::new(), Vec::new());
    // The bounds it says, by what they are and not by how or where they are written: a bound written as its default is
    // the default, which the map does not say, so writing it changes nothing; and a declassify is named by what it is
    // written to, so a line moved changes nothing either.
    let mut bounds = Vec::new();
    if effect.commit_bytes() != skelpy_core::bounds::COMMIT_BYTES {
        bounds.push(format!("commits {}", skelpy_core::bounds::written_size(effect.commit_bytes())));
    }
    if effect.wait_ms() != skelpy_core::bounds::WAIT_MS {
        bounds.push(format!("waits {}", skelpy_core::value::time::write_duration(effect.wait_ms())));
    }
    if effect.steps() != skelpy_core::bounds::STEPS {
        bounds.push(format!("steps {}", skelpy_core::bounds::written_count(effect.steps())));
    }
    let released = declassify_names(prog, &effect.body);
    let declassifies = !released.is_empty();
    for (name, rows) in released {
        bounds.push(format!("{name} counts {rows} rows at least"));
    }
    walk_stmts(&effect.body, &mut |e| {
        let ExprKind::Method { recv, name, args, purpose, .. } = &e.kind else {
            return;
        };
        if (name == "query" || name == "one")
            && let ExprKind::Name(conn) = &recv.kind
        {
            let why =
                purpose.as_ref().map(|purpose| format!(", a person's data for {}", purpose.name)).unwrap_or_default();
            reads.push(format!("{conn}: {}{why}", sql_line(args.first())));
        }
        if let Some(on) = skelpy_core::check::expr::waits_on(prog, e)
            && !skelpy_core::check::expr::is_database(on.source)
        {
            let what = purpose.as_ref().map_or_else(
                || ", nothing of a person's".to_string(),
                |purpose| format!(", a person's data for {}", purpose.name),
            );
            sends.push(format!("{}: {name}{what}", system_text(prog, &on.name)));
        }
    });
    let allow = effect.body.iter().find_map(|stmt| match &stmt.kind {
        StmtKind::Allow(expr) => Some(show_written(expr)),
        _ => None,
    });
    EffectMap {
        name: effect.name.clone(),
        params: effect
            .params
            .iter()
            .filter(|param| !param.secret)
            .map(|param| match &param.personal {
                Some(whose) => format!("personal {} of {whose}: {}", param.name, show_type(&param.ty)),
                None => format!("{}: {}", param.name, show_type(&param.ty)),
            })
            .collect(),
        result: effect.ret.as_ref().map(show_type),
        allow: allow.unwrap_or_else(|| "nobody".into()),
        place: prog.tenant.as_ref().map(|_| place_text(prog, effect.place)),
        domain: effect.domain.as_ref().map(|domain| {
            let rows: Vec<&str> = prog
                .domains
                .kept
                .iter()
                .filter(|(_, (roots, _))| *roots == domain.collection)
                .map(|(name, _)| name)
                .collect();
            format!("the domain of {}[{}], with its {}", domain.collection, domain.param, rows.join(", "))
        }),
        // A row of a domain's collection is one of the rows of its domain.
        changes: changes
            .into_iter()
            .map(|change| match change.strip_suffix(" (a row)") {
                Some(name) if prog.domains.kept.contains(name) => format!("{name} (rows of a domain)"),
                _ => change,
            })
            .collect(),
        calls: calls.into_iter().collect(),
        schedules,
        copies: effect
            .reads
            .iter()
            .map(|read| match &read.key {
                Some(key) => format!("{}[{}]", read.name, show_written(key)),
                None => read.name.clone(),
            })
            .collect(),
        reads,
        writes,
        sends,
        forgets,
        declassifies,
        bounds,
        from: Vec::new(),
    }
}

fn two_digits(n: u32) -> String {
    format!("{n:02}")
}

// A screen as the map says it: who opens it, what it shows and calls, and the code that is not Skelpy's it runs.
fn screen_map(prog: &Program, screen: &ast::Screen) -> ScreenMap {
    let calls = screen_calls(&screen.ui);
    let mut runs: BTreeSet<String> = BTreeSet::new();
    each_ui(&screen.ui, &mut |node| {
        if let UiKind::Widget(widget) = &node.kind {
            let short = widget.name.rsplit('.').next().unwrap_or(&widget.name);
            let path = prog.widget(&widget.name).map_or(widget.address.as_str(), |found| found.path.as_str());
            runs.insert(format!("{short}, {path}"));
        }
    });
    let allow = screen.allow.as_ref().map(show_written);
    let allow = match (members_text(prog, screen), allow) {
        (Some(members), Some(allow)) => format!("{members}, when {allow}"),
        (Some(members), None) => members,
        (None, Some(allow)) => allow,
        (None, None) => "anyone".into(),
    };
    let reads = prog.reads.get(&screen.name).map(|reads| reads.keys().map(str::to_string).collect::<Vec<_>>());
    let totals = prog.totals.values().filter(|total| total.screen == screen.name).map(|total| {
        let agg = match &total.expr.kind {
            ExprKind::Map { agg: Some(agg), .. } => agg.name(),
            _ => "",
        };
        format!("the {agg} of {}", total.flow)
    });
    let shows: BTreeSet<String> = reads.unwrap_or_default().into_iter().chain(totals).collect();
    ScreenMap {
        name: screen.name.clone(),
        allow,
        runs: (!runs.is_empty()).then(|| runs.into_iter().collect()),
        shows: shows.into_iter().collect(),
        calls,
    }
}

// The effects a message of an effect runs: its own, its `then`, and its `else`, each with what runs it.
fn messages_from(stmts: &[Stmt], effect: &str, from: &mut Vec<(String, String)>) {
    for stmt in stmts {
        if let StmtKind::After(after) = &stmt.kind {
            if after.exec.is_none() {
                from.push((after.name.clone(), format!("after, from {effect}")));
            }
            if let Some(then) = &after.then {
                from.push((then.name.clone(), format!("then, from {effect}")));
            }
            if let Some(els) = &after.compensate {
                from.push((els.name.clone(), format!("else, from {effect}")));
            }
        }
        for block in inner_blocks(stmt) {
            messages_from(block, effect, from);
        }
    }
}

// Each shared value: its kind, the effects that change it, and the screens that show it.
fn state_maps(prog: &Program, effects: &[EffectMap], screens: &[ScreenMap]) -> Vec<StateMap> {
    shared(prog)
        .map(|item| StateMap {
            name: item.name.clone(),
            ty: init_text(item),
            changed_by: effects
                .iter()
                .filter(|effect| {
                    effect
                        .changes
                        .iter()
                        .any(|change| *change == item.name || change.starts_with(&format!("{} (", item.name)))
                })
                .map(|effect| effect.name.clone())
                .collect(),
            // A collection is shown through its flows, each of which a screen names.
            shown_on: screens
                .iter()
                .flat_map(|screen| {
                    let own = screen.shows.contains(&item.name).then(|| screen.name.clone());
                    let through = flows(prog)
                        .filter(|flow| flow.collection == item.name && screen.shows.contains(&flow.name))
                        .map(|flow| format!("{}, through {}", screen.name, flow.name));
                    own.into_iter().chain(through).collect::<Vec<_>>()
                })
                .collect(),
        })
        .collect()
}

// Each flow: the rows of its collection it shows, through its view, and which.
fn flow_maps(prog: &Program) -> Vec<FlowMap> {
    flows(prog)
        .map(|flow| {
            let own = flow.where_.as_ref().map(show_written);
            let where_ = match (kept_text(prog, &flow.collection), own) {
                (Some(kept), Some(own)) => format!("{kept}, and {own}"),
                (Some(kept), None) => kept,
                (None, Some(own)) => own,
                (None, None) => "every row".into(),
            };
            FlowMap {
                name: flow.name.clone(),
                of: flow.collection.clone(),
                view: flow.view.clone(),
                where_,
                rows: flow.rows(),
            }
        })
        .collect()
}

// The records that hold a person's fields, with those fields and whose each is.
fn record_maps(prog: &Program) -> Vec<RecordMap> {
    records(prog)
        .map(|record| RecordMap {
            name: record.name.clone(),
            personal: record
                .fields
                .iter()
                .filter_map(|field| field.personal.as_ref().map(|whose| format!("{} of {whose}", field.name)))
                .collect(),
        })
        .filter(|record| !record.personal.is_empty())
        .collect()
}

// The databases a program reaches, each with where its address is read.
fn connections(prog: &Program) -> Vec<String> {
    prog.secrets()
        .filter(|secret| secret.source != Source::Env)
        .map(|secret| {
            // A model or a service is at its address, with its key in the environment, and waited for as long as its
            // secret says.
            if matches!(secret.source, Source::Model | Source::Http) {
                let address = secret.address.as_deref().unwrap_or_default();
                let key = if secret.env.is_empty() { String::new() } else { format!(", its key in {}", secret.env) };
                return format!(
                    "{}: {} at {address}{key}, waited for {} at most",
                    secret.name,
                    secret.source.name(),
                    skelpy_core::value::time::write_duration(secret.wait_ms())
                );
            }
            let where_ = match &secret.file {
                Some(file) => format!(" {file}"),
                None if !secret.env.is_empty() && secret.source != Source::Connect => {
                    format!(", address in {}", secret.env)
                }
                None => String::new(),
            };
            format!("{}: {}{where_}", secret.name, secret.source.name())
        })
        .collect()
}

/// The map of a program.
#[must_use]
pub fn program_map(prog: &Program) -> ProgramMap {
    // The built-in `forget` is the language's, and is said once with what it does, not as an effect of the program.
    let mut effect_maps: Vec<EffectMap> =
        prog.effects().filter(|effect| effect.name != "forget").map(|effect| effect_map(prog, effect)).collect();
    let mut from: Vec<(String, String)> = Vec::new();
    let screen_maps: Vec<ScreenMap> = screens(prog).map(|screen| screen_map(prog, screen)).collect();
    for screen in &screen_maps {
        for call in &screen.calls {
            from.push((call.clone(), format!("screen {}", screen.name)));
        }
    }
    for effect in &effect_maps {
        for call in &effect.calls {
            from.push((call.clone(), format!("effect {}", effect.name)));
        }
    }
    for effect in prog.effects() {
        messages_from(&effect.body, &effect.name, &mut from);
    }
    let clock: Vec<String> = prog
        .everies
        .iter()
        .filter_map(|at| if let ItemKind::Every(every) = &prog.items[*at].kind { Some(every) } else { None })
        .map(|every| {
            let when = match &every.daily {
                Some(daily) => format!(
                    "every day at {}:{} in {}",
                    two_digits(daily.minute / 60),
                    two_digits(daily.minute % 60),
                    daily.zone
                ),
                None => format!("every {} ms", js_number(every.ms)),
            };
            from.push((every.name.clone(), "the clock".into()));
            format!("{}({}) {when}", every.name, all_shown(&every.args))
        })
        .collect();
    let gates: Vec<String> = prog
        .gates()
        .map(|(_, gate)| {
            for call in &gate.calls {
                from.push((call.name.clone(), format!("gate {}", gate.name)));
            }
            let calls: Vec<&str> = gate.calls.iter().map(|call| call.name.as_str()).collect();
            format!(
                "{}: a message signed with {}, key {}, kept for {}, runs {}",
                gate.name,
                gate.secret,
                gate.key,
                skelpy_core::value::time::write_duration(gate.keep_ms()),
                calls.join(", ")
            )
        })
        .collect();
    for (name, who) in from {
        if let Some(found) = effect_maps.iter_mut().find(|effect| effect.name == name)
            && !found.from.contains(&who)
        {
            found.from.push(who);
        }
    }
    for effect in &mut effect_maps {
        effect.from.sort();
    }
    let state = state_maps(prog, &effect_maps, &screen_maps);
    let flow_maps = flow_maps(prog);
    let record_maps = record_maps(prog);
    let connections = connections(prog);
    let view_maps = views(prog)
        .map(|view| ViewMap {
            name: view.name.clone(),
            of: view.of.clone(),
            fields: view_fields(view),
            allow: view.allow.as_ref().map_or_else(|| "anyone".into(), show_written),
        })
        .collect();
    let invariants = prog
        .invariants
        .iter()
        .filter_map(
            |at| if let ItemKind::Invariant(rule) = &prog.items[*at].kind { Some(rule.text.clone()) } else { None },
        )
        .collect();
    let guarantees = guarantees_of(prog, &screen_maps, &state);
    ProgramMap {
        effects: effect_maps,
        state,
        records: record_maps,
        fields: field_maps(prog),
        screens: screen_maps,
        flows: flow_maps,
        views: view_maps,
        clock,
        gates,
        connections,
        invariants,
        guarantees,
    }
}

// The systems whose answers the event of an effect's call keeps, each once: of an effect that asks and then changes
// something, those it asks without a person's data, since an answer to a call that sent some is not kept.
fn answers_kept(prog: &Program, effect: &ast::Effect) -> Vec<String> {
    let mut done = Statements::default();
    statements(&effect.body, "", &mut done);
    let changes = !done.changes.is_empty()
        || !done.calls.is_empty()
        || !done.schedules.is_empty()
        || !done.writes.is_empty()
        || done.forgets;
    let mut from: Vec<String> = Vec::new();
    if !changes {
        return from;
    }
    walk_stmts(&effect.body, &mut |e| {
        let ExprKind::Method { recv, name, purpose: None, .. } = &e.kind else { return };
        let asked = match &recv.kind {
            ExprKind::Name(conn) if name == "query" || name == "one" => Some(conn.clone()),
            _ => skelpy_core::check::expr::waits_on(prog, e).map(|on| on.name.clone()),
        };
        if let Some(asked) = asked
            && !from.contains(&asked)
        {
            from.push(asked);
        }
    });
    from
}

// Where each value of the program can go, as the compiler enforces it: each field of a record, through which views and
// to whom, or nowhere; each shared value, to which screens, or none; each secret, to no window. A sentence changes only
// when where a value can go changes, so `--diff` shows a review exactly that.
fn guarantees_of(prog: &Program, screens: &[ScreenMap], state: &[StateMap]) -> Vec<String> {
    let mut out = tenant_guarantees(prog);
    // How long the log keeps what it holds, which a review reads with the records of processing.
    if let Some(keep) = prog.log_keep {
        #[allow(clippy::cast_precision_loss)]
        let keep = show_duration(keep as f64);
        out.push(format!(
            "the log keeps the events that hold nothing of a person's for {keep}, and then removes them from its archive; a person's are kept until their forget"
        ));
    }
    // What another system answers an effect goes to the log with the event of its call.
    for effect in prog.effects() {
        let from = answers_kept(prog, effect);
        if !from.is_empty() {
            out.push(format!(
                "what {} answers {} is kept in the log, in the event of its call",
                from.join(" or "),
                effect.name
            ));
        }
    }
    // Who a relation lets in changes as its rows do, so a review reads which effects write them.
    for relation in prog.relations.values() {
        let by = state.iter().find(|one| one.name == relation.collection).map(|one| one.changed_by.clone());
        let by = by.unwrap_or_default();
        let role = if relation.role.is_some() { ", with its role" } else { "" };
        let changes = if by.is_empty() {
            format!("no effect writes {}", relation.collection)
        } else {
            format!("it changes as {} write {}", by.join(", "), relation.collection)
        };
        out.push(format!(
            "relation {} ties a person to a {} by a row of {} that names it by {}{role}; {changes}",
            relation.name, relation.record, relation.collection, relation.by
        ));
    }
    for record in records(prog) {
        for item in &record.fields {
            let readers = readers_of(prog, record, item);
            let reaches = if readers.is_empty() {
                "reaches no window and no other effect".to_string()
            } else {
                format!("reaches {}, and no one else", readers.join("; "))
            };
            let personal = match &item.personal {
                Some(whose) => {
                    let purposes = item.purposes.as_ref().map(|purposes| format!(", kept for {}", purposes.join(", ")));
                    let keep = item.keep.map(|keep| {
                        format!("{} for {}", if item.purposes.is_some() { "" } else { ", kept" }, show_duration(keep))
                    });
                    format!(
                        " is personal data of {whose}{}{}, which forget clears; it",
                        purposes.unwrap_or_default(),
                        keep.unwrap_or_default()
                    )
                }
                None => String::new(),
            };
            out.push(format!("{}.{}{personal} {reaches}", record.name, item.name));
        }
    }
    for item in shared(prog) {
        let listed =
            item.ty.as_ref().is_some_and(|ty| ty.name == "List") || matches!(item.init.kind, ExprKind::List(_));
        if listed {
            continue;
        }
        let shown_on: Vec<&str> = screens
            .iter()
            .filter(|screen| screen.shows.contains(&item.name))
            .map(|screen| screen.name.as_str())
            .collect();
        out.push(if shown_on.is_empty() {
            format!("{} reaches no window", item.name)
        } else {
            format!("{} reaches the windows of {}, and no other", item.name, shown_on.join(", "))
        });
    }
    // What goes to another system leaves the server: forget does not clear it there.
    for send in &prog.sends {
        let what =
            if send.fields.is_empty() { "a person's data it is given".to_string() } else { send.fields.join(", ") };
        out.push(format!("{} sends {what} to {}, for {}", send.effect, system_text(prog, &send.system), send.purpose));
    }
    for screen in screens {
        for runs in screen.runs.iter().flatten() {
            let file = runs.split_once(", ").map_or(runs.as_str(), |(_, file)| file);
            out.push(format!(
                "screen {} runs {file}, which reads only what it is given and reaches nothing of the page or the server",
                screen.name
            ));
        }
    }
    for secret in prog.secrets() {
        out.push(format!("secret {} reaches no window and no log", secret.name));
    }
    out
}

// Whom a condition lets in, as a reader of a field: anyone, or whoever it lets in.
fn reader_of(allow: Option<&Expr>) -> String {
    match allow {
        None => "anyone".into(),
        Some(allow) if matches!(&allow.kind, ExprKind::Name(name) if name == "anyone") => "anyone".into(),
        Some(allow) => format!("whoever {} lets in", show_written(allow)),
    }
}

/// Who receives a field of a record, and through what, as the compiler enforces it: each view's readers through each
/// flow of it, a copy a view reads from a replica, a total, and the effect a message goes to. A view no flow shows
/// reaches no one. The record of processing names the same recipients.
#[must_use]
pub fn readers_of(prog: &Program, record: &ast::Record, item: &ast::Field) -> Vec<String> {
    let rows_of = |view: &str| -> Vec<String> {
        flows(prog)
            .filter(|flow| flow.view == view)
            .map(|flow| match &flow.where_ {
                Some(where_) => format!("flow {} (rows where {})", flow.name, show_written(where_)),
                None => format!("flow {}", flow.name),
            })
            .collect()
    };
    let mut ways: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut way = |reader: String, through: String| {
        ways.entry(reader).or_default().insert(through);
    };
    for view in views(prog) {
        if view.of != record.name || !view.fields.contains(&item.name) {
            continue;
        }
        for rows in rows_of(&view.name) {
            for reader in field_readers(prog, view, item) {
                way(reader.unwrap_or_else(|| reader_of(view.allow.as_ref())), rows.clone());
            }
        }
    }
    for view in views(prog) {
        for lookup in &view.lookups {
            if replica_record(prog, &lookup.replica).as_deref() != Some(record.name.as_str())
                || lookup.field != item.name
            {
                continue;
            }
            for rows in rows_of(&view.name) {
                way(reader_of(view.allow.as_ref()), format!("a copy in {rows}"));
            }
        }
    }
    for total in prog.totals.values() {
        let Some(flow) = prog.flow(&total.flow) else { continue };
        let Some(view) = prog.view(&flow.view).filter(|view| view.of == record.name) else { continue };
        let ExprKind::Map { item: each, body, agg: Some(agg), .. } = &total.expr.kind else { continue };
        let mut read = false;
        walk_expr(body, &mut |e| {
            if let ExprKind::Field { a, name, .. } = &e.kind
                && matches!(&a.kind, ExprKind::Name(n) if n == each)
                && *name == item.name
            {
                read = true;
            }
        });
        if read {
            way(
                reader_of(view.allow.as_ref()),
                format!("the {} of flow {}, and not row by row", agg.name(), flow.name),
            );
        }
    }
    for message in messages(prog) {
        if message.of == record.name && message.fields.contains(&item.name) {
            way(format!("the effect message {} goes to", message.name), "the message".into());
        }
    }
    let named = format!("{}.{}", record.name, item.name);
    for send in &prog.sends {
        if send.fields.contains(&named) {
            way(system_text(prog, &send.system), format!("effect {}, for {}", send.effect, send.purpose));
        }
    }
    ways.into_iter()
        .map(|(reader, through)| {
            if reader.starts_with("the effect") {
                reader
            } else {
                format!("{reader}, through {}", through.into_iter().collect::<Vec<_>>().join(", "))
            }
        })
        .collect()
}

/// Whom a field of a view reaches besides whoever its `allow` lets in: the person whose it is, or whom the view gives it
/// to, and the people a relation the view names ties to its row; none for whoever the allow lets in.
#[must_use]
pub fn field_readers(prog: &Program, view: &ast::View, item: &ast::Field) -> Vec<Option<String>> {
    let mut out: Vec<Option<String>> = Vec::new();
    if let Some(owner) = field_owner(view, item) {
        out.push(Some(format!("the person {owner} names")));
    }
    if let Some(tied) = tied_readers(prog, view, item) {
        out.push(Some(tied));
    }
    if out.is_empty() {
        out.push(None);
    }
    out
}

/// The person a field is of, or whom a view gives it to.
#[must_use]
pub fn field_owner(view: &ast::View, item: &ast::Field) -> Option<String> {
    let owned = view.owned.iter().find(|one| one.name == item.name);
    item.personal.clone().or_else(|| owned.filter(|owned| owned.relation.is_none()).map(|owned| owned.to.clone()))
}

/// Whom a view shows a person's value to besides that person, or a field to by a relation of its row.
#[must_use]
pub fn tied_readers(prog: &Program, view: &ast::View, item: &ast::Field) -> Option<String> {
    let owned = view.owned.iter().find(|one| one.name == item.name)?;
    let Some(relation) = &owned.relation else {
        return item.personal.as_ref().map(|_| format!("the person {} names", owned.to));
    };
    let record = prog.relations.get(relation).map_or("row", |found| found.record.as_str());
    let short = relation.rsplit('.').next().unwrap_or(relation);
    Some(format!("the people {short} ties to the {record} {} names", owned.to))
}

// The lines of who sees each field, by `Record.field`, each said once.
#[derive(Default)]
struct Seen(BTreeMap<String, Vec<String>>);

impl Seen {
    fn add(&mut self, record: &str, field: &str, line: String) {
        let lines = self.0.entry(format!("{record}.{field}")).or_default();
        if !lines.contains(&line) {
            lines.push(line);
        }
    }
}

// The fields a message carries out of its module, to the effect it goes to.
fn message_lines(prog: &Program, seen: &mut Seen) {
    for message in messages(prog) {
        let Some(record) = prog.record(&message.of) else { continue };
        let senders: Vec<&str> = prog
            .effects()
            .filter(|effect| {
                let mut sends = false;
                walk_stmts(&effect.body, &mut |e| {
                    if matches!(&e.kind, ExprKind::Call { name, .. } if *name == message.name) {
                        sends = true;
                    }
                });
                sends
            })
            .map(|effect| effect.name.as_str())
            .collect();
        let sent = if senders.is_empty() {
            ", which nothing sends".to_string()
        } else {
            format!(", sent by {}", senders.join(", "))
        };
        for field in &message.fields {
            seen.add(&record.name, field, format!("the effect a message {} goes to{sent}", message.name));
        }
    }
}

// Who sees each field of each record, and through what: a view, and the flows and screens that show it; a total a
// screen receives; a view that reads it from a replica; a message that carries it out of the module.
fn field_maps(prog: &Program) -> Vec<FieldMap> {
    let mut seen = Seen::default();
    // Who a condition lets in, as the map says it: anyone, or when the condition holds.
    let who = |allow: Option<&Expr>| match allow {
        None => "anyone".to_string(),
        Some(allow) if matches!(&allow.kind, ExprKind::Name(name) if name == "anyone") => "anyone".into(),
        Some(allow) => format!("when {}", show_written(allow)),
    };
    let shown_on = |flow: &str| -> Vec<String> {
        screens(prog)
            .filter(|screen| prog.reads.get(&screen.name).is_some_and(|reads| reads.contains(flow)))
            .map(|screen| {
                let open = who(screen.allow.as_ref());
                if open == "anyone" { screen.name.clone() } else { format!("{}, open {open}", screen.name) }
            })
            .collect()
    };
    for view in views(prog) {
        let Some(record) = prog.record(&view.of) else { continue };
        let to = who(view.allow.as_ref());
        let view_flows: Vec<&ast::Flow> = flows(prog).filter(|flow| flow.view == view.name).collect();
        let lines = |field: &str, through: &str| -> Vec<String> {
            // A field that is a person's, or that a view gives only to its owner, reaches only the window of that
            // person, and of the people a relation the view names ties to its row.
            let readers = record
                .fields
                .iter()
                .find(|item| item.name == field)
                .map_or_else(|| vec![None], |found| field_readers(prog, view, found));
            let reader = if readers.contains(&None) {
                to.clone()
            } else {
                format!("only {}", readers.into_iter().flatten().collect::<Vec<_>>().join(" and "))
            };
            if view_flows.is_empty() {
                return vec![format!("{reader}, through {through}, which no flow shows")];
            }
            view_flows
                .iter()
                .map(|flow| {
                    let screens = shown_on(&flow.name);
                    let rows =
                        flow.where_.as_ref().map(|w| format!(", rows where {}", show_written(w))).unwrap_or_default();
                    let on = if screens.is_empty() {
                        ", which no screen shows".to_string()
                    } else {
                        format!(" on {}", screens.join(", "))
                    };
                    format!("{reader}, through {through} and flow {}{rows}{on}", flow.name)
                })
                .collect()
        };
        for field in &view.fields {
            for line in lines(field, &format!("view {}", view.name)) {
                seen.add(&record.name, field, line);
            }
        }
        for lookup in &view.lookups {
            if let Some(rows) = replica_record(prog, &lookup.replica) {
                let through = format!("view {} as {}, a copy read from {}", view.name, lookup.name, lookup.replica);
                for line in lines(&lookup.name, &through) {
                    seen.add(&rows, &lookup.field, line);
                }
            }
        }
        // A total reads its fields over every row a window may see, and the window receives the one value.
        for flow in &view_flows {
            for total in prog.totals.values().filter(|total| total.flow == flow.name) {
                let ExprKind::Map { item: each, body, agg: Some(agg), where_, .. } = &total.expr.kind else {
                    continue;
                };
                let parts = std::iter::once(&**body).chain(where_.as_deref());
                for part in parts {
                    walk_expr(part, &mut |e| {
                        if let ExprKind::Field { a, name, .. } = &e.kind
                            && matches!(&a.kind, ExprKind::Name(n) if n == each)
                        {
                            let line = format!(
                                "{to}, as the {} of {} on {}, and not row by row",
                                agg.name(),
                                flow.name,
                                total.screen
                            );
                            seen.add(&record.name, name, line);
                        }
                    });
                }
            }
        }
    }
    message_lines(prog, &mut seen);
    let mut out = Vec::new();
    for record in records(prog) {
        for field in &record.fields {
            let name = format!("{}.{}", record.name, field.name);
            let mut lines = seen.0.remove(&name).unwrap_or_default();
            lines.sort();
            out.push(FieldMap { name, personal: field.personal.clone(), seen: lines });
        }
    }
    out
}

/// The line of one field, as the map says it, or none when the program has no such field.
#[must_use]
pub fn field_line(map: &ProgramMap, name: &str) -> Option<String> {
    let field = map.fields.iter().find(|item| item.name == name)?;
    let whose = field.personal.as_ref().map(|whose| format!("personal data of {whose}; ")).unwrap_or_default();
    let seen = if field.seen.is_empty() {
        "no window sees it".to_string()
    } else {
        format!("seen by {}", field.seen.join("; "))
    };
    Some(format!("- {}: {whose}{seen}", field.name))
}

fn list(label: &str, items: &[String]) -> Vec<String> {
    if items.is_empty() { Vec::new() } else { vec![format!("  {label}: {}", items.join("; "))] }
}

// The fields of a view as it is written: one that reaches only its owner says whose, and one read from a replica says
// which.
fn view_fields(view: &ast::View) -> Vec<String> {
    let shown = view.fields.iter().map(|name| match view.owned.iter().find(|owned| owned.name == *name) {
        Some(owned) => format!("{name} to {}", show_owned(owned)),
        None => name.clone(),
    });
    let copied = view.lookups.iter().map(|lookup| {
        format!("{} = {}[{}].{}, a copy that may be old", lookup.name, lookup.replica, lookup.key, lookup.field)
    });
    shown.chain(copied).collect()
}

/// One effect as the map says it: its header, then who may call it and what it does, each line indented.
#[must_use]
pub fn effect_text(effect: &EffectMap) -> Vec<String> {
    let result = effect.result.as_ref().map(|result| format!(" -> {result}")).unwrap_or_default();
    let mut out = vec![format!("- {}({}){result}", effect.name, effect.params.join(", "))];
    out.push(format!("  allowed when: {}", effect.allow));
    if let Some(place) = &effect.place {
        out.push(format!("  runs: {place}"));
    }
    if let Some(domain) = &effect.domain {
        out.push(format!("  works in: {domain}"));
    }
    let run_by = if effect.from.is_empty() { vec!["a window or skelpy call".to_string()] } else { effect.from.clone() };
    out.extend(list("run by", &run_by));
    out.extend(list("changes", &effect.changes));
    out.extend(list("calls", &effect.calls));
    out.extend(list("schedules", &effect.schedules));
    out.extend(list("reads a copy that may be old", &effect.copies));
    out.extend(list("reads from a database", &effect.reads));
    out.extend(list("writes to a database", &effect.writes));
    out.extend(list("sends to another system", &effect.sends));
    out.extend(list("bounds", &effect.bounds));
    if effect.forgets {
        out.push("  forgets a person".into());
    }
    if effect.declassifies {
        out.push("  declassifies a value".into());
    }
    if effect.changes.is_empty()
        && effect.schedules.is_empty()
        && effect.writes.is_empty()
        && !effect.forgets
        && effect.calls.is_empty()
    {
        out.push("  changes nothing".into());
    }
    out
}

/// The map as a person reads it.
#[must_use]
pub fn map_text(map: &ProgramMap) -> String {
    let mut out: Vec<String> = vec!["Effects".into()];
    for effect in &map.effects {
        out.extend(effect_text(effect));
    }
    out.extend([String::new(), "State".into()]);
    for item in &map.state {
        out.push(format!("- {}: {}", item.name, item.ty));
        let by = if item.changed_by.is_empty() { "nothing".to_string() } else { item.changed_by.join(", ") };
        out.push(format!("  changed by: {by}"));
        let on = if item.shown_on.is_empty() { "no screen".to_string() } else { item.shown_on.join(", ") };
        out.push(format!("  shown on: {on}"));
    }
    if !map.flows.is_empty() {
        out.extend([String::new(), "Flows".into()]);
        for flow in &map.flows {
            out.push(format!(
                "- {}: rows of {} through the view {}, where {}, {} at a time",
                flow.name, flow.of, flow.view, flow.where_, flow.rows
            ));
        }
    }
    if !map.views.is_empty() {
        out.extend([String::new(), "Views".into()]);
        for view in &map.views {
            out.push(format!("- {} of {}: {}; to {}", view.name, view.of, view.fields.join(", "), view.allow));
        }
    }
    if !map.records.is_empty() {
        out.extend([String::new(), "Personal data".into()]);
        for record in &map.records {
            out.push(format!("- {}: {}", record.name, record.personal.join(", ")));
        }
    }
    if !map.fields.is_empty() {
        out.extend([String::new(), "Who sees each field".into()]);
        for field in &map.fields {
            out.extend(field_line(map, &field.name));
        }
    }
    out.extend([String::new(), "Screens".into()]);
    for screen in &map.screens {
        out.push(format!("- {}, open to: {}", screen.name, screen.allow));
        out.extend(list("shows", &screen.shows));
        out.extend(list(
            "runs code that is not Skelpy's, in a frame of its own, given only its props",
            screen.runs.as_deref().unwrap_or_default(),
        ));
        out.extend(list("calls", &screen.calls));
    }
    for (title, lines) in [
        ("The clock", &map.clock),
        ("Gates", &map.gates),
        ("Databases", &map.connections),
        ("Invariants", &map.invariants),
        ("Guarantees", &map.guarantees),
    ] {
        if !lines.is_empty() {
            out.extend([String::new(), title.into()]);
            out.extend(lines.iter().map(|line| format!("- {line}")));
        }
    }
    out.join("\n")
}

/// What changed between two maps, one line for each change, as a person reviewing a change reads it.
#[must_use]
pub fn diff_maps(before: &ProgramMap, after: &ProgramMap) -> Vec<String> {
    let mut out = Vec::new();
    compare(
        &mut out,
        "effect",
        &before.effects,
        &after.effects,
        &[
            "allow",
            "params",
            "result",
            "from",
            "changes",
            "calls",
            "schedules",
            "copies",
            "reads",
            "writes",
            "sends",
            "forgets",
            "declassifies",
            "bounds",
        ],
    );
    compare(&mut out, "state", &before.state, &after.state, &["type", "changedBy", "shownOn"]);
    compare(&mut out, "record", &before.records, &after.records, &["personal"]);
    compare(&mut out, "field", &before.fields, &after.fields, &["personal", "seen"]);
    compare(&mut out, "screen", &before.screens, &after.screens, &["allow", "shows", "calls", "runs"]);
    compare(&mut out, "flow", &before.flows, &after.flows, &["of", "view", "where", "rows"]);
    compare(&mut out, "view", &before.views, &after.views, &["of", "fields", "allow"]);
    for (kind, a, b) in [
        ("clock", &before.clock, &after.clock),
        ("gate", &before.gates, &after.gates),
        ("database", &before.connections, &after.connections),
        ("invariant", &before.invariants, &after.invariants),
        ("guarantee", &before.guarantees, &after.guarantees),
    ] {
        out.extend(b.iter().filter(|v| !a.contains(v)).map(|v| format!("+ {kind} {v}")));
        out.extend(a.iter().filter(|v| !b.contains(v)).map(|v| format!("- {kind} {v}")));
    }
    out
}

fn compare<T: Entry>(out: &mut Vec<String>, kind: &str, a: &[T], b: &[T], names: &[&str]) {
    let field = |entry: &T, name: &str| {
        entry.fields().into_iter().find(|(held, _)| *held == name).map_or(Val::Missing, |(_, val)| val)
    };
    for item in b {
        let Some(was) = a.iter().find(|one| one.name() == item.name()) else {
            let allowed = match field(item, "allow") {
                Val::Missing => String::new(),
                allow => format!(", allowed when {}", allow.shown()),
            };
            out.push(format!("+ {kind} {}{allowed}", item.name()));
            continue;
        };
        for name in names {
            let (x, y) = (field(was, name), field(item, name));
            if x == y {
                continue;
            }
            if let (Val::List(old), Val::List(now)) = (&x, &y) {
                for v in now.iter().filter(|v| !old.contains(v)) {
                    out.push(format!("~ {kind} {}: {name} + {v}", item.name()));
                }
                for v in old.iter().filter(|v| !now.contains(v)) {
                    out.push(format!("~ {kind} {}: {name} - {v}", item.name()));
                }
            } else {
                out.push(format!("~ {kind} {}: {name} was {}, is {}", item.name(), x.shown(), y.shown()));
            }
        }
    }
    for was in a {
        if !b.iter().any(|one| one.name() == was.name()) {
            out.push(format!("- {kind} {}", was.name()));
        }
    }
}

/// Runs `skelpy map`.
pub fn run(args: &Parsed) -> End {
    let map_of = |path: &str| -> Result<ProgramMap, End> {
        let file = entry_of(path).map_err(End::Failed)?;
        Ok(program_map(&compiled(&file, false)?))
    };
    let map = match map_of(&args.pos[0]) {
        Ok(map) => map,
        Err(end) => return end,
    };
    let json = args.has("--json");
    if let Some(other) = args.value("--diff") {
        let before = match map_of(other) {
            Ok(map) => map,
            Err(end) => return end,
        };
        let changes = diff_maps(&before, &map);
        if json {
            println!("{}", Json::List(changes.into_iter().map(Json::Text).collect()).line());
        } else if changes.is_empty() {
            println!("no change to the rules");
        } else {
            println!("{}", changes.join("\n"));
        }
        return End::Code(0);
    }
    if let Some(field) = args.value("--field") {
        let Some(line) = field_line(&map, field) else {
            // A record of a module is named with it, `enrolments.Enrolment.name`.
            let names = || map.fields.iter().map(|item| item.name.as_str());
            let of_module = names().find(|name| name.strip_suffix(field).is_some_and(|rest| rest.ends_with('.')));
            let near = of_module
                .or_else(|| nearest(field, names()))
                .map(|near| format!("; did you mean {near}?"))
                .unwrap_or_default();
            return End::Failed(format!("no field is named {field}{near}; a field is written Record.field"));
        };
        if json {
            let found = map.fields.iter().find(|item| item.name == field).map_or(Json::Null, Entry::json);
            println!("{}", found.line());
        } else {
            println!("{line}");
        }
        return End::Code(0);
    }
    println!("{}", if json { map.json().pretty() } else { map_text(&map) });
    End::Code(0)
}
