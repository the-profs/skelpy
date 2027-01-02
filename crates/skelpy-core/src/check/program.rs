//! A program as the checker knows it: its items, and each kind of declaration by its name, in the order they are
//! written, with what the checks find of it.

use super::interfaces::Interfaces;
use super::modules::Brought;
use super::pure::Rows;
use super::replica::replica_record;
use super::types::{Named, Ty, TyKind};
use super::whose::Gives;
use crate::errors::suggest::{Slip, slip};
use crate::errors::{CompileError, Span};
use crate::eval::constants::Constants;
use crate::log::rename::Renames;
use crate::ordered::Ordered;
use crate::syntax::ast::{self, Expr, ExprKind, Item, ItemKind, KindParam, SType, TextTable};
use crate::value::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt;
use std::sync::{Arc, OnceLock};

/// How an effect holds what it needs while it runs: alone, or beside others that hold rows of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Alone.
    Exclusive,
    /// Beside the calls that hold other rows of it.
    Intent,
}

/// Where a call says which row it is of: a parameter, or a part of what it gives there, `part?` of an `Option[Id]`,
/// `move.piece` of a record, `pair.0` of a tuple; or `caller`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowOf {
    /// The parameter, or `caller`.
    pub param: String,
    /// The steps to the part, from the whole.
    pub within: Vec<Within>,
}

/// A step to a part of a value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Within {
    /// What an Option holds, or a Result that went well.
    Held,
    /// A field of a record, or a place of a tuple.
    Field(String),
}

impl RowOf {
    /// What a parameter, or `caller`, is.
    #[must_use]
    pub fn whole(param: &str) -> RowOf {
        RowOf { param: param.to_string(), within: Vec::new() }
    }

    /// A part of it. The caller of a call that touches a row by it is there, and is one with what it holds.
    #[must_use]
    pub fn part(mut self, steps: impl IntoIterator<Item = Within>) -> RowOf {
        self.within.extend(steps.into_iter().filter(|_| self.param != "caller"));
        self
    }

    /// The part of what the parameter was given, or none where nothing is there on the way to it.
    #[must_use]
    pub fn within<'v>(&self, given: &'v Value) -> Option<&'v Value> {
        self.within.iter().try_fold(given, |value, step| match (step, value.reveal()) {
            (Within::Held, Value::Some(held) | Value::Ok(held)) => Some(&**held),
            (Within::Held, _) => None,
            (Within::Field(place), Value::Tuple(held)) => held.get(place.parse::<usize>().ok()?),
            (Within::Field(name), value) => value.field(name),
        })
    }
}

impl fmt::Display for RowOf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.param)?;
        self.within.iter().try_for_each(|step| match step {
            Within::Held => write!(f, "?"),
            Within::Field(name) => write!(f, ".{name}"),
        })
    }
}

/// What an effect holds while it runs: a scalar (level 0), a collection (2), or a row of one (3), by what names the
/// row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueNeed {
    /// The level, which orders what is taken.
    pub level: u8,
    /// The key it is held by.
    pub key: String,
    /// The shared name.
    pub name: String,
    /// How it is held.
    pub mode: Mode,
    /// What names the row.
    pub row: Option<RowOf>,
}

/// A name a screen keeps for its window, a `local` or a `presence`, and the kind the checker found for it.
#[derive(Clone, Debug)]
pub struct WindowName {
    /// Its kind.
    pub ty: Ty,
    /// Whether it is a presence.
    pub presence: bool,
}

/// A sum, a count, or a mean of a flow on a screen, which the server works out and the window receives as one value.
#[derive(Clone, Debug)]
pub struct Total {
    /// The name the window receives it under.
    pub name: String,
    /// The screen.
    pub screen: String,
    /// The flow.
    pub flow: String,
    /// The total itself.
    pub expr: Expr,
}

impl Total {
    /// What it says of the rows: `sum`, `count`, or `mean`.
    #[must_use]
    pub fn says(&self) -> &str {
        if let ExprKind::Method { name, .. } = &self.expr.kind { name } else { "" }
    }
}

/// A call that sends a person's data to another system.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Send {
    /// The effect.
    pub effect: String,
    /// The secret it goes through.
    pub system: String,
    /// What for.
    pub purpose: String,
    /// The personal fields it was made from, `Record.field`.
    pub fields: Vec<String>,
}

