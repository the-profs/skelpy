//! What a package promises to the programs that use it, which `skelpy publish` writes and holds the next version to: what
//! the files a program may `use` export, by the names they give it; the records and the enums that these are written
//! with, exported or not, as a program has values of them; and how the kinds a program sees have the interfaces that it
//! sees, whichever file says it. Each is written with the names of the package's declarations, so a file that imports
//! one under another name writes the same.

use skelpy_core::check::modules::{Unit, canonical};
use skelpy_core::check::names::declared_name;
use skelpy_core::check::types::is_kind;
use skelpy_core::syntax::ast::{Field, Item, ItemKind, KindParam, Named, Param, SType, Signature as Asked, Tag};
use skelpy_core::syntax::parser::item_kind;
use skelpy_core::syntax::show::{show_asked, show_names, show_param, show_signature, show_tag, show_type};
use skelpy_core::text::own_name;
use std::collections::{HashMap, HashSet, VecDeque};

/// One thing that a package promises, by its kind and its name, with its signature, the shape a program relies on.
pub struct Signature {
    /// `pure`, `record`, `implement`.
    pub kind: String,
    /// The name a program has for it, after the package's, `rounding.round`.
    pub name: String,
    /// `pure round(n: Decimal) -> Int`.
    pub shape: String,
    /// Whether a file exports it, or it is what one that is exported is written with.
    pub exported: bool,
}

/// What a package promises, and the records of it that a program may keep rows of, by their names in the whole program.
/// `units` are its files, and `items` what they declare, linked, with what the package uses.
pub fn promised(package: &str, units: &[Unit], items: &[Item]) -> (Vec<Signature>, HashSet<String>) {
    let by_name: HashMap<&str, &Item> =
        items.iter().filter_map(|item| Some((declared_name(&item.kind)?, item))).collect();
    let mut out = Vec::new();
    // The declarations that a program sees, by their names in the whole program, and those whose kinds are to be read.
    let mut seen: HashSet<&str> = HashSet::new();
    let mut left: VecDeque<&Item> = VecDeque::new();
    for unit in units.iter().filter(|unit| !unit.internal && unit.pkg.as_deref() == Some(package)) {
        for (name, whole) in exported(unit, units) {
            let Some((of, item)) = by_name.get_key_value(whole.as_str()) else { continue };
            // A component is named by its file, which is its name.
            let file = if unit.view { None } else { of_package(package, &unit.path) };
            let name = file.map_or_else(|| name.clone(), |file| format!("{file}.{name}"));
            out.push(Signature {
                kind: item_kind(&item.kind).into(),
                name,
                shape: Written(package).shape(item),
                exported: true,
            });
            if seen.insert(of) {
                left.push_back(item);
            }
        }
    }
    while let Some(item) = left.pop_front() {
        for name in named_in(item) {
            let Some((of, item)) = by_name.get_key_value(name) else { continue };
            if !seen.insert(of) {
                continue;
            }
            left.push_back(item);
            // What another package declares is that one's promise. An interface that a program does not name is promised
            // by the kinds that have it.
            if let Some(own) = of_package(package, of)
                && matches!(item.kind, ItemKind::Record(_) | ItemKind::Enum(_))
            {
                out.push(Signature {
                    kind: item_kind(&item.kind).into(),
                    name: own.into(),
                    shape: Written(package).shape(item),
                    exported: false,
                });
            }
        }
    }
    let known = |name: &str| is_kind(name) || seen.contains(name) || of_package(package, name).is_none();
    for item in items {
        if let ItemKind::Implement(one) = &item.kind
            && item.span.file().is_some_and(|file| units.iter().any(|unit| unit.file.as_deref() == Some(file)))
            && known(&one.interface.name)
            && known(&one.of.name)
        {
            let (interface, of) = (own(package, &one.interface.name), Written(package).kind(&one.of));
            // An amount has an interface by its currency, and any other kind whatever it holds.
            let of = if one.of.name == "Money" { show_type(&of) } else { of.name };
            out.push(Signature {
                kind: item_kind(&item.kind).into(),
                name: format!("{interface} for {of}"),
                shape: format!("implement {interface} for {of}{}", Written(package).kinds(&one.kinds)),
                exported: true,
            });
        }
    }
    let kept = seen
        .into_iter()
        .filter(|name| of_package(package, name).is_some() && matches!(by_name[name].kind, ItemKind::Record(_)));
    let kept = kept.map(str::to_string).collect();
    (out, kept)
}

// The names that a file gives, its own and those it gives again, each with the declaration's name in the whole program.
fn exported(unit: &Unit, units: &[Unit]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for item in unit.items.iter().filter(|item| item.exported) {
        if let ItemKind::Import { module, names: Some(names), .. } = &item.kind {
            let theirs = units.iter().find(|one| one.path == *module).map(|one| exported(one, units));
            for name in names {
                let whole = theirs.iter().flatten().find(|(theirs, _)| *theirs == name.name);
                out.extend(whole.map(|(_, whole)| (name.as_.clone(), whole.clone())));
            }
        } else if let Some(name) = declared_name(&item.kind) {
            let module = if unit.view { unit.pkg.as_deref().unwrap_or_default() } else { &unit.path };
            out.push((name.to_string(), canonical(module, name)));
        }
    }
    out
}

