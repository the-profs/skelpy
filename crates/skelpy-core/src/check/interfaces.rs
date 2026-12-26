//! What a kind can do, said once, `interface Shape { pure area(self) -> Float }`, and how each kind does it, `implement
//! Shape for Circle { ... }`. Each pure of an implementation is a pure of the program, under a name that no program
//! writes, and so is each pure an interface asks for, which is given any kind that has the interface: a call of it is a
//! call of the one of the kind it is given, which `versions.rs` writes once the kinds are known.

use super::library::kinds_with;
use super::program::Program;
use super::schema::same_kind;
use super::types::{Ask, Ty, TyKind, is_kind};
use crate::errors::suggest::{Slip, slip};
use crate::errors::{CompileError, Found, Result, Span};
use crate::hash::sha256_hex;
use crate::ordered::Ordered;
use crate::syntax::ast::{
    self, Expr, ExprKind, Implement, Interface, Item, ItemKind, KindParam, Lines, Named, Param, Pure, SELF, SType,
    Signature,
};
use crate::syntax::show::{AGAIN, show_asked, show_signature, show_type};
use crate::text::own_name;
use crate::value::number::Number;
use std::collections::{HashMap, HashSet};

/// The interfaces of a program, and the kinds that have each.
#[derive(Clone, Debug, Default)]
pub struct Interfaces {
    all: Ordered<Interface>,
    /// How each kind has an interface, by the interface and by the kind (`head`).
    has: HashMap<String, HashMap<String, Implementation>>,
    /// The interfaces that ask for a pure, by its name.
    asking: HashMap<String, Vec<String>>,
    /// The interfaces that only their own files see.
    private: HashSet<String>,
    seen: Seen,
}

/// The interfaces that each file sees, its own and those it imports: each by its name in the program, with the name that
/// the file has for it.
pub type Seen = HashMap<Option<String>, HashMap<String, String>>;

/// How a kind has an interface.
#[derive(Clone, Debug)]
pub struct Implementation {
    /// The kinds it takes, `implement Shape for Group[T: Shape]`.
    pub kinds: Vec<KindParam>,
    /// Where it is.
    pub span: Span,
}

impl Interfaces {
    /// An interface by its name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Interface> {
        self.all.get(name)
    }

    /// Each interface with each pure that it asks for, by their names.
    pub fn pures(&self) -> impl Iterator<Item = (&str, &str)> {
        self.all.iter().flat_map(|(name, one)| one.pures.iter().map(move |pure| (name, pure.name.as_str())))
    }

    /// How a kind has an interface, when the program says.
    #[must_use]
    pub fn of(&self, interface: &str, kind: &Ty) -> Option<&Implementation> {
        self.has.get(interface)?.get(&head(kind)?)
    }

    /// The interfaces of the program that ask for a pure of this name, in the order they are written.
    #[must_use]
    pub fn asking(&self, pure: &str) -> &[String] {
        self.asking.get(pure).map_or(&[], Vec::as_slice)
    }

    /// The name that the file of a place has for an interface: its own, or one that it imports.
    #[must_use]
    pub fn seen(&self, interface: &str, from: &Span) -> Option<&str> {
        self.seen.get(&from.file().map(str::to_string))?.get(interface).map(String::as_str)
    }

    /// The kinds that have an interface which only its own file sees, so that no other gives it to one; none of an
    /// interface that a file may import.
    #[must_use]
    pub fn closed(&self, interface: &str) -> Option<Vec<&str>> {
        self.private.contains(interface).then(|| {
            let mut kinds: Vec<&str> =
                self.has.get(interface).into_iter().flat_map(HashMap::keys).map(|kind| own_name(kind)).collect();
            kinds.sort_unstable();
            kinds
        })
    }

    /// What makes the file of a place see an interface that it does not.
    #[must_use]
    pub fn to_see(&self, interface: &str) -> String {
        let name = own_name(interface);
        match interface.rsplit_once('.') {
            Some((module, _)) if !self.private.contains(interface) => format!("import {module} {{ {name} }}"),
            _ => format!("its file exports it first, export interface {name}"),
        }
    }
}

/// A name that no program writes, of a pure the checker makes of one that it does: `total` for the kinds `said`. It is
/// the same for the same kinds, whatever else the program holds, as what is known of a program by its text is.
#[must_use]
pub fn made_name(of: &str, said: &str) -> String {
    let digits = &sha256_hex(said.as_bytes())[..15];
    // One more than what it is, as the number of a name made of another starts from 1.
    format!("{of}{AGAIN}{}", u64::from_str_radix(digits, 16).expect("hex digits") + 1)
}