/// Who the rows of a collection tie to the rows of a record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Relation {
    /// Its name.
    pub name: String,
    /// The record whose rows it ties people to.
    pub record: String,
    /// The collection of its rows.
    pub collection: String,
    /// The field of those rows that names the row.
    pub by: String,
    /// The field of their role, when they have one.
    pub role: Option<String>,
    /// Whether it ties a person of another organisation.
    pub across: bool,
    /// Where it is declared.
    pub span: Span,
}

/// The organisations a program keeps apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tenant {
    /// The record of the organisations.
    pub record: String,
    /// The collection that keeps them.
    pub collection: String,
    /// It with its copies.
    pub organisations: HashSet<String>,
    /// The record of who belongs to one.
    pub members: String,
    /// Its collection.
    pub members_collection: String,
    /// The field each row of an organisation holds.
    pub field: String,
    /// The collections whose rows belong to an organisation, by the record of each.
    pub scoped: Ordered<String>,
}

/// The domains of several rows (docs/design/domains.md): a record of another, `record Line of Order`, whose rows each
/// belong to a row of it.
#[derive(Clone, Debug, Default)]
pub struct Domains {
    /// The collections of the roots, each with its record.
    pub roots: Ordered<String>,
    /// The collections of the rows of a domain, each with the collection of its roots and the field its rows hold.
    pub kept: Ordered<(String, String)>,
    /// The records of the rows of a domain, each with the collection of its roots and the field.
    pub records: Ordered<(String, String)>,
}

impl Domains {
    /// The collection of the roots and the field, of a collection of the rows of a domain.
    #[must_use]
    pub fn of(&self, collection: &str) -> Option<(&str, &str)> {
        self.kept.get(collection).map(|(roots, field)| (roots.as_str(), field.as_str()))
    }
}

/// The texts a view reads, by the files that hold them: the languages in their order, and each one's texts.
#[derive(Clone, Debug, Default)]
pub struct Texts {
    /// The languages.
    pub languages: Vec<String>,
    /// Each language's texts, in the order their files give them.
    pub table: TextTable,
}

/// What a use of a declaration gives to the kinds it takes, where the declaration asks something of one.
#[derive(Clone, Debug)]
pub struct Use {
    /// The declaration: of a method of an interface, `x.area()`, the pure that the interface asks for.
    pub of: String,
    /// The kinds, in order.
    pub with: Vec<Ty>,
}

