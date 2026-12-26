//! Where each field of a program's records goes when it leaves the server, as the compiler enforces it: every way out,
//! found once, with who is at its end. A record goes where the value that holds it does, however far in it is held, and
//! what is a person's in it to that person alone. The map, its guarantees, and the record of processing say these ways.

use crate::map::{flows, messages, screens, system_text, views};
use crate::refusing::told;
use skelpy_core::check::each::total_of;
use skelpy_core::check::given::Said;
use skelpy_core::check::program::{Program, Send, Total};
use skelpy_core::check::relation::allow_of;
use skelpy_core::check::replica::replica_record;
use skelpy_core::check::walk::{children, each_stmt, early_ends, stmt_exprs, walk_stmts};
use skelpy_core::syntax::ast::{self, Expr, ExprKind, StmtKind};
use skelpy_core::syntax::show::show_written;
use skelpy_core::text::own_name;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Who is at the end of a way: whoever the condition of the way lets in, or, of those, only the people said.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum To {
    Allowed,
    Only(Vec<String>),
}

/// What a field leaves the server by.
#[derive(Clone, Copy)]
enum By<'p> {
    /// A view, and what it reads from a row of a replica when the field is of one.
    View(&'p ast::View, Option<&'p ast::Lookup>),
    /// A total of a flow, whose window receives the one value.
    Total(&'p Total, &'p ast::View),
    /// A shared value that a screen shows.
    State(&'p ast::Screen),
    /// A message, to the effect it goes to.
    Message(&'p ast::Message),
    /// What an effect gives back to another system, which sends to a gate.
    Gate(&'p ast::Gate, &'p ast::Effect),
    /// A call of another system.
    System(&'p Send),
    /// What an effect says when it refuses, to whoever calls it.
    Refusal(&'p ast::Effect),
}

struct Way<'p> {
    // What holds the record, when the field is not of the row itself: a field, `Page.rows`, or a shared value.
    within: Option<String>,
    to: To,
    by: By<'p>,
}

/// The ways of every field of a program.
pub struct Ways<'p> {
    prog: &'p Program,
    // By the record, and by the field.
    all: HashMap<&'p str, HashMap<&'p str, Vec<Way<'p>>>>,
    // The effects whose refusals say a shared value that is no rows, by its name.
    said: BTreeMap<&'p str, Vec<&'p ast::Effect>>,
}

impl<'p> Ways<'p> {
    /// Every way out of the server, of each field of each record.
    #[must_use]
    pub fn of(prog: &'p Program) -> Ways<'p> {
        let mut ways = Ways { prog, all: HashMap::new(), said: BTreeMap::new() };
        for view in views(prog) {
            ways.of_view(view);
        }
        for total in prog.totals.values() {
            ways.of_total(total);
        }
        for screen in screens(prog) {
            ways.of_state(screen);
        }
        for message in messages(prog) {
            ways.of_row(&message.of, &message.fields, By::Message(message), |_| To::Allowed);
        }
        for (_, gate) in prog.gates() {
            for effect in gate.calls.iter().filter_map(|call| prog.effect(&call.name)) {
                ways.of_answer(gate, effect);
            }
        }
        for send in &prog.sends {
            for field in &send.fields {
                let Some((record, field)) = field.rsplit_once('.') else { continue };
                ways.add(record, field, None, To::Allowed, By::System(send));
            }
        }
        let told = told(prog);
        for effect in prog.effects().filter(|effect| !of_the_clock(effect)) {
            let told = &told[effect.name.as_str()];
            for (record, field) in &told.fields {
                let field = prog.record(record).and_then(|one| one.fields.iter().find(|one| one.name == *field));
                let Some(field) = field else { continue };
                let whose = field.personal.as_ref();
                let to = whose.map_or(To::Allowed, |of| To::Only(vec![format!("the person {of} names")]));
                ways.add(record, &field.name, None, to, By::Refusal(effect));
            }
            told.state.iter().for_each(|name| ways.said.entry(name).or_default().push(effect));
        }
        ways
    }

    fn add(&mut self, record: &str, field: &str, within: Option<&str>, to: To, by: By<'p>) {
        let Some(record) = self.prog.record(record) else { return };
        let Some(field) = record.fields.iter().find(|one| one.name == field) else { return };
        let way = Way { within: within.map(str::to_string), to, by };
        self.all.entry(&record.name).or_default().entry(&field.name).or_default().push(way);
    }

    // The fields of a row that go one way, and what is in them.
    fn of_row(&mut self, kind: &'p ast::SType, fields: &[ast::Named], by: By<'p>, to: impl Fn(&ast::Field) -> To) {
        let prog = self.prog;
        let Some(record) = prog.record(&kind.name) else { return };
        let used = Said::new(kind).used(&record.kinds);
        for field in record.fields.iter().filter(|field| ast::is_named(fields, &field.name)) {
            let to = to(field);
            self.add(&record.name, &field.name, None, to.clone(), by);
            let place = format!("{}.{}", record.name, field.name);
            self.held(used.place(&field.ty), &place, &to, by, &mut HashSet::new());
        }
    }

    // The fields of the records that a value of this kind holds, however far in: each goes where the value does, and in a
    // window what is a person's to that person alone.
    fn held(&mut self, kind: Said, within: &str, to: &To, by: By<'p>, met: &mut HashSet<(String, To)>) {
        if !met.insert((kind.shown(), to.clone())) {
            return;
        }
        let prog = self.prog;
        let name = kind.ty.name.as_str();
        let used = kind.used(prog.kinds_of(name));
        if let Some(record) = prog.record(name) {
            let window = matches!(by, By::View(..) | By::State(_));
            for field in &record.fields {
                let to = match &field.personal {
                    Some(owner) if window => To::Only(vec![format!("the person {owner} names")]),
                    _ => to.clone(),
                };
                self.add(name, &field.name, Some(within), to.clone(), by);
                self.held(used.place(&field.ty), within, &to, by, met);
            }
        } else if let Some(one) = prog.enum_of(name) {
            for kind in one.tags.iter().flat_map(|tag| &tag.holds) {
                self.held(used.place(kind), within, to, by, met);
            }
        } else {
            for kind in kind.args() {
                self.held(kind, within, to, by, met);
            }
        }
    }

    fn of_view(&mut self, view: &'p ast::View) {
        let prog = self.prog;
        self.of_row(&view.of, &view.fields, By::View(view, None), |field| {
            let only: Vec<String> = field_owner(view, field)
                .map(|owner| format!("the person {owner} names"))
                .into_iter()
                .chain(tied_readers(prog, view, field))
                .collect();
            if only.is_empty() { To::Allowed } else { To::Only(only) }
        });
        for lookup in &view.lookups {
            if let Some(rows) = replica_record(prog, &lookup.replica) {
                let read = ast::Named { name: lookup.field.clone(), span: lookup.span.clone() };
                self.of_row(rows, &[read], By::View(view, Some(lookup)), |_| To::Allowed);
            }
        }
    }

    // A total reads its fields over every row a window may see: those it names, and all that the view shows of a row, or
    // that is in a field, which it gives to something else whole.
    fn of_total(&mut self, total: &'p Total) {
        let prog = self.prog;
        let Some(view) = prog.flow(&total.flow).and_then(|flow| prog.view(&flow.view)) else { return };
        let mut read: BTreeSet<(String, String)> = BTreeSet::new();
        // What a `map` made of a row, the next function reads, and the row was read there.
        for part in total_of(&total.expr).into_iter().flat_map(|of| of.parts).filter(|part| part.is_row) {
            if let Some((item, part)) = part.written() {
                total_reads(prog, view, item, (part, false), &mut read);
            }
        }
        for (record, field) in read {
            self.add(&record, &field, None, To::Allowed, By::Total(total, view));
        }
    }

    // A shared value that a screen reads is sent whole to its windows, or, of a record, the fields that it reads. What the
    // start of a name it keeps reads reaches them too, by what is worked out from it.
    fn of_state(&mut self, screen: &'p ast::Screen) {
        let prog = self.prog;
        let starts: &[String] = prog.starts.get(&screen.name).map_or(&[], Vec::as_slice);
        let read = prog.reads.get(&screen.name).into_iter().flat_map(skelpy_core::ordered::Ordered::iter);
        let read = read.map(|(name, fields)| (name, fields.as_ref()));
        for (name, fields) in read.chain(starts.iter().map(|name| (name.as_str(), None))) {
            let Some(kind) = prog.kept.get(name).filter(|_| prog.shared.contains(name)) else { continue };
            let (by, met) = (By::State(screen), &mut HashSet::new());
            let (Some(fields), Some(record)) = (fields, prog.record(&kind.name)) else {
                self.held(Said::new(kind), name, &To::Allowed, by, met);
                continue;
            };
            let used = Said::new(kind).used(&record.kinds);
            for field in record.fields.iter().filter(|field| fields.contains(&field.name)) {
                let to =
                    field.personal.as_ref().map_or(To::Allowed, |of| To::Only(vec![format!("the person {of} names")]));
                self.add(&record.name, &field.name, Some(name), to.clone(), by);
                self.held(used.place(&field.ty), name, &to, by, met);
            }
        }
    }

    // What an effect that a gate runs gives back is sent to who sent the message, as a text.
    fn of_answer(&mut self, gate: &'p ast::Gate, effect: &'p ast::Effect) {
        let prog = self.prog;
        let mut given: BTreeSet<&str> = BTreeSet::new();
        each_stmt(&effect.body, &mut |stmt| {
            let whole = match &stmt.kind {
                StmtKind::Result(value) | StmtKind::Return(Some(value)) => Some(value),
                _ => None,
            };
            let ended = stmt_exprs(stmt).into_iter().flat_map(early_ends).filter_map(|(value, _)| value);
            for kind in whole.into_iter().chain(ended).filter_map(|value| prog.type_of(value)) {
                given.extend(prog.reached_by(kind));
            }
        });
        for (name, record) in given.into_iter().filter_map(|name| Some((name, prog.record_behind(name)?))) {
            for field in prog.fields_of(name) {
                self.add(&record.name, &field.name, None, To::Allowed, By::Gate(gate, effect));
            }
        }
    }

    /// Who is told a shared value by a refusal, each with the effects that say it.
    #[must_use]
    pub fn refused(&self, shared: &str) -> Vec<String> {
        let mut readers: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for effect in self.said.get(shared).into_iter().flatten() {
            readers.entry(reader_of(allow_of(effect))).or_default().push(why(effect));
        }
        readers.into_iter().map(|(reader, whys)| format!("{reader}, through {}", whys.join(", "))).collect()
    }

    fn ways(&self, record: &str, field: &str) -> &[Way<'p>] {
        self.all.get(record).and_then(|fields| fields.get(field)).map_or(&[], Vec::as_slice)
    }

    /// Who receives a field of a record, and through what, each line once: through which view, and the flows and screens
    /// that show it, or that none does; in which shared value of a screen; as which total; and who beside a window does.
    #[must_use]
    pub fn seen(&self, record: &str, field: &str) -> Vec<String> {
        let ways = self.ways(record, field);
        let alone = self.in_no_flow(ways);
        let lines: BTreeSet<String> = ways.iter().flat_map(|way| self.lines(way, alone)).collect();
        lines.into_iter().collect()
    }

    // What is said of a total that reads a field: that no flow shows the field row by row, when none does.
    fn in_no_flow(&self, ways: &[Way<'p>]) -> &'static str {
        let shown =
            |way: &Way| matches!(way.by, By::View(view, _) if flows(self.prog).any(|flow| flow.view == view.name));
        if ways.iter().any(shown) { "" } else { ", and not row by row" }
    }

    fn lines(&self, way: &Way<'p>, alone: &str) -> Vec<String> {
        let prog = self.prog;
        let within = way.within.as_ref().map(|place| format!(", in {place}")).unwrap_or_default();
        let to = |allow: Option<&Expr>| match &way.to {
            To::Allowed => format!("{}{within}", reader_of(allow)),
            To::Only(people) => format!("only {}{within}", people.join(" and ")),
        };
        match way.by {
            By::View(view, lookup) => {
                let through = lookup.map_or_else(String::new, |lookup| {
                    format!(" as {}, a copy read from {}", lookup.name, lookup.replica)
                });
                let line = format!("{}, through view {}{through}", to(view.allow.as_ref()), view.name);
                let shown: Vec<String> = flows(prog)
                    .filter(|flow| flow.view == view.name)
                    .map(|flow| format!("{line} and flow {}{}{}", flow.name, rows_text(flow), self.shown_on(flow)))
                    .collect();
                if shown.is_empty() { vec![format!("{line}, which no flow shows")] } else { shown }
            }
            By::Total(total, view) => {
                let what = format!("the {} of {} on {}", total.says(), total.flow, total.screen);
                vec![format!("{}, as {what}{alone}", to(view.allow.as_ref()))]
            }
            By::State(screen) => vec![format!("{} on {}", to(screen.allow.as_ref()), screen.name)],
            By::Message(message) => {
                vec![format!("the effect a message {} goes to{within}{}", message.name, sent_by(prog, message))]
            }
            By::Gate(gate, effect) => {
                vec![format!("whoever sends to gate {}, in what {} gives back", gate.name, effect.name)]
            }
            By::System(send) => {
                vec![format!("{}, sent by {} for {}", system_text(prog, &send.system), send.effect, send.purpose)]
            }
            By::Refusal(effect) => vec![format!("{}, in {}", to(allow_of(effect)), why(effect))],
        }
    }

    // The screens that show a flow, each with who opens it when that is not anyone.
    fn shown_on(&self, flow: &ast::Flow) -> String {
        let reads =
            |screen: &&ast::Screen| self.prog.reads.get(&screen.name).is_some_and(|reads| reads.contains(&flow.name));
        let shown: Vec<String> = screens(self.prog)
            .filter(reads)
            .map(|screen| match reader_of(screen.allow.as_ref()).as_str() {
                "anyone" => screen.name.clone(),
                open => format!("{}, open to {open}", screen.name),
            })
            .collect();
        if shown.is_empty() { ", which no screen shows".into() } else { format!(" on {}", shown.join(", ")) }
    }

    /// Who receives a field, each once with all it comes through, as the compiler enforces it. A view no flow shows
    /// reaches no one. The guarantees and the record of processing name the same recipients.
    #[must_use]
    pub fn readers(&self, record: &str, field: &str) -> Vec<String> {
        let mut readers: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let ways = self.ways(record, field);
        let alone = self.in_no_flow(ways);
        for way in ways {
            for (reader, through) in self.reader(way, alone) {
                readers.entry(reader).or_default().extend(through);
            }
        }
        readers
            .into_iter()
            .map(|(reader, through)| {
                if through.is_empty() {
                    return reader;
                }
                format!("{reader}, through {}", through.into_iter().collect::<Vec<_>>().join(", "))
            })
            .collect()
    }

    // Who is at the end of a way, each with what it comes through, when that is more to say.
    fn reader(&self, way: &Way<'p>, alone: &str) -> Vec<(String, Option<String>)> {
        let prog = self.prog;
        let to = |allow: Option<&Expr>| match &way.to {
            To::Allowed => vec![reader_of(allow)],
            To::Only(people) => people.clone(),
        };
        match way.by {
            By::View(view, lookup) => {
                let copy = if lookup.is_some() { "a copy in " } else { "" };
                let within = way.within.as_ref().map(|place| format!("{place} of ")).unwrap_or_default();
                let shown = flows(prog).filter(|flow| flow.view == view.name).flat_map(|flow| {
                    let rows = flow.where_.as_ref().map(|rows| format!(" (rows where {})", show_written(rows)));
                    let through = format!("{within}{copy}flow {}{}", flow.name, rows.unwrap_or_default());
                    to(view.allow.as_ref()).into_iter().map(move |reader| (reader, Some(through.clone())))
                });
                shown.collect()
            }
            By::Total(total, view) => {
                let through = format!("the {} of flow {}{alone}", total.says(), total.flow);
                to(view.allow.as_ref()).into_iter().map(|reader| (reader, Some(through.clone()))).collect()
            }
            By::State(screen) => {
                let through = format!("{} on {}", way.within.as_deref().unwrap_or_default(), screen.name);
                to(screen.allow.as_ref()).into_iter().map(|reader| (reader, Some(through.clone()))).collect()
            }
            By::Message(message) => vec![(format!("the effect message {} goes to", message.name), way.within.clone())],
            By::Gate(gate, effect) => {
                let through = format!("what {} gives back", effect.name);
                vec![(format!("whoever sends to gate {}", gate.name), Some(through))]
            }
            By::System(send) => {
                let through = format!("effect {}, for {}", send.effect, send.purpose);
                vec![(system_text(prog, &send.system), Some(through))]
            }
            By::Refusal(effect) => to(allow_of(effect)).into_iter().map(|reader| (reader, Some(why(effect)))).collect(),
        }
    }
}

// The fields that an expression of a total reads, by their records: each it names, and, of a row or of what a field holds
// that it gives to something else whole, all that is in it but what is a person's, which no total reads. `part` says that
// only a field of the expression is read, or how many it holds.
fn total_reads(
    prog: &Program,
    view: &ast::View,
    row: &str,
    (e, part): (&Expr, bool),
    read: &mut BTreeSet<(String, String)>,
) {
    let mut whole = |names: Vec<&str>| {
        for (name, record) in names.into_iter().filter_map(|name| Some((name, prog.record_behind(name)?))) {
            let open = prog.fields_of(name).filter(|field| field.personal.is_none());
            read.extend(open.map(|field| (record.name.clone(), field.name.clone())));
        }
    };
    match &e.kind {
        ExprKind::Field { a, name, rec: Some(rec), .. } => {
            if !part {
                whole(prog.type_of(e).map(|kind| prog.reached_by(kind)).unwrap_or_default());
            }
            read.insert((rec.clone(), name.clone()));
            total_reads(prog, view, row, (a, true), read);
        }
        ExprKind::Name(name) if name == row => {
            if part {
                return;
            }
            let fields = prog.record(&view.of.name).into_iter().flat_map(|record| &record.fields);
            let shown = fields.filter(|field| ast::is_named(&view.fields, &field.name)).map(|field| &field.ty);
            whole(prog.reached(shown.chain(&view.of.args)));
            read.extend(view.fields.iter().map(|field| (view.of.name.clone(), field.name.clone())));
        }
        ExprKind::Method { recv, name, .. } if name == "length" => total_reads(prog, view, row, (recv, true), read),
        _ => children(e).into_iter().for_each(|child| total_reads(prog, view, row, (child, false), read)),
    }
}

// What a refusal is said by.
fn why(effect: &ast::Effect) -> String {
    format!("why {} refuses", effect.name)
}

// Whether only the clock runs an effect, whose refusals no one is told and the log of the server says.
fn of_the_clock(effect: &ast::Effect) -> bool {
    let is_clock = |e: &Expr| matches!(&e.kind, ExprKind::Name(name) if name == "clock");
    allow_of(effect).is_some_and(
        |allow| matches!(&allow.kind, ExprKind::Binop { op, a, b } if op == "==" && (is_clock(a) || is_clock(b))),
    )
}

// Whom a condition lets in: anyone, or whoever it lets in.
fn reader_of(allow: Option<&Expr>) -> String {
    match allow {
        Some(allow) if !matches!(&allow.kind, ExprKind::Name(name) if name == "anyone") => {
            format!("whoever {} lets in", show_written(allow))
        }
        _ => "anyone".into(),
    }
}

// `, rows where ...` of a flow that keeps some.
fn rows_text(flow: &ast::Flow) -> String {
    flow.where_.as_ref().map(|rows| format!(", rows where {}", show_written(rows))).unwrap_or_default()
}

// The effects that send a message, as the map says them after it.
fn sent_by(prog: &Program, message: &ast::Message) -> String {
    let sends = |effect: &&ast::Effect| {
        let mut sends = false;
        walk_stmts(&effect.body, &mut |e| {
            sends |= matches!(&e.kind, ExprKind::Call { name, .. } if *name == message.name);
        });
        sends
    };
    let senders: Vec<&str> = prog.effects().filter(sends).map(|effect| effect.name.as_str()).collect();
    if senders.is_empty() { ", which nothing sends".into() } else { format!(", sent by {}", senders.join(", ")) }
}

/// What of a value of this kind is a person's, however far in, and that a window receives it only when it is theirs; none
/// when nothing is.
#[must_use]
pub fn people_in(prog: &Program, kind: &ast::SType) -> Option<String> {
    let kinds = prog.reached([kind]).into_iter().filter_map(|name| Some((name, prog.record_behind(name)?)));
    let theirs: Vec<String> = kinds
        .flat_map(|(name, record)| prog.fields_of(name).map(move |field| (record, field)))
        .filter_map(|(record, field)| {
            field.personal.as_ref().map(|owner| format!("{}.{} is personal data of {owner}", record.name, field.name))
        })
        .collect();
    (!theirs.is_empty()).then(|| format!("{}, to that person only", theirs.join(" and ")))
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
    let short = own_name(relation);
    Some(format!("the people {short} ties to the {record} {} names", owned.to))
}
