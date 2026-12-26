//! `skelpy map`: the rules of a program in its own words, computed from the program. Who may call each effect, what it
//! changes, what it schedules, what it reads from a database and writes to one; which effects change each piece of
//! state and which screens show it; whose personal data each field is. A person who reads the logic of a program and
//! not its code reads this, and `--diff` says what a change to the program changed in it (`map/changes.rs`).

mod changes;

use crate::End;
use crate::args::Parsed;
use crate::check::{compiled, entry_given, entry_of};
use crate::reaches::Ways;
use skelpy_core::check::personal::show_owned;
use skelpy_core::check::program::Program;
use skelpy_core::check::pure::pure_publishes;
use skelpy_core::check::relation::{allow_of, reads_guests};
use skelpy_core::check::types::TyKind;
use skelpy_core::check::walk::{each_ui, early_ends, inner_blocks, stmt_exprs, ui_actions, walk_expr, walk_stmts};
use skelpy_core::errors::Span;
use skelpy_core::errors::suggest::nearest_in_modules;
use skelpy_core::ordered::Ordered;
use skelpy_core::syntax::ast::{self, Action, Expr, ExprKind, ItemKind, Place, SType, Source, Stmt, StmtKind, UiKind};
use skelpy_core::syntax::show::{show_duration, show_lines, show_param, show_shape_written, show_tag, show_type};
use skelpy_core::syntax::show::{show_written, written_name};
use skelpy_core::text::own_name;
use skelpy_core::value::json::{JSON, Json};
use skelpy_core::value::time::write_duration;
use std::collections::{BTreeMap, BTreeSet, HashSet};