/// The name of the pure that an interface asks for, `Shape.area`, which is given a value of any kind that has it.
#[must_use]
pub fn asked_name(interface: &str, pure: &str) -> String {
    made_name(&format!("{interface}.{pure}"), SELF)
}

/// The name of the pure of an implementation, by the kind it is for as the implementation writes it, `Group[T]`.
#[must_use]
pub fn implemented_name(interface: &str, pure: &str, head: &str) -> String {
    made_name(&format!("{interface}.{pure}"), head)
}

/// What an implementation is for: a kind by its name, and by its currency an amount.
#[must_use]
pub fn head(kind: &Ty) -> Option<String> {
    Some(match &kind.kind {
        TyKind::Rec(of) | TyKind::Tag(Some(of)) => of.name.clone(),
        TyKind::Number(number) => number.name().into(),
        TyKind::Money(Some(currency)) => format!("Money[{currency}]"),
        TyKind::Text => "Text".into(),
        TyKind::Bool => "Bool".into(),
        TyKind::Id => "Id".into(),
        TyKind::Time => "Time".into(),
        TyKind::Duration => "Duration".into(),
        TyKind::Date => "Date".into(),
        TyKind::TimeOfDay => "TimeOfDay".into(),
        TyKind::Zoned => "Zoned".into(),
        TyKind::Zone => "Zone".into(),
        TyKind::Bytes => "Bytes".into(),
        TyKind::List(_) => "List".into(),
        TyKind::Map(..) => "Map".into(),
        TyKind::Set(_) => "Set".into(),
        _ => return None,
    })
}

/// Why a kind that says something of the value it holds has no interface, and what to do.
#[must_use]
pub fn without(kind: &str, interface: &str) -> Option<(String, String)> {
    match kind {
        "Option" | "Result" => {
            let reason = format!("{kind} holds a value or none, and has no interface of its own");
            Some((reason, format!("test it, and use the {interface} of what it holds")))
        }
        "Replica" | "Personal" => {
            let reason = format!("{kind} says where a value came from, and is no kind of its own");
            Some((reason, format!("implement {interface} for the kind that it holds")))
        }
        _ => None,
    }
}

/// The kinds that an implementation for a kind takes, as it writes them: `[K: Key, V]` of a `Map`, and `[T]` of any
/// other that takes one; each that is not a key asked for `also`, when it is said.
#[must_use]
pub fn taking(kind: &str, count: usize, also: Option<&str>) -> String {
    let one = |name: &str| also.map_or_else(|| name.to_string(), |also| format!("{name}: {also}"));
    match (kind, count) {
        ("Set", _) => format!("[T: Key{}]", also.map(|also| format!(" + {also}")).unwrap_or_default()),
        ("Map", _) => format!("[K: Key, {}]", one("V")),
        (_, 0) => String::new(),
        (_, 1) => format!("[{}]", one("T")),
        _ => format!("[{}]", ('A'..='Z').take(count).map(|name| one(&name.to_string())).collect::<Vec<_>>().join(", ")),
    }
}

// The same of a kind as an implementation writes it.
fn head_said(of: &SType) -> String {
    match of.args.first() {
        Some(currency) if of.name == "Money" => format!("Money[{}]", currency.name.to_uppercase()),
        _ => of.name.clone(),
    }
}

// The kinds that each record and each enum of the program takes, by its name.
type Takes = HashMap<String, Vec<KindParam>>;

/// Each pure of an implementation, and each that an interface asks for, made a pure of the program, beside the items
/// that say them.
///
/// # Errors
///
/// Every interface that is asked for and is none, and every implementation that is not one of its interface.
pub(super) fn settle_interfaces(items: &mut Vec<Item>, seen: Seen) -> Result<Interfaces> {
    let mut found = Found::default();
    let mut out = Interfaces { seen, ..Interfaces::default() };
    for item in items.iter() {
        let ItemKind::Interface(one) = &item.kind else { continue };
        for pure in &one.pures {
            out.asking.entry(pure.name.clone()).or_default().push(one.name.clone());
        }
        if !item.exported {
            out.private.insert(one.name.clone());
        }
        out.all.insert(one.name.clone(), one.clone());
    }
    let takes: Takes = (items.iter())
        .filter_map(|item| match &item.kind {
            ItemKind::Record(ast::Record { name, kinds, .. }) | ItemKind::Enum(ast::Enum { name, kinds, .. }) => {
                Some((name.clone(), kinds.clone()))
            }
            _ => None,
        })
        .collect();
    for item in items.iter() {
        if let ItemKind::Record(ast::Record { kinds, .. })
        | ItemKind::Enum(ast::Enum { kinds, .. })
        | ItemKind::Pure(Pure { kinds, .. })
        | ItemKind::Implement(Implement { kinds, .. }) = &item.kind
        {
            for (at, one) in kinds.iter().flat_map(|kind| kind.asks.iter().enumerate().map(move |(at, _)| (at, kind))) {
                asked_for(&out, one, at, &mut found);
            }
        }
    }
    let mut made = Vec::new();
    for item in items.iter_mut() {
        match &mut item.kind {
            ItemKind::Interface(one) => made.extend(one.pures.iter().map(|pure| asked_pure(&one.name, pure))),
            ItemKind::Implement(one) => {
                let pures = std::mem::take(&mut one.pures);
                if check_one(&mut out, one, &pures, &takes, &item.span, &mut found) {
                    let head = head_said(&one.of);
                    made.extend(pures.into_iter().map(|mut item| {
                        if let ItemKind::Pure(pure) = &mut item.kind {
                            pure.name = implemented_name(&one.interface.name, &pure.name, &head);
                            pure.kinds.clone_from(&one.kinds);
                        }
                        item
                    }));
                }
            }
            _ => {}
        }
    }
    items.extend(made);
    found.settle().map(|()| out)
}