/// A program as the checker knows it.
#[derive(Clone, Debug, Default)]
pub struct Program {
    /// Its items, the ones of every file of it.
    pub items: Vec<Item>,
    /// Each kind of declaration by its name, as the place of its item.
    pub shared: Ordered<usize>,
    /// The records.
    pub records: Ordered<usize>,
    /// The views.
    pub views: Ordered<usize>,
    /// The messages.
    pub messages: Ordered<usize>,
    /// The pures.
    pub pures: Ordered<usize>,
    /// The effects.
    pub effects: Ordered<usize>,
    /// The screens.
    pub screens: Ordered<usize>,
    /// The flows.
    pub flows: Ordered<usize>,
    /// The enums.
    pub enums: Ordered<usize>,
    /// The enum of each tag.
    pub tags: Ordered<String>,
    /// The interfaces, and the kinds that have each.
    pub interfaces: Interfaces,
    /// What each file brings by its imports, by the file, the entry's own by none.
    pub brought: HashMap<Option<String>, Brought>,
    /// The migrations, in order.
    pub migrates: Vec<usize>,
    /// What runs on a schedule.
    pub everies: Vec<usize>,
    /// The gates.
    pub gates: Vec<usize>,
    /// The secrets.
    pub secrets: Vec<usize>,
    /// What a person's data is kept for.
    pub purposes: Ordered<usize>,
    /// Each call that sends a person's data to another system.
    pub sends: Vec<Send>,
    /// The organisations kept apart.
    pub tenant: Option<Tenant>,
    /// The relations, by name.
    pub relations: Ordered<Relation>,
    /// The domains of several rows, a row with the rows of it.
    pub domains: Domains,
    /// The widgets the views import.
    pub widgets: Ordered<usize>,
    /// The components.
    pub components: Ordered<usize>,
    /// The version of each record.
    pub version: HashMap<String, i64>,
    /// The tests.
    pub tests: Vec<usize>,
    /// The benches.
    pub benches: Vec<usize>,
    /// The rules of the state.
    pub invariants: Vec<usize>,
    /// The pures, those that call one another together, each after the ones it calls (`pure::rounds`), once they are asked
    /// for.
    pub pure_rounds: OnceLock<Vec<Vec<String>>>,
    /// How each pure reads each collection it reads (`pure::pure_rows`), once it is asked for.
    pub pure_rows: OnceLock<HashMap<String, BTreeMap<String, Rows>>>,
    /// What each pure that takes nothing came to when it was run with nothing outside it (`eval::constants`), once a
    /// code of the program is made.
    pub constants: OnceLock<Arc<Constants>>,
    /// The shared names each pure reads (`pure::pure_reads`), once they are asked for.
    pub pure_reads: OnceLock<HashMap<String, BTreeSet<String>>>,
    /// Which pures publish through each (`pure::pure_publishes`), once they are asked for.
    pub pure_publishes: OnceLock<HashMap<String, BTreeSet<String>>>,
    /// The personal fields each pure reads (`pure::pure_fields`), once they are asked for.
    pub pure_fields: OnceLock<HashMap<String, BTreeSet<String>>>,
    /// The people whose values each pure gives (`whose::Gives`), once they are asked for.
    pub pure_people: OnceLock<HashMap<String, Gives>>,
    /// The names the log knew, each to the one it has now.
    pub renames: Renames,
    /// The names the log knew that the program gave up.
    pub retired: Ordered<()>,
    /// How long the log keeps the events that hold nothing of a person's, in milliseconds, when the program says.
    pub log_keep: Option<i64>,
    /// The names each screen keeps for its window.
    pub windows: Ordered<Ordered<WindowName>>,
    /// The shared names and flows a screen reads, and of a shared record the fields it reads, or none for all.
    pub reads: Ordered<Ordered<Option<Vec<String>>>>,
    /// The shared names that the starts of what each screen keeps read, on the server.
    pub starts: Ordered<Vec<String>>,
    /// The totals of each screen's flows, by the name a window receives each under.
    pub totals: Ordered<Total>,
    /// The kind the checker found for each expression, by its name.
    pub types: HashMap<u32, Ty>,
    /// The kinds that each use of a declaration that asks something of the kinds it takes gives them, by its expression.
    pub uses: HashMap<u32, Use>,
    /// The record that a row of each view and of each message is of, with the kinds that it gives it.
    pub behind: HashMap<String, Named>,
    /// The kind of each shared value, said or found, but for one of any kind.
    pub kept: HashMap<String, SType>,
    /// The kind of what each effect gives, said or found, but for one of any kind.
    pub gives: HashMap<String, SType>,
    /// The fields of each record at a version it had before, by its name and the version, as the steps of its
    /// migrations read and make them.
    pub made: HashMap<(String, i64), Vec<(String, SType)>>,
    /// What `sky.json` names the program, which its page is titled until a view says otherwise.
    pub name: String,
    /// The language `sky.json` says the views are written in, which a page with no texts of a language is in.
    pub language: Option<String>,
    /// The style of each package the program uses.
    pub styles: Ordered<String>,
    /// The files the views import: each address and the path of its file.
    pub assets: Ordered<String>,
    /// The stylesheets the page loads.
    pub sheets: Vec<String>,
    /// The fonts.
    pub fonts: Vec<String>,
    /// The texts views read, by the set that names them.
    pub texts: Ordered<Texts>,
}

macro_rules! by_name {
    ($name:ident, $mut_name:ident, $map:ident, $variant:ident, $ty:ty, $doc:literal) => {
        #[doc = $doc]
        #[must_use]
        pub fn $name(&self, name: &str) -> Option<&$ty> {
            match &self.items[*self.$map.get(name)?].kind {
                ItemKind::$variant(decl) => Some(decl),
                _ => None,
            }
        }

        #[doc = $doc]
        pub fn $mut_name(&mut self, name: &str) -> Option<&mut $ty> {
            let at = *self.$map.get(name)?;
            match &mut self.items[at].kind {
                ItemKind::$variant(decl) => Some(decl),
                _ => None,
            }
        }
    };
}

impl Program {
    /// Whether a name is a shared list, which is read by its rows.
    #[must_use]
    pub fn is_collection(&self, name: &str) -> bool {
        self.shared_of(name).is_some_and(|shared| matches!(shared.init.kind, ExprKind::List(_)))
    }