pub use changes::{between, diff_text};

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

    // As a line of `--diff` says it.
    fn shown(&self) -> String {
        match self {
            Val::Missing => "none".into(),
            Val::Text(text) => text.clone(),
            Val::Bool(said) => said.to_string(),
            Val::List(items) => items.join(", "),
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
    /// The names it had before, as its `was` says them: a review reads that it was renamed, and not that one went and
    /// another came.
    fn was(&self) -> &[String] {
        &[]
    }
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

// The names a `was` says, and those the compiler adds itself for a module's.
fn was_names(was: Option<&Vec<ast::WasName>>) -> Vec<String> {
    was.into_iter().flatten().map(|was| was.name.clone()).collect()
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
    /// What it holds whole while it runs.
    pub locks: Vec<String>,
    /// What it refuses, each with when.
    pub refuses: Vec<String>,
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
    /// The lines of its body that no other field says whole, for `--diff`: what it writes, and what that is worked out
    /// from.
    pub lines: Vec<String>,
    pub was: Vec<String>,
}

impl Entry for EffectMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn was(&self) -> &[String] {
        &self.was
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![
            ("name", Val::Text(self.name.clone())),
            ("params", Val::List(self.params.clone())),
            ("result", opt(self.result.as_ref())),
            ("allow", Val::Text(self.allow.clone())),
            ("place", opt(self.place.as_ref())),
            ("domain", opt(self.domain.as_ref())),
            ("locks", Val::List(self.locks.clone())),
            ("refuses", Val::List(self.refuses.clone())),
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
    /// What it holds in a log that has no event yet, when it holds something.
    pub start: Option<String>,
    pub was: Vec<String>,
    pub changed_by: Vec<String>,
    pub shown_on: Vec<String>,
}

impl Entry for StateMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn was(&self) -> &[String] {
        &self.was
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![
            ("name", Val::Text(self.name.clone())),
            ("type", Val::Text(self.ty.clone())),
            ("start", opt(self.start.as_ref())),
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
    pub ty: String,
    pub personal: Option<String>,
    /// What a personal field is kept for, and for how long.
    pub kept: Option<String>,
    /// Its name under each name its record had before.
    pub was: Vec<String>,
    pub seen: Vec<String>,
}

impl Entry for FieldMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn was(&self) -> &[String] {
        &self.was
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![
            ("name", Val::Text(self.name.clone())),
            ("type", Val::Text(self.ty.clone())),
            ("personal", opt(self.personal.as_ref())),
            ("kept", opt(self.kept.as_ref())),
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
    /// The field its rows are in the order of, and `desc` when the greatest is first.
    pub sort: Option<String>,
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
            ("sort", opt(self.sort.as_ref())),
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

/// A pure that the program reads, a rule or a sum that others name: what it gives, as it is written.
#[derive(Clone, Debug)]
pub struct PureMap {
    pub name: String,
    pub params: Vec<String>,
    pub result: String,
    /// What reads it itself: an effect, a flow, another pure.
    pub read_by: Vec<String>,
    /// Its body.
    pub gives: String,
    /// Whether an `allow`, a refusal, a `where`, or an invariant reads it, itself or through another pure.
    pub rule: bool,
}

impl Entry for PureMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![
            ("name", Val::Text(self.name.clone())),
            ("params", Val::List(self.params.clone())),
            ("result", Val::Text(self.result.clone())),
            ("readBy", Val::List(self.read_by.clone())),
            ("gives", Val::Text(self.gives.clone())),
        ]
    }
}

/// An enum, with its tags.
#[derive(Clone, Debug)]
pub struct EnumMap {
    pub name: String,
    pub tags: Vec<String>,
    pub was: Vec<String>,
}

impl Entry for EnumMap {
    fn name(&self) -> &str {
        &self.name
    }

    fn was(&self) -> &[String] {
        &self.was
    }

    fn fields(&self) -> Vec<(&'static str, Val)> {
        vec![("name", Val::Text(self.name.clone())), ("tags", Val::List(self.tags.clone()))]
    }
}

/// What the compiler enforces, as a sentence a reviewer reads.
#[derive(Clone, Debug)]
pub struct Guarantee {
    pub text: String,
    /// Whether it says again, in a sentence, what another section of the map says of a field, a value, an effect, or a
    /// screen: `--diff` says it there.
    pub again: bool,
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
    pub enums: Vec<EnumMap>,
    /// The pures that anything of the program reads.
    pub pures: Vec<PureMap>,
    /// How the rows of a log that holds an older version of a record are read.
    pub migrations: Vec<String>,
    pub clock: Vec<String>,
    pub gates: Vec<String>,
    pub connections: Vec<String>,
    /// The rules of the state, as they are written.
    pub invariants: Vec<String>,
    pub guarantees: Vec<Guarantee>,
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
            ("enums".into(), all(&self.enums)),
            ("pures".into(), all(&self.pures)),
            ("migrations".into(), texts(&self.migrations)),
            ("clock".into(), texts(&self.clock)),
            ("gates".into(), texts(&self.gates)),
            ("connections".into(), texts(&self.connections)),
            ("invariants".into(), texts(&self.invariants)),
            ("guarantees".into(), Json::List(self.guarantees.iter().map(|one| Json::Text(one.text.clone())).collect())),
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

pub(crate) fn screens(prog: &Program) -> impl Iterator<Item = &ast::Screen> {
    declared(prog, &prog.screens, |kind| if let ItemKind::Screen(screen) = kind { Some(&**screen) } else { None })
}

fn shared(prog: &Program) -> impl Iterator<Item = &ast::Shared> {
    declared(prog, &prog.shared, |kind| if let ItemKind::Shared(shared) = kind { Some(shared) } else { None })
}

pub(crate) fn flows(prog: &Program) -> impl Iterator<Item = &ast::Flow> {
    declared(prog, &prog.flows, |kind| if let ItemKind::Flow(flow) = kind { Some(flow) } else { None })
}

fn records(prog: &Program) -> impl Iterator<Item = &ast::Record> {
    declared(prog, &prog.records, |kind| if let ItemKind::Record(record) = kind { Some(record) } else { None })
}

pub(crate) fn views(prog: &Program) -> impl Iterator<Item = &ast::View> {
    declared(prog, &prog.views, |kind| if let ItemKind::View(view) = kind { Some(view) } else { None })
}

pub(crate) fn messages(prog: &Program) -> impl Iterator<Item = &ast::Message> {
    declared(prog, &prog.messages, |kind| if let ItemKind::Message(message) = kind { Some(message) } else { None })
}

/// The organisation in a sentence: `company`, after the record of the organisations.
#[must_use]
pub fn one_of(prog: &Program) -> String {
    let record = prog.tenant.as_ref().map_or("", |tenant| tenant.record.as_str());
    let last = own_name(record);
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

/// What keeps the organisations apart, as sentences a reviewer reads.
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
    let address = secret.address.as_deref().unwrap_or_default();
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

// What an effect's statements do: what they refuse, change, call, schedule, and write, and whether they forget a person.
#[derive(Default)]
struct Statements {
    refuses: Vec<String>,
    changes: BTreeSet<String>,
    calls: BTreeSet<String>,
    schedules: Vec<String>,
    writes: Vec<String>,
    forgets: bool,
}

// A condition, and whether it is an `or`, which stands in parentheses beside another.
#[derive(Clone)]
struct Held {
    text: String,
    either: bool,
}

// When a line of an effect runs: the conditions it is under, and the lists of the `for`s it is in.
#[derive(Clone, Default)]
struct When {
    held: Vec<Held>,
    each: String,
}

impl When {
    fn with(&self, held: impl IntoIterator<Item = Held>) -> When {
        When { held: self.held.iter().cloned().chain(held).collect(), each: self.each.clone() }
    }

    // After what the line does: `, when paid, for each row in rows, at most 20`.
    fn text(&self) -> String {
        let when = match &self.held[..] {
            [] => String::new(),
            [one] => format!(", when {}", one.text),
            all => {
                let all = all.iter().map(|one| if one.either { format!("({})", one.text) } else { one.text.clone() });
                format!(", when {}", all.collect::<Vec<_>>().join(" and "))
            }
        };
        format!("{when}{}", self.each)
    }
}

fn held(cond: &Expr) -> Held {
    Held { text: show_written(cond), either: matches!(&cond.kind, ExprKind::Binop { op, .. } if op == "or") }
}

fn not_held(cond: &Expr) -> Held {
    held(&Expr::new(cond.span.clone(), ExprKind::Unop { op: ast::Unop::Not, a: Box::new(cond.clone()) }))
}

// The lines an `if` holds, each block with when it runs, and the lines of each case of a `match` with the case it is of,
// when it is the `if` the parser wrote its cases as. The lines after a `let` with an `else` are said as those before it.
fn blocks_of<'s>(cases: Option<&'s StmtKind>, stmt: &'s Stmt, when: &When) -> Vec<(When, &'s [Stmt])> {
    let StmtKind::If { cond, then, els } = &stmt.kind else { return Vec::new() };
    let Some(StmtKind::Cases { of, cases, goes_on }) = cases else {
        return vec![(when.with([held(cond)]), then), (when.with([not_held(cond)]), els)];
    };
    let of = show_written(of);
    if *goes_on {
        let text = format!("{of} is not {}", show_shape_written(&cases[0].shape));
        return vec![(when.with([Held { text, either: false }]), els), (when.clone(), then)];
    }
    let read = skelpy_core::syntax::show::line_cases(cases, std::slice::from_ref(stmt));
    read.into_iter()
        .map(|(shape, guard, lines)| {
            let is = if shape.asks_nothing() {
                (cases.len() > 1).then(|| format!("{of} is anything else"))
            } else {
                Some(format!("{of} is {}", show_shape_written(shape)))
            };
            let is = is.map(|text| Held { text, either: false });
            (when.with(is.into_iter().chain(guard.map(held))), lines)
        })
        .collect()
}

// The `err` that a value may be, which an effect that gives it says as it refuses, and when; none of one that is no
// `Result`. A name that one of the lines gives a value is what it is given.
fn err_of(prog: &Program, lines: &[Stmt], value: &Expr, when: &When) -> Option<String> {
    let given = |name: &str| {
        lines.iter().find_map(|line| match &line.kind {
            StmtKind::Let { name: one, expr, .. } if one == name => Some(expr),
            _ => None,
        })
    };
    let value = if let ExprKind::Name(name) = &value.kind { given(name).unwrap_or(value) } else { value };
    let (said, when) = match &value.kind {
        ExprKind::Err(_) => (show_written(value), when.clone()),
        ExprKind::Method { recv, name, args, .. } if name == "or_err" => {
            let missing = Held { text: format!("{} is none", show_written(recv)), either: false };
            (format!("err({})", all_shown(args)), when.with([missing]))
        }
        ExprKind::Ok(_) => return None,
        _ => {
            prog.type_of(value).filter(|ty| matches!(ty.kind, TyKind::Result(..)))?;
            (format!("the err of {}", show_written(value)), when.clone())
        }
    };
    Some(format!("{said}{}", when.text()))
}

// A message sent in a `for` is said with the list it is sent for, and how many at most.
fn statements(prog: &Program, stmts: &[Stmt], when: &When, done: &mut Statements) {
    let mut cases = None;
    for stmt in stmts {
        for expr in stmt_exprs(stmt) {
            let ended = early_ends(expr).into_iter().filter_map(|(value, _)| value);
            done.refuses.extend(ended.filter_map(|value| err_of(prog, stmts, value, when)));
        }
        match &stmt.kind {
            StmtKind::Reject(why) => done.refuses.push(format!("{}{}", show_written(why), when.text())),
            StmtKind::Result(value) | StmtKind::Return(Some(value)) => {
                done.refuses.extend(err_of(prog, stmts, value, when));
            }
            StmtKind::Write { path, .. } | StmtKind::Drop(path) => {
                let row = path.steps.iter().any(|step| matches!(step, ast::Step::Index(_)));
                done.changes.insert(if row { format!("{} (a row)", path.root) } else { path.root.clone() });
            }
            StmtKind::Call { name, .. }
            | StmtKind::Let { expr: Expr { kind: ExprKind::Call { name, .. }, .. }, .. }
                if prog.effects.contains(name) =>
            {
                done.calls.insert(name.clone());
            }
            StmtKind::Forget(_) => done.forgets = true,
            StmtKind::After(after) => {
                let outcome = format!(
                    "{}{}",
                    after.then.as_ref().map(|then| format!(" then {}", then.name)).unwrap_or_default(),
                    match &after.compensate {
                        None => String::new(),
                        Some(ast::Else::Nothing) => " else nothing".into(),
                        Some(ast::Else::Call(els)) => format!(" else {}", els.name),
                    }
                );
                let key = after.key.as_ref().map(|key| format!(" once by {}", show_written(key))).unwrap_or_default();
                let wait = match &after.wait {
                    ast::Wait::Ms(ms) => write_duration(skelpy_core::bounds::whole_ms(*ms)),
                    ast::Wait::Worked(wait) => format!("({})", show_written(wait)),
                };
                match &after.exec {
                    Some(conn) => {
                        done.writes.push(format!(
                            "{conn}: {}{key}{outcome}{}",
                            sql_line(after.args.first()),
                            when.text()
                        ));
                    }
                    None => done.schedules.push(format!(
                        "{}({}) after {wait}{key}{outcome}{}",
                        after.name,
                        all_shown(&after.args),
                        when.text()
                    )),
                }
            }
            StmtKind::Stop { name, args } => {
                done.schedules.push(format!("stops {name}({}){}", all_shown(args), when.text()));
            }
            StmtKind::If { .. } => {
                for (when, block) in blocks_of(cases, stmt, when) {
                    statements(prog, block, &when, done);
                }
            }
            StmtKind::For { item, list, limit, body, .. } => {
                let each = format!(", for each {} in {}, at most {limit}", written_name(item), show_written(list));
                statements(prog, body, &When { held: when.held.clone(), each: when.each.clone() + &each }, done);
            }
            _ => {}
        }
        cases = matches!(stmt.kind, StmtKind::Cases { .. }).then_some(&stmt.kind);
    }
}

// The lines of an effect's body that no other field of its entry says whole: not who may call it, what it refuses, and
// what it schedules, nor an `if` or a `for` that holds nothing else. The `if`s a `match` was written as are kept, as its
// cases are read back of them.
fn other_lines(stmts: &[Stmt], of_match: bool) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::new();
    for (at, stmt) in stmts.iter().enumerate() {
        let of_match = if at == 0 { of_match } else { matches!(stmts[at - 1].kind, StmtKind::Cases { .. }) };
        let kind = match &stmt.kind {
            StmtKind::Allow(_) | StmtKind::Reject(_) | StmtKind::After(_) | StmtKind::Stop { .. } => continue,
            StmtKind::If { cond, then, els } => {
                let (left, other) = (other_lines(then, false), other_lines(els, of_match));
                let said = left.is_empty() && other.is_empty() && !(then.is_empty() && els.is_empty());
                if said && !of_match {
                    continue;
                }
                StmtKind::If { cond: cond.clone(), then: left, els: other }
            }
            StmtKind::For { item, shape, list, limit, body } => {
                let left = other_lines(body, false);
                if left.is_empty() && !body.is_empty() {
                    continue;
                }
                let (item, shape, list) = (item.clone(), shape.clone(), list.clone());
                StmtKind::For { item, shape, list, limit: *limit, body: left }
            }
            kind => kind.clone(),
        };
        out.push(Stmt { span: stmt.span.clone(), kind });
    }
    out
}

// What a `declassify` is written to, where it is, and the rows it counts at least.
type Released = (Option<String>, Span, i64);

// Each `declassify` of an effect, in the order it is written, named by what it is written to, `the declassify written to
// total`, or by the pure it is in, `the declassify in payroll`, or by its place among them when it is written to nothing
// the effect names, and when two have one name; with the rows it counts at least.
fn declassify_names(prog: &Program, body: &[Stmt]) -> Vec<(String, i64)> {
    fn of(expr: &Expr, target: Option<&String>, out: &mut Vec<Released>) {
        walk_expr(expr, &mut |e| {
            if let ExprKind::Declassify { rows, .. } = &e.kind {
                let rows = rows.unwrap_or(skelpy_core::bounds::DECLASSIFY_ROWS);
                out.push((target.cloned(), e.span.clone(), rows));
            }
        });
    }
    fn walk(stmts: &[Stmt], out: &mut Vec<Released>) {
        for stmt in stmts {
            let target = match &stmt.kind {
                StmtKind::Write { path, .. } => {
                    Some(format!("written to {}", skelpy_core::syntax::show::show_path(path)))
                }
                StmtKind::Let { name, .. } | StmtKind::Assign { name, .. } => Some(format!("written to {name}")),
                _ => None,
            };
            for expr in stmt_exprs(stmt) {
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
    // A pure written once for each kind it is used with has each of its lines once.
    let mut met: HashSet<Span> = HashSet::new();
    for name in called {
        let mut inside = Vec::new();
        of(&prog.pure(name).expect("a pure").body, Some(&format!("in {}", written_name(name))), &mut inside);
        let first = inside.into_iter().filter(|(_, at, _)| met.insert(at.in_version(0)));
        found.extend(first);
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
            (name, found[at].2)
        })
        .collect()
}

// What one effect does, as the map says it; who runs it is filled in after.
fn effect_map(prog: &Program, effect: &ast::Effect) -> EffectMap {
    let mut done = Statements::default();
    statements(prog, &effect.body, &When::default(), &mut done);
    let Statements { refuses, changes, calls, schedules, writes, forgets } = done;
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
        params: effect.params.iter().filter(|param| !param.secret).map(show_param).collect(),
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
            let with = if rows.is_empty() { String::new() } else { format!(", with its {}", rows.join(", ")) };
            format!("the domain of {}[{}]{with}", domain.collection, domain.param)
        }),
        locks: effect.locks.iter().map(|lock| lock.name.clone()).collect(),
        refuses,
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
        lines: show_lines(&other_lines(&effect.body, false)),
        was: was_names(effect.was.as_ref()),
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
            let short = own_name(&widget.name);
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
    let reads = prog.reads.get(&screen.name).into_iter().flat_map(Ordered::keys).map(str::to_string);
    let starts = prog.starts.get(&screen.name).into_iter().flatten().cloned();
    let totals = prog.totals.values().filter(|total| total.screen == screen.name);
    let totals = totals.map(|total| format!("the {} of {}", total.says(), total.flow));
    let shows: BTreeSet<String> = reads.chain(starts).chain(totals).collect();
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
            if let Some(els) = after.undo() {
                from.push((els.name.clone(), format!("else, from {effect}")));
            }
        }
        for block in inner_blocks(stmt) {
            messages_from(block, effect, from);
        }
    }
}

// A kind the checker found, with its currencies as a program writes them, `Money[eur]`.
fn as_written(kind: &SType) -> SType {
    let args = if kind.name == "Money" {
        kind.args.iter().map(|cur| SType { name: cur.name.to_lowercase(), ..cur.clone() }).collect()
    } else {
        kind.args.iter().map(as_written).collect()
    };
    SType { args, ..kind.clone() }
}

// Each shared value: its kind, the effects that change it, and the screens that show it.
fn state_maps(prog: &Program, effects: &[EffectMap], screens: &[ScreenMap]) -> Vec<StateMap> {
    shared(prog)
        .map(|item| StateMap {
            name: item.name.clone(),
            ty: prog.kept.get(&item.name).map_or_else(|| "any".into(), |kind| show_type(&as_written(kind))),
            start: Some(show_written(&item.init)).filter(|start| !matches!(&**start, "[]" | "none" | "\"\"")),
            was: was_names(item.was.as_ref()),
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
                sort: flow
                    .sort
                    .as_ref()
                    .map(|by| if flow.desc { format!("{} desc", by.name) } else { by.name.clone() }),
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
    prog.systems()
        .map(|secret| {
            // A model or a service is at its address, with its key in the environment, and waited for as long as its
            // secret says.
            if matches!(secret.source, Source::Model | Source::Http) {
                let address = secret.address.as_deref().unwrap_or_default();
                let key = if secret.env.is_empty() { String::new() } else { format!(", its key in {}", secret.env) };
                let once = secret.once_by.as_ref().map(|header| format!(", which does a post once by its {header}"));
                return format!(
                    "{}: {} at {address}{key}, waited for {} at most{}",
                    secret.name,
                    secret.source.name(),
                    skelpy_core::value::time::write_duration(secret.wait_ms()),
                    once.unwrap_or_default()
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
                None => format!("every {}", write_duration(skelpy_core::bounds::whole_ms(every.ms))),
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
            of: show_type(&view.of),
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
    let ways = Ways::of(prog);
    let guarantees = guarantees_of(prog, &ways, &screen_maps, &state);
    ProgramMap {
        effects: effect_maps,
        state,
        records: record_maps,
        fields: field_maps(prog, &ways),
        screens: screen_maps,
        flows: flow_maps,
        views: view_maps,
        enums: enum_maps(prog),
        pures: pure_maps(prog),
        migrations: migrations(prog),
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
    statements(prog, &effect.body, &When::default(), &mut done);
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
// when where a value can go changes.
fn guarantees_of(prog: &Program, ways: &Ways, screens: &[ScreenMap], state: &[StateMap]) -> Vec<Guarantee> {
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
    for secret in prog.secrets() {
        out.push(format!("secret {} reaches no window and no log", secret.name));
    }
    // What follows, another section of the map says in its own way.
    let mut again = Vec::new();
    for record in records(prog) {
        for item in &record.fields {
            let readers = ways.readers(&record.name, &item.name);
            let reaches = if readers.is_empty() {
                "reaches no window and no other effect".to_string()
            } else {
                format!("reaches {}, and no one else", readers.join("; "))
            };
            let personal = item.personal.as_ref().map_or_else(String::new, |whose| {
                let kept = kept_for(item).map(|kept| format!(", kept {kept}")).unwrap_or_default();
                format!(" is personal data of {whose}{kept}, which forget clears; it")
            });
            again.push(format!("{}.{}{personal} {reaches}", record.name, item.name));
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
        let told = ways.refused(&item.name);
        again.push(match (shown_on.is_empty(), told.is_empty()) {
            (true, true) => format!("{} reaches no window", item.name),
            (false, true) => format!("{} reaches the windows of {}, and no other", item.name, shown_on.join(", ")),
            (true, false) => format!("{} reaches {}, and no one else", item.name, told.join("; ")),
            (false, false) => {
                let (shown, told) = (shown_on.join(", "), told.join("; "));
                format!("{} reaches the windows of {shown}; {told}, and no one else", item.name)
            }
        });
    }
    // What goes to another system leaves the server: forget does not clear it there.
    for send in &prog.sends {
        let what =
            if send.fields.is_empty() { "a person's data it is given".to_string() } else { send.fields.join(", ") };
        again.push(format!(
            "{} sends {what} to {}, for {}",
            send.effect,
            system_text(prog, &send.system),
            send.purpose
        ));
    }
    for screen in screens {
        for runs in screen.runs.iter().flatten() {
            let file = runs.split_once(", ").map_or(runs.as_str(), |(_, file)| file);
            again.push(format!(
                "screen {} runs {file}, which reads only what it is given and reaches nothing of the page or the server",
                screen.name
            ));
        }
    }
    let said = |again: bool| move |text: String| Guarantee { text, again };
    out.into_iter().map(said(false)).chain(again.into_iter().map(said(true))).collect()
}

// What a personal field is kept for, and for how long: `for support for 30 days`.
fn kept_for(field: &ast::Field) -> Option<String> {
    let purposes = field.purposes.as_ref().map(|purposes| format!("for {}", purposes.join(", ")));
    let keep = field.keep.map(|keep| format!("for {}", show_duration(keep)));
    let said: Vec<String> = purposes.into_iter().chain(keep).collect();
    (!said.is_empty()).then(|| said.join(" "))
}

// Each enum of the program with its tags, and so not the one of the language. One that takes kinds is one for each kind
// it is used with, and is written once.
fn enum_maps(prog: &Program) -> Vec<EnumMap> {
    declared(prog, &prog.enums, |kind| if let ItemKind::Enum(one) = kind { Some(one) } else { None })
        .filter(|one| one.name != JSON)
        .map(|one| EnumMap {
            name: one.name.clone(),
            tags: one.tags.iter().map(show_tag).collect(),
            was: was_names(one.was.as_ref()),
        })
        .collect()
}

// How a row of an older version of a record is read, as the program writes it.
fn migrations(prog: &Program) -> Vec<String> {
    prog.migrates
        .iter()
        .filter_map(|at| if let ItemKind::Migrate(one) = &prog.items[*at].kind { Some(one) } else { None })
        .map(|one| format!("{} {} to {}: {}", one.record, one.from, one.to, show_written(&one.body)))
        .collect()
}

// What a declaration is called where it reads a pure, and whether a pure it reads is a rule: who may do or see what.
// None of what is no part of a program that runs: a test, and an interface, whose pures are each of their kind.
fn reader(kind: &ItemKind) -> Option<(String, bool)> {
    Some(match kind {
        ItemKind::Effect(one) => (format!("effect {}", one.name), false),
        ItemKind::Screen(one) => (format!("screen {}", one.name), false),
        ItemKind::Flow(one) => (format!("flow {}", one.name), true),
        ItemKind::View(one) => (format!("view {}", one.name), true),
        ItemKind::Message(one) => (format!("message {}", one.name), true),
        ItemKind::Invariant(one) => (format!("the invariant \"{}\"", one.text), true),
        ItemKind::Pure(one) => (format!("pure {}", written_name(&one.name)), false),
        ItemKind::Shared(one) => (format!("the start of {}", one.name), false),
        ItemKind::Migrate(one) => (format!("the migration of {}", one.record), false),
        ItemKind::Every(_) => ("the clock".to_string(), false),
        _ => return None,
    })
}

// The pures an expression names, itself or in what it holds.
fn pures_in<'e>(prog: &Program, expr: &'e Expr, found: &mut BTreeSet<&'e str>) {
    walk_expr(expr, &mut |e| {
        if let ExprKind::Call { name, .. } | ExprKind::Preview { name, .. } = &e.kind
            && prog.pures.contains(name)
        {
            found.insert(name);
        }
    });
}

// The conditions of a declaration that are rules: who may call or open it, and what it refuses.
fn conditions(kind: &ItemKind) -> Vec<&Expr> {
    fn of<'s>(stmts: &'s [Stmt], under: &mut Vec<&'s Expr>, out: &mut Vec<&'s Expr>) {
        for stmt in stmts {
            match &stmt.kind {
                StmtKind::Allow(expr) => out.push(expr),
                StmtKind::Reject(_)
                | StmtKind::Result(Expr { kind: ExprKind::Err(_), .. })
                | StmtKind::Return(Some(Expr { kind: ExprKind::Err(_), .. })) => out.extend(under.iter()),
                StmtKind::If { cond, .. } => {
                    under.push(cond);
                    for block in inner_blocks(stmt) {
                        of(block, under, out);
                    }
                    under.pop();
                }
                _ => inner_blocks(stmt).into_iter().for_each(|block| of(block, under, out)),
            }
        }
    }
    let mut out = Vec::new();
    match kind {
        ItemKind::Effect(effect) => of(&effect.body, &mut Vec::new(), &mut out),
        ItemKind::Screen(screen) => out.extend(&screen.allow),
        _ => {}
    }
    out
}

// Each pure that something of the program reads, with what reads it. One that asks something of a kind is one for each
// kind it is used with, and is said once.
fn pure_maps(prog: &Program) -> Vec<PureMap> {
    let mut readers: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    let (mut read, mut rules): (BTreeSet<&str>, BTreeSet<&str>) = (BTreeSet::new(), BTreeSet::new());
    for item in &prog.items {
        let Some((who, rule)) = reader(&item.kind) else { continue };
        let mut found = BTreeSet::new();
        skelpy_core::check::walk::item_exprs(item, &mut |e| pures_in(prog, e, &mut found));
        for name in &found {
            readers.entry(name).or_default().push(who.clone());
        }
        if !matches!(item.kind, ItemKind::Pure(_)) {
            read.extend(&found);
        }
        if rule {
            rules.extend(&found);
        }
        for cond in conditions(&item.kind) {
            pures_in(prog, cond, &mut rules);
        }
    }
    // The callers of a pure come after it in `rounds`.
    for round in skelpy_core::check::pure::rounds(prog).iter().rev() {
        let mut called = BTreeSet::new();
        for name in round {
            pures_in(prog, &prog.pure(name).expect("a pure").body, &mut called);
        }
        for set in [&mut read, &mut rules] {
            if round.iter().any(|name| set.contains(&**name)) {
                set.extend(called.iter().copied().chain(round.iter().map(String::as_str)));
            }
        }
    }
    let mut out: Vec<PureMap> = Vec::new();
    for pure in declared(prog, &prog.pures, |kind| if let ItemKind::Pure(pure) = kind { Some(pure) } else { None }) {
        if !read.contains(&*pure.name) {
            continue;
        }
        let (name, rule) = (written_name(&pure.name), rules.contains(&*pure.name));
        let by = readers.remove(&*pure.name).unwrap_or_default();
        if let Some(said) = out.iter_mut().find(|said| said.name == name) {
            said.read_by = unique(std::mem::take(&mut said.read_by).into_iter().chain(by));
            said.rule |= rule;
            continue;
        }
        out.push(PureMap {
            name: name.to_string(),
            params: pure.params.iter().map(show_param).collect(),
            result: show_type(&pure.ret),
            read_by: unique(by),
            gives: show_written(&pure.body),
            rule,
        });
    }
    out
}

// Each field of each record, whose it is, and who receives it.
fn field_maps(prog: &Program, ways: &Ways) -> Vec<FieldMap> {
    let field = |record: &ast::Record, field: &ast::Field| FieldMap {
        name: format!("{}.{}", record.name, field.name),
        ty: show_type(&field.ty),
        personal: field.personal.clone(),
        kept: kept_for(field),
        was: was_names(record.was.as_ref()).iter().map(|was| format!("{was}.{}", field.name)).collect(),
        seen: ways.seen(&record.name, &field.name),
    };
    records(prog).flat_map(|record| record.fields.iter().map(|item| field(record, item)).collect::<Vec<_>>()).collect()
}

/// A thing that the map says of a declaration: what it is about, and what is said, or nothing more when naming it says
/// it, `forgets a person`.
pub struct Fact {
    pub of: &'static str,
    pub said: String,
}

impl Fact {
    fn new(of: &'static str, said: impl Into<String>) -> Fact {
        Fact { of, said: said.into() }
    }

    // One of several things, or none when there are none to say.
    fn listed(of: &'static str, items: &[String]) -> Option<Fact> {
        (!items.is_empty()).then(|| Fact::new(of, items.join("; ")))
    }

    /// As a line says it.
    pub fn line(&self) -> String {
        if self.said.is_empty() { self.of.to_string() } else { format!("{}: {}", self.of, self.said) }
    }
}

// What is said of a declaration, each on a line under its name.
fn under(facts: impl IntoIterator<Item = Fact>) -> impl Iterator<Item = String> {
    facts.into_iter().map(|fact| format!("  {}", fact.line()))
}

/// The line of one field, as the map says it, or none when the program has no such field.
#[must_use]
pub fn field_line(map: &ProgramMap, name: &str) -> Option<String> {
    let field = map.fields.iter().find(|item| item.name == name)?;
    Some(format!("- {}: {}", field.name, field_text(field)))
}

/// What the map says of a field: whose personal data it is, and who sees it.
#[must_use]
pub fn field_text(field: &FieldMap) -> String {
    let whose = field.personal.as_ref().map(|whose| format!("personal data of {whose}; ")).unwrap_or_default();
    let seen = if field.seen.is_empty() {
        "no window sees it".to_string()
    } else {
        format!("seen by {}", field.seen.join("; "))
    };
    format!("{whose}{seen}")
}

// The fields of a view as it is written: one that reaches only its owner says whose, and one read from a replica says
// which.
fn view_fields(view: &ast::View) -> Vec<String> {
    let shown =
        view.fields.iter().map(|ast::Named { name, .. }| match view.owned.iter().find(|owned| owned.name == *name) {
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
    let header = format!("- {}({}){result}", effect.name, effect.params.join(", "));
    std::iter::once(header).chain(under(effect_facts(effect))).collect()
}

/// Who may call an effect, and what it does.
#[must_use]
pub fn effect_facts(effect: &EffectMap) -> Vec<Fact> {
    let mut out = vec![Fact::new("allowed when", &effect.allow)];
    out.extend(effect.place.as_ref().map(|place| Fact::new("runs", place)));
    out.extend(effect.domain.as_ref().map(|domain| Fact::new("works in", domain)));
    out.extend(Fact::listed("holds whole", &effect.locks));
    out.extend(Fact::listed("refuses", &effect.refuses));
    let run_by = if effect.from.is_empty() { vec!["a window or skelpy call".to_string()] } else { effect.from.clone() };
    out.extend(Fact::listed("run by", &run_by));
    out.extend(Fact::listed("changes", &effect.changes));
    out.extend(Fact::listed("calls", &effect.calls));
    out.extend(Fact::listed("schedules", &effect.schedules));
    out.extend(Fact::listed("reads a copy that may be old", &effect.copies));
    out.extend(Fact::listed("reads from a database", &effect.reads));
    out.extend(Fact::listed("writes to a database", &effect.writes));
    out.extend(Fact::listed("sends to another system", &effect.sends));
    out.extend(Fact::listed("bounds", &effect.bounds));
    if effect.forgets {
        out.push(Fact::new("forgets a person", ""));
    }
    if effect.declassifies {
        out.push(Fact::new("declassifies a value", ""));
    }
    if effect.changes.is_empty()
        && effect.schedules.is_empty()
        && effect.writes.is_empty()
        && !effect.forgets
        && effect.calls.is_empty()
    {
        out.push(Fact::new("changes nothing", ""));
    }
    out
}

/// What changes a value, and what shows it.
#[must_use]
pub fn state_facts(item: &StateMap) -> Vec<Fact> {
    let by = if item.changed_by.is_empty() { "nothing".to_string() } else { item.changed_by.join(", ") };
    let on = if item.shown_on.is_empty() { "no screen".to_string() } else { item.shown_on.join(", ") };
    vec![Fact::new("changed by", by), Fact::new("shown on", on)]
}

/// What a screen shows, and what it runs and calls.
#[must_use]
pub fn screen_facts(screen: &ScreenMap) -> Vec<Fact> {
    let runs = "runs code that is not Skelpy's, in a frame of its own, given only its props";
    let shows = Fact::listed("shows", &screen.shows);
    let runs = Fact::listed(runs, screen.runs.as_deref().unwrap_or_default());
    shows.into_iter().chain(runs).chain(Fact::listed("calls", &screen.calls)).collect()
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
        out.extend(under(state_facts(item)));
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
    if !map.enums.is_empty() {
        out.extend([String::new(), "Enums".into()]);
        out.extend(map.enums.iter().map(|one| format!("- {}: {}", one.name, one.tags.join(", "))));
    }
    let rules: Vec<&PureMap> = map.pures.iter().filter(|pure| pure.rule).collect();
    if !rules.is_empty() {
        out.extend([String::new(), "Pures the rules read".into()]);
        for pure in rules {
            out.push(format!("- {}({}) -> {}", pure.name, pure.params.join(", "), pure.result));
            out.push(format!("  read by: {}", pure.read_by.join("; ")));
            out.push(format!("  gives: {}", pure.gives.replace('\n', "\n  ")));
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
        out.extend(under(screen_facts(screen)));
    }
    for (title, lines) in [
        ("Migrations", &map.migrations),
        ("The clock", &map.clock),
        ("Gates", &map.gates),
        ("Databases", &map.connections),
        ("Invariants", &map.invariants),
        ("Guarantees", &map.guarantees.iter().map(|one| one.text.clone()).collect()),
    ] {
        if !lines.is_empty() {
            out.extend([String::new(), title.into()]);
            out.extend(lines.iter().map(|line| format!("- {line}")));
        }
    }
    out.join("\n")
}

/// Runs `skelpy map`.
pub fn run(args: &Parsed) -> End {
    let map_of = |file: Result<String, String>| -> Result<ProgramMap, End> {
        Ok(program_map(&compiled(&file.map_err(End::Failed)?, false)?))
    };
    let map = match map_of(entry_given(args)) {
        Ok(map) => map,
        Err(end) => return end,
    };
    let json = args.has("--json");
    if let Some(other) = args.value("--diff") {
        let before = match map_of(entry_of(other)) {
            Ok(map) => map,
            Err(end) => return end,
        };
        let changes = between(&before, &map);
        if json {
            println!("{}", Json::List(changes.into_iter().map(Json::Text).collect()).line());
        } else {
            println!("{}", diff_text(&changes));
        }
        return End::Code(0);
    }
    if let Some(field) = args.value("--field") {
        let Some(line) = field_line(&map, field) else {
            // A record of a module is named with it, `enrolments.Enrolment.name`.
            let near = nearest_in_modules(field, map.fields.iter().map(|item| item.name.as_str()))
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