// The interface that a kind asks for at a place among those it asks for: one of the program or of the language, once.
fn asked_for(all: &Interfaces, kind: &KindParam, at: usize, found: &mut Found) {
    let Named { name, span } = &kind.asks[at];
    if kind.asks[..at].iter().any(|one| one.name == *name) {
        found.err(span, format!("{} asks for {name} twice", kind.name), None);
    } else if all.get(name).is_none() && Ask::of(name).is_none() {
        unknown(all, name, span, found);
    }
}

fn unknown(all: &Interfaces, name: &str, span: &Span, found: &mut Found) {
    let near = slip(span, name, all.all.keys().chain(Ask::ALL.map(Ask::name)));
    let one = || format!("interface {} {{ pure area(self) -> Float }}, in this file or imported", own_name(name));
    let help = Some(near.help.unwrap_or_else(one));
    found.push(Slip { help, ..near }.told(span, format!("unknown interface {name}")));
}

// A pure that an interface asks for, given a value of any kind that has it. Nothing runs it, as each call of it is one
// of the pure of the kind it is given; its body, a call of itself, is of the kind that it gives and says nothing else.
fn asked_pure(interface: &str, asked: &Signature) -> Item {
    let name = asked_name(interface, &asked.name);
    let one = |param: &Param| Expr::new(param.span.clone(), ExprKind::Name(param.name.clone()));
    let args = asked.params.iter().map(one).collect();
    let body = Expr::new(asked.span.clone(), ExprKind::Call { name: name.clone(), args, as_: None, in_: None });
    let asks = vec![Named { name: interface.to_string(), span: asked.span.clone() }];
    let kinds = vec![KindParam { name: SELF.into(), asks, span: asked.span.clone() }];
    let (params, ret) = (asked.params.clone(), asked.ret.clone());
    let pure = Pure { name, kinds, params, ret, body, purposes: None, declassify_rows: Vec::new() };
    Item { span: asked.span.clone(), kind: ItemKind::Pure(pure), exported: false, lines: Lines::default() }
}