    /// The nearest of the program's names to a word that is none of them. The program knows a name as `orders.place`: a
    /// module writes its own by itself, `place`, and a file one that it imports by the name it gives it.
    pub fn near<'n>(&self, span: &Span, word: &str, names: impl IntoIterator<Item = &'n str>) -> Slip {
        let module = span.file().and_then(|file| file.strip_suffix(".sky")).unwrap_or_default().replace('/', ".");
        let brought = self.brought_to(span);
        let all: Vec<&str> = names.into_iter().collect();
        let mut here: Vec<&str> = Vec::new();
        for name in all.iter().filter(|_| !word.contains('.')) {
            let own = name.strip_prefix(module.as_str()).and_then(|name| name.strip_prefix('.'));
            here.extend(own.or_else(|| brought?.names.get(*name).map(String::as_str)));
        }
        slip(span, word, all.into_iter().chain(here))
    }

    /// What the file of a place brings by its imports.
    #[must_use]
    pub fn brought_to(&self, span: &Span) -> Option<&Brought> {
        self.brought.get(&span.file().map(str::to_string))
    }

    /// A name that nothing declares, of what it is said to be, an effect or a view: the mistake, with the one of those
    /// declared that was probably meant.
    pub fn unknown<'n>(
        &self,
        what: &str,
        name: &str,
        span: &Span,
        names: impl IntoIterator<Item = &'n str>,
    ) -> CompileError {
        self.near(span, name, names).told(span, format!("unknown {what} {name}"))
    }

    /// A field that a record does not have: the mistake, with the one that was probably meant.
    #[must_use]
    pub fn not_a_field(&self, name: &str, record: &ast::Record, span: &Span) -> CompileError {
        let near = slip(span, name, record.fields.iter().map(|field| field.name.as_str()));
        near.told(span, format!("{name} is not a field of {}", record.name))
    }

    /// What to write where a file names a module of the program that it does not import, by the last part of its name:
    /// what it imports of the module by name is read by its name alone, and the module is reached when it is imported.
    #[must_use]
    pub fn import_of(&self, span: &Span, name: &str) -> Option<String> {
        if let Some(by_name) = self.imported_by_name(span, name) {
            return Some(by_name);
        }
        let declared = [&self.effects, &self.pures, &self.shared, &self.records, &self.enums];
        let module = declared.iter().flat_map(|names| names.keys()).find_map(|full| {
            let (module, _) = full.rsplit_once('.')?;
            (module.rsplit('.').next() == Some(name)).then_some(module)
        })?;
        Some(format!("{name} is a module, which this file reaches when it imports it: import {module}"))
    }

    // What to write where a file names a module of which it imports something by its name, `import shades { darker }`
    // and `shades.darker(x)` or `shades.lighter(x)`: what it imports so is read by its name alone, and what else the
    // module has after the file imports the module. None when it imports nothing of the module so.
    fn imported_by_name(&self, span: &Span, module: &str) -> Option<String> {
        let of_module = |full: &str| full.rsplit_once('.').is_some_and(|(of, _)| of.rsplit('.').next() == Some(module));
        let brought = self.brought_to(span)?;
        let mut names: Vec<&str> =
            brought.names.iter().filter(|(full, _)| of_module(full)).map(|(_, name)| name.as_str()).collect();
        names.sort_unstable();
        let first = names.first()?;
        let all = names.join(", ");
        Some(format!(
            "this file imports {all} of {module} by name, and reads it by its name alone, {first}; what else {module} \
             has it reaches when it imports the module: import {module}"
        ))
    }

    /// Whether a window of the program may hold a map or a set of the state, of which it is then sent what changed
    /// where it is sent any other value whole: some screen reads a shared name whose kind is a map or a set, or is not
    /// known. The page of a program that shows none does not carry what reads such a change.
    #[must_use]
    pub fn shows_a_table(&self) -> bool {
        let table = |name: &str| self.kept.get(name).is_none_or(|kind| matches!(kind.name.as_str(), "Map" | "Set"));
        self.reads.values().flat_map(Ordered::keys).any(|name| self.shared.contains(name) && table(name))
    }

    /// Whether a window of the program may hold the rows of a flow, of which it is then sent what changed: some screen
    /// reads a flow. The page of a program that shows none does not carry what reads such a change.
    #[must_use]
    pub fn shows_rows(&self) -> bool {
        self.reads.values().flat_map(Ordered::keys).any(|name| self.flows.contains(name))
    }

    /// Whether a window may read a time zone: a `Zoned` or a `Zone` is in what the program keeps or an effect takes,
    /// which a window may be sent, or an expression that is not of the server alone gives one.
    #[must_use]
    pub fn window_zones(&self) -> bool {
        fn written(ty: &SType) -> bool {
            ty.find(&|part| part.name == "Zoned" || part.name == "Zone").is_some()
        }
        fn found(ty: &Ty) -> bool {
            matches!(ty.kind, TyKind::Zoned | TyKind::Zone) || ty.holds().into_iter().any(found)
        }
        let kept = self.records.keys().chain(self.enums.keys()).flat_map(|name| self.parts_of(name));
        let taken = self.effects().flat_map(|effect| &effect.params);
        if kept.chain(taken.map(|param| &param.ty)).chain(self.kept.values()).any(written) {
            return true;
        }
        let server = |item: &Item| {
            matches!(
                item.kind,
                ItemKind::Effect(_)
                    | ItemKind::Test(_)
                    | ItemKind::Migrate(_)
                    | ItemKind::Invariant(_)
                    | ItemKind::Every(_)
            )
        };
        let mut any = false;
        for item in self.items.iter().filter(|item| !server(item)) {
            super::walk::walk_item(item, &mut |e| any |= self.types.get(&e.id).is_some_and(found));
        }
        any
    }

    /// The record that a row of a kind is of: itself, or the one that a view shows and a message sends.
    #[must_use]
    pub fn record_behind(&self, name: &str) -> Option<&ast::Record> {
        self.record(self.shown_of(name).map_or(name, |(of, _)| &of.name))
    }

    /// What a view shows, and what a message sends: the kind of the record, and the names of its fields.
    #[must_use]
    pub fn shown_of(&self, name: &str) -> Option<(&SType, &[ast::Named])> {
        let view = self.view(name).map(|view| (&view.of, view.fields.as_slice()));
        view.or_else(|| self.message(name).map(|message| (&message.of, message.fields.as_slice())))
    }

    /// The fields that a row of a kind has of its record: all of them, or those that a view shows and a message sends.
    pub fn fields_of(&self, name: &str) -> impl Iterator<Item = &ast::Field> {
        let shown = self.shown_of(name).map(|(_, fields)| fields);
        let all = self.record_behind(name).into_iter().flat_map(|record| &record.fields);
        all.filter(move |field| shown.is_none_or(|shown| ast::is_named(shown, &field.name)))
    }

    /// The kinds that a value of a declared kind is made of: those of the fields of a record, or of the row that a view
    /// shows and a message sends, and those that the tags of an enum hold.
    pub fn parts_of(&self, name: &str) -> impl Iterator<Item = &SType> {
        let given = self.shown_of(name).into_iter().flat_map(|(of, _)| &of.args);
        let copied = self.view(name).into_iter().flat_map(|view| &view.lookups).filter_map(|lookup| {
            let rows = replica_record(self, &lookup.replica)?;
            Some(&self.record(&rows.name)?.fields.iter().find(|field| field.name == lookup.field)?.ty)
        });
        let held = self.enum_of(name).into_iter().flat_map(|one| one.tags.iter().flat_map(|tag| &tag.holds));
        self.fields_of(name).map(|field| &field.ty).chain(given).chain(copied).chain(held)
    }

    /// The kinds that a record or an enum takes, by its name: none of any other name.
    #[must_use]
    pub fn kinds_of(&self, name: &str) -> &[KindParam] {
        self.record(name).map(|one| one.kinds.as_slice()).or_else(|| Some(&self.enum_of(name)?.kinds)).unwrap_or(&[])
    }

    /// The name of every kind that a value of these kinds has in it, theirs among them, however far in, each once.
    #[must_use]
    pub fn reached<'p>(&'p self, kinds: impl IntoIterator<Item = &'p SType>) -> Vec<&'p str> {
        let mut out = Vec::new();
        let mut met = HashSet::new();
        let mut left: Vec<&SType> = kinds.into_iter().collect();
        left.reverse();
        while let Some(kind) = left.pop() {
            // What a kind taken stands for is among the ones given, which are read beside it.
            if kind.taken().is_some() {
                continue;
            }
            left.extend(kind.args.iter().rev());
            if met.insert(kind.name.as_str()) {
                out.push(kind.name.as_str());
                let at = left.len();
                left.extend(self.parts_of(&kind.name));
                left[at..].reverse();
            }
        }
        out
    }

    /// As `reached`, of a kind the checker found: the records and the enums in it, and what they are made of.
    #[must_use]
    pub fn reached_by<'p>(&'p self, ty: &'p Ty) -> Vec<&'p str> {
        match &ty.kind {
            TyKind::Rec(of) | TyKind::Tag(Some(of)) => {
                let mut out = self.reached(self.parts_of(&of.name));
                if !out.contains(&of.name.as_str()) {
                    out.insert(0, &of.name);
                }
                out.extend(of.args.iter().flat_map(|of| self.reached_by(of)));
                out
            }
            _ => ty.holds().into_iter().flat_map(|of| self.reached_by(of)).collect(),
        }
    }

    /// A tag by its name, as its enum declares it.
    #[must_use]
    pub fn tag(&self, name: &str) -> Option<&ast::Tag> {
        self.enum_of(self.tags.get(name)?)?.tag(name)
    }

    /// The version of a record: 1 until the program migrates it.
    #[must_use]
    pub fn version_of(&self, record: &str) -> i64 {
        self.version.get(record).copied().unwrap_or(1)
    }

    /// Whether a name is an enum whose tags hold nothing, each of which is then a name and no more.
    #[must_use]
    pub fn is_plain(&self, name: &str) -> bool {
        self.enum_of(name).is_some_and(ast::Enum::plain)
    }

    by_name!(shared_of, shared_of_mut, shared, Shared, ast::Shared, "A shared value by its name.");
    by_name!(record, record_mut, records, Record, ast::Record, "A record by its name.");
    by_name!(view, view_mut, views, View, ast::View, "A view by its name.");
    by_name!(message, message_mut, messages, Message, ast::Message, "A message by its name.");
    by_name!(pure, pure_mut, pures, Pure, ast::Pure, "A pure by its name.");
    by_name!(effect, effect_mut, effects, Effect, ast::Effect, "An effect by its name.");
    by_name!(flow, flow_mut, flows, Flow, ast::Flow, "A flow by its name.");
    by_name!(enum_of, enum_of_mut, enums, Enum, ast::Enum, "An enum by its name.");
    by_name!(component, component_mut, components, Component, ast::Component, "A component by its name.");
    by_name!(widget, widget_mut, widgets, Widget, ast::Widget, "A widget by its name.");
    by_name!(purpose, purpose_mut, purposes, Purpose, ast::Purpose, "A purpose by its name.");

    /// A screen by its name.
    #[must_use]
    pub fn screen(&self, name: &str) -> Option<&ast::Screen> {
        match &self.items[*self.screens.get(name)?].kind {
            ItemKind::Screen(screen) => Some(screen),
            _ => None,
        }
    }

    /// A screen by its name, to change.
    pub fn screen_mut(&mut self, name: &str) -> Option<&mut ast::Screen> {
        let at = *self.screens.get(name)?;
        match &mut self.items[at].kind {
            ItemKind::Screen(screen) => Some(screen),
            _ => None,
        }
    }

    /// The effects, in the order the program writes them.
    pub fn effects(&self) -> impl Iterator<Item = &ast::Effect> {
        self.effects.values().filter_map(|at| match &self.items[*at].kind {
            ItemKind::Effect(effect) => Some(effect),
            _ => None,
        })
    }

    /// The secrets, in order.
    pub fn secrets(&self) -> impl Iterator<Item = &ast::Secret> {
        self.secrets.iter().filter_map(|at| match &self.items[*at].kind {
            ItemKind::Secret(secret) => Some(&**secret),
            _ => None,
        })
    }

    /// The other systems the program reaches, in order: its secrets but those that are a text of the environment, which
    /// it checks something by.
    pub fn systems(&self) -> impl Iterator<Item = &ast::Secret> {
        self.secrets().filter(|secret| secret.source != ast::Source::Env)
    }

    /// A secret by its name.
    #[must_use]
    pub fn secret(&self, name: &str) -> Option<&ast::Secret> {
        self.secrets().find(|secret| secret.name == name)
    }

    /// The gates, in order.
    pub fn gates(&self) -> impl Iterator<Item = (&Item, &ast::Gate)> {
        self.gates.iter().filter_map(|at| match &self.items[*at].kind {
            ItemKind::Gate(gate) => Some((&self.items[*at], gate)),
            _ => None,
        })
    }

    /// The item at a place of the index.
    #[must_use]
    pub fn item(&self, at: usize) -> &Item {
        &self.items[at]
    }

    /// The span an item is placed at, by the place of the index.
    #[must_use]
    pub fn span(&self, at: usize) -> &Span {
        &self.items[at].span
    }

    /// The kind the checker found for an expression.
    #[must_use]
    pub fn type_of(&self, expr: &Expr) -> Option<&Ty> {
        self.types.get(&expr.id)
    }
}
