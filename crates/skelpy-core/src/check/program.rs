//! A program as the checker knows it: its items, and each kind of declaration by its name, in the order they are
//! written, with what the checks find of it.

use super::types::Ty;
use crate::errors::Span;
use crate::syntax::ast::{self, Expr, Item, ItemKind};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The ceiling of the rows a flow may send, above any limit the program declares.
pub const FLOW_CAP: i64 = 100;

/// The most items a `for` in an effect walks: each may send a message, and a caller has at most 100 waiting.
pub const FOR_CAP: i64 = 100;

/// A map that keeps the order its keys were first given, as JavaScript's `Map` does: what the checks say in that order
/// is said the same in every build.
#[derive(Clone, Debug)]
pub struct Ordered<V> {
    entries: Vec<(String, V)>,
    at: HashMap<String, usize>,
}

impl<V> Default for Ordered<V> {
    fn default() -> Self {
        Ordered { entries: Vec::new(), at: HashMap::new() }
    }
}

impl<V> Ordered<V> {
    /// The value of a key.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&V> {
        self.at.get(key).map(|at| &self.entries[*at].1)
    }

    /// The value of a key, to change.
    pub fn get_mut(&mut self, key: &str) -> Option<&mut V> {
        self.at.get(key).map(|at| &mut self.entries[*at].1)
    }

    /// Whether the key is there.
    #[must_use]
    pub fn contains(&self, key: &str) -> bool {
        self.at.contains_key(key)
    }

    /// Sets the value of a key: one already there keeps its place.
    pub fn insert(&mut self, key: impl Into<String>, value: V) {
        let key = key.into();
        if let Some(at) = self.at.get(&key) {
            self.entries[*at].1 = value;
        } else {
            self.at.insert(key.clone(), self.entries.len());
            self.entries.push((key, value));
        }
    }

    /// The keys, in their order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.entries.iter().map(|(key, _)| key.as_str())
    }

    /// The values, in their order.
    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.entries.iter().map(|(_, value)| value)
    }

    /// The values, in their order, to change.
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.entries.iter_mut().map(|(_, value)| value)
    }

    /// The keys and the values, in their order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &V)> {
        self.entries.iter().map(|(key, value)| (key.as_str(), value))
    }

    /// How many there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// What a pure reads: its arguments alone, what a window sees, or what only the server holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PureKind {
    /// Its arguments alone.
    Closed,
    /// What a window may see.
    View,
    /// What only the server holds.
    Server,
}

/// How an effect holds what it needs while it runs: alone, or beside others that hold rows of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Alone.
    Exclusive,
    /// Beside the calls that hold other rows of it.
    Intent,
}

/// What an effect holds while it runs: a scalar (level 0), a collection (2), or a row of one (3), by the parameter that
/// names the row.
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
    /// The parameter that names the row.
    pub param: Option<String>,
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
    /// The aggregate.
    pub expr: Expr,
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

impl PartialEq for Ordered<String> {
    fn eq(&self, other: &Self) -> bool {
        self.entries == other.entries
    }
}

impl Eq for Ordered<String> {}

/// The texts a view reads, by the files that hold them: the languages in their order, and each one's texts.
#[derive(Clone, Debug, Default)]
pub struct Texts {
    /// The languages.
    pub languages: Vec<String>,
    /// Each language's texts as their parts: a text, or the place of an argument.
    pub table: BTreeMap<String, BTreeMap<String, Vec<TextPart>>>,
}

/// A part of a text a view reads: text, or the place of an argument.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextPart {
    /// Text.
    Lit(String),
    /// The argument at this place.
    Arg(usize),
}

/// A program as the checker knows it.
#[derive(Debug, Default)]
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
    /// The widgets the views import.
    pub widgets: Ordered<usize>,
    /// The components.
    pub components: Ordered<usize>,
    /// The version of each record.
    pub version: HashMap<String, i64>,
    /// The tests.
    pub tests: Vec<usize>,
    /// The rules of the state.
    pub invariants: Vec<usize>,
    /// What each pure reads.
    pub pure_kind: HashMap<String, PureKind>,
    /// The names the log knew, each to the name of the declaration now.
    pub renames: Ordered<String>,
    /// The names the log knew that the program gave up.
    pub retired: Ordered<()>,
    /// The names each screen keeps for its window.
    pub windows: Ordered<Ordered<WindowName>>,
    /// The shared names and flows a screen reads, and of a shared record the fields it reads, or none for all.
    pub reads: Ordered<Ordered<Option<Vec<String>>>>,
    /// The totals of each screen's flows, by the name a window receives each under.
    pub totals: Ordered<Total>,
    /// The kind the checker found for each expression, by its name.
    pub types: HashMap<u32, Ty>,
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

    /// The secrets, in order.
    pub fn secrets(&self) -> impl Iterator<Item = &ast::Secret> {
        self.secrets.iter().filter_map(|at| match &self.items[*at].kind {
            ItemKind::Secret(secret) => Some(&**secret),
            _ => None,
        })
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