// Holds an implementation to its interface, and keeps it. Whether its pures can be read as those of its kind.
fn check_one(
    all: &mut Interfaces,
    one: &Implement,
    pures: &[Item],
    takes: &Takes,
    at: &Span,
    found: &mut Found,
) -> bool {
    let (Named { name: interface, span }, kind) = (&one.interface, show_type(&one.of));
    if Ask::of(interface).is_some() {
        let help = "a kind of the program is given to what sorts, counts, or shows it with a function, |a| a.name";
        found.err(
            span,
            format!("{interface} is of the language, which says the kinds that have it"),
            Some(help.into()),
        );
        return false;
    }
    let Some(asked) = all.get(interface).cloned() else {
        unknown(all, interface, span, found);
        return false;
    };
    if let Some((reason, help)) = no_implementation(one, takes) {
        found.err(&one.of.span, reason, Some(help));
        return false;
    }
    let head = head_said(&one.of);
    if let Some(first) = all.has.get(interface).and_then(|has| has.get(&head)) {
        let help = format!("the first is on {}, and a kind has an interface in one way", first.span.said_from(at));
        found.err(at, format!("{interface} is implemented for {kind} twice"), Some(help));
        return false;
    }
    let mut given: HashMap<&str, &Span> = HashMap::new();
    for item in pures {
        let ItemKind::Pure(pure) = &item.kind else { continue };
        if given.insert(&pure.name, &item.span).is_some() {
            found.err(&item.span, format!("{} is given twice in {interface} for {kind}", pure.name), None);
        }
        let Some(want) = asked.pures.iter().find(|want| want.name == pure.name) else {
            let names = asked.pures.iter().map(|pure| pure.name.as_str());
            let near = slip(&item.span, &pure.name, names.clone());
            let mut err = CompileError::new(item.span.clone(), format!("{interface} asks for no pure {}", pure.name));
            let listed = || {
                format!(
                    "{interface} asks for {}; a pure of its own is written beside it",
                    names.collect::<Vec<_>>().join(", ")
                )
            };
            err.help = Some(near.help.unwrap_or_else(listed));
            err.replace = near.replace;
            found.push(err);
            continue;
        };
        let want = Signature {
            params: want.params.iter().map(|param| Param { ty: own(&param.ty, &one.of), ..param.clone() }).collect(),
            ret: own(&want.ret, &one.of),
            ..want.clone()
        };
        if !as_asked(&want, pure) {
            let reason = format!("{} of {kind} is not as {interface} asks for it", pure.name);
            found.err(&item.span, reason, Some(show_signature(&want)));
        }
        if has_method(&one.of, &pure.name) {
            let reason = format!("{kind} has a method {} already, so x.{0}() would be one of two", pure.name);
            found.err(&item.span, reason, Some("give the pure of the interface another name".into()));
        }
    }
    let missing: Vec<&Signature> = asked.pures.iter().filter(|want| !given.contains_key(want.name.as_str())).collect();
    if !missing.is_empty() {
        let names = missing.iter().map(|want| want.name.as_str()).collect::<Vec<_>>().join(", ");
        let help = missing.iter().map(|want| show_signature(want)).collect::<Vec<_>>().join(", ");
        found.err(at, format!("{interface} asks {kind} for {names} too"), Some(help));
    }
    let has = Implementation { kinds: one.kinds.clone(), span: at.clone() };
    all.has.entry(interface.clone()).or_default().insert(head, has);
    true
}

// Why a kind has no interface, and what to write: an implementation is for a record or an enum of the program, or for a
// kind of the language whose values are data on their own.
fn no_implementation(one: &Implement, takes: &Takes) -> Option<(String, String)> {
    let (interface, name) = (&one.interface.name, &one.of.name);
    let whole = |kinds: &str| format!("implement {interface} for {name}{kinds} {{ ... }}");
    if let Some(without) = without(name, interface) {
        return Some(without);
    }
    let count = match name.as_str() {
        "Money" if one.of.args.len() == 1 => return None,
        "Money" => return Some(("Money names its currency".into(), whole("[eur]"))),
        "List" | "Set" => 1,
        "Map" => 2,
        _ if is_kind(name) => 0,
        _ => takes.get(name)?.len(),
    };
    if one.kinds.len() == count {
        return None;
    }
    let kinds = takes.get(name).map_or_else(|| taking(name, count, None), |kinds| show_asked(kinds));
    let reason = match count {
        0 => format!("{name} takes no kind"),
        1 => format!("{name} takes one kind, and {interface} is implemented for every {name}, whatever it holds"),
        _ => format!("{name} takes {count} kinds, and {interface} is implemented for every {name}, whatever it holds"),
    };
    Some((reason, whole(&kinds)))
}

// A kind as an interface says it, with what has the interface where it says `Self`.
fn own(ty: &SType, of: &SType) -> SType {
    if ty.taken() == Some(SELF) {
        return of.clone();
    }
    SType { args: ty.args.iter().map(|arg| own(arg, of)).collect(), ..ty.clone() }
}

// Whether a pure is given and gives what its interface asks for, whatever it calls what it is given.
fn as_asked(want: &Signature, pure: &Pure) -> bool {
    want.params.len() == pure.params.len()
        && same_kind(&want.ret, &pure.ret)
        && want.params.iter().zip(&pure.params).all(|(want, got)| {
            same_kind(&want.ty, &got.ty) && want.personal == got.personal && want.secret == got.secret
        })
}

// Whether the values of a kind of the language have a method of this name.
fn has_method(of: &SType, name: &str) -> bool {
    let family = if Number::of(&of.name).is_some_and(Number::is_whole) { "Int" } else { &of.name };
    kinds_with(name).contains(&family)
}

/// Whether the program is as it is written, with a pure in it that asks something of a kind it takes. A call of the pure
/// of an interface is of no one pure yet, so what a call does not read, or does not send, is not known either.
#[must_use]
pub fn asks(prog: &Program) -> bool {
    prog.items.iter().any(|item| matches!(&item.kind, ItemKind::Pure(pure) if is_asking(pure)))
}

/// Whether a pure asks something of a kind it takes.
#[must_use]
pub fn is_asking(pure: &Pure) -> bool {
    pure.kinds.iter().any(|kind| !kind.asks.is_empty())
}