// The kinds, and the interfaces asked of them, that the signature of a declaration is written with.
fn named_in(item: &Item) -> Vec<&str> {
    fn read<'a>(ty: &'a SType, out: &mut Vec<&'a str>) {
        out.push(&ty.name);
        ty.args.iter().for_each(|arg| read(arg, out));
    }
    let mut out = Vec::new();
    let (kinds, types): (&[KindParam], Vec<&SType>) = match &item.kind {
        ItemKind::Pure(pure) => (&pure.kinds, pure.params.iter().map(|param| &param.ty).chain([&pure.ret]).collect()),
        ItemKind::Effect(effect) => (&[], effect.params.iter().map(|param| &param.ty).chain(&effect.ret).collect()),
        ItemKind::Component(component) => (&[], component.params.iter().map(|param| &param.ty).collect()),
        ItemKind::Record(record) => (&record.kinds, record.fields.iter().map(|field| &field.ty).collect()),
        ItemKind::Enum(one) => (&one.kinds, one.tags.iter().flat_map(|tag| &tag.holds).collect()),
        ItemKind::Interface(one) => {
            let types = one.pures.iter().flat_map(|pure| pure.params.iter().map(|param| &param.ty).chain([&pure.ret]));
            (&[], types.collect())
        }
        ItemKind::View(view) => (&[], vec![&view.of]),
        ItemKind::Message(message) => (&[], vec![&message.of]),
        _ => (&[], Vec::new()),
    };
    for ty in types {
        read(ty, &mut out);
    }
    out.extend(kinds.iter().flat_map(|kind| &kind.asks).map(|one| one.name.as_str()));
    out
}

// A name of the package without the package's, and any other as it is.
fn own<'a>(package: &str, name: &'a str) -> &'a str {
    of_package(package, name).unwrap_or(name)
}

fn of_package<'a>(package: &str, name: &'a str) -> Option<&'a str> {
    name.strip_prefix(package)?.strip_prefix('.')
}

// How the package of this name writes its declarations.
struct Written<'a>(&'a str);

impl Written<'_> {
    fn kind(&self, ty: &SType) -> SType {
        let args = ty.args.iter().map(|arg| self.kind(arg)).collect();
        SType { name: own(self.0, &ty.name).to_string(), args, span: ty.span.clone() }
    }

    fn ty(&self, ty: &SType) -> String {
        show_type(&self.kind(ty))
    }

    fn param(&self, param: &Param) -> Param {
        Param { ty: self.kind(&param.ty), ..param.clone() }
    }

    fn params(&self, params: &[Param]) -> String {
        params.iter().map(|param| show_param(&self.param(param))).collect::<Vec<_>>().join(", ")
    }

    // What is asked of a kind is the same in any order.
    fn kinds(&self, kinds: &[KindParam]) -> String {
        let asked = |kind: &KindParam| {
            let name = |one: &Named| Named { name: own(self.0, &one.name).to_string(), ..one.clone() };
            let mut asks: Vec<Named> = kind.asks.iter().map(name).collect();
            asks.sort_by(|a, b| a.name.cmp(&b.name));
            KindParam { asks, ..kind.clone() }
        };
        show_asked(&kinds.iter().map(asked).collect::<Vec<_>>())
    }

    fn asked(&self, pure: &Asked) -> String {
        let params = pure.params.iter().map(|param| self.param(param)).collect();
        show_signature(&Asked { params, ret: self.kind(&pure.ret), ..pure.clone() })
    }

    fn tag(&self, tag: &Tag) -> String {
        let holds = tag.holds.iter().map(|ty| self.kind(ty)).collect();
        show_tag(&Tag { name: own_name(&tag.name).to_string(), holds, ..tag.clone() })
    }

    // The signature of a declaration.
    fn shape(&self, item: &Item) -> String {
        let name = own_name(declared_name(&item.kind).unwrap_or_default());
        match &item.kind {
            ItemKind::Pure(pure) => {
                format!(
                    "pure {name}{}({}) -> {}",
                    self.kinds(&pure.kinds),
                    self.params(&pure.params),
                    self.ty(&pure.ret)
                )
            }
            ItemKind::Effect(effect) => {
                let ret = effect.ret.as_ref().map(|ret| format!(" -> {}", self.ty(ret))).unwrap_or_default();
                format!("effect {name}({}){ret}", self.params(&effect.params))
            }
            ItemKind::Component(component) => format!("component {name}({})", self.params(&component.params)),
            ItemKind::Record(record) => {
                let field = |field: &Field| {
                    let whose = field.personal.as_ref();
                    let name =
                        whose.map_or_else(|| field.name.clone(), |of| format!("personal {} of {of}", field.name));
                    format!("{name}: {}", self.ty(&field.ty))
                };
                let fields: Vec<String> = record.fields.iter().map(field).collect();
                format!("record {name}{} {{ {} }}", self.kinds(&record.kinds), fields.join(", "))
            }
            ItemKind::Enum(one) => {
                let tags: Vec<String> = one.tags.iter().map(|tag| self.tag(tag)).collect();
                format!("enum {name}{} {{ {} }}", self.kinds(&one.kinds), tags.join(", "))
            }
            ItemKind::Interface(one) => {
                let pures: Vec<String> = one.pures.iter().map(|pure| self.asked(pure)).collect();
                format!("interface {name} {{ {} }}", pures.join(", "))
            }
            ItemKind::View(view) => format!("view {name}({}) {{ {} }}", self.ty(&view.of), show_names(&view.fields)),
            ItemKind::Message(message) => {
                format!("message {name}({}) {{ {} }}", self.ty(&message.of), show_names(&message.fields))
            }
            other => unreachable!("a package exports no {}", item_kind(other)),
        }
    }
}
