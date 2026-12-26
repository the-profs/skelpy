//! How JSON is read as a kind that a program names, worked out from what it declares: `value::json` reads by it, in the
//! program that runs, in a window, and for what a person types.

use super::given::Said;
use super::plain::plain_tag;
use super::program::Program;
use crate::syntax::ast::{SType, TUPLE};
use crate::text::{order, own_name};
use crate::value::json::{Kind, Named, Parts, Reads};
use std::collections::HashMap;
use std::sync::Arc;

/// How JSON is read as a kind, or the kind in it that JSON is not read as: one that no value of a record is of, or that a
/// declaration takes, which no text says.
///
/// # Errors
///
/// The first such kind.
pub fn reads_of(prog: &Program, said: Said) -> Result<Reads, SType> {
    let mut made = Made { prog, named: Vec::new(), places: HashMap::new() };
    let kind = made.kind(said)?;
    let named = made.named.into_iter().map(|one| one.expect("a kind that was read whole")).collect();
    Ok(Reads { kind, named })
}

struct Made<'p> {
    prog: &'p Program,
    // The records and the enums met, each at its place, which holds none while what it holds is read.
    named: Vec<Option<Named>>,
    // The place of each, by itself with the kinds it is given.
    places: HashMap<String, usize>,
}

impl Made<'_> {
    fn kind(&mut self, said: Said) -> Result<Kind, SType> {
        let ty = said.ty;
        let held = |made: &mut Self| said.args().map(|arg| made.kind(arg)).collect::<Result<Vec<_>, _>>();
        let two = |held: Vec<Kind>| <[Kind; 2]>::try_from(held).map(Box::new).map_err(|_| ty.clone());
        let one = |held: Vec<Kind>| <[Kind; 1]>::try_from(held).map(|[one]| Box::new(one)).map_err(|_| ty.clone());
        Ok(match ty.name.as_str() {
            "Option" => Kind::Option(one(held(self)?)?),
            "List" => Kind::List(one(held(self)?)?),
            "Set" => Kind::Set(one(held(self)?)?),
            "Result" => Kind::Result(two(held(self)?)?),
            "Map" => Kind::Map(two(held(self)?)?),
            TUPLE => Kind::Tuple(held(self)?),
            name => match Kind::plain(name, ty.args.first().map(|currency| currency.name.as_str())) {
                Some(plain) => plain,
                None => Kind::Named(self.declared(said)?),
            },
        })
    }

    // The place of a record or an enum, which is read once however many times it is met, and where it holds itself.
    fn declared(&mut self, said: Said) -> Result<usize, SType> {
        let prog = self.prog;
        let shown = said.shown();
        if let Some(at) = self.places.get(&shown) {
            return Ok(*at);
        }
        let at = self.named.len();
        self.places.insert(shown.clone(), at);
        self.named.push(None);
        let name = &said.ty.name;
        let used = said.used(prog.kinds_of(name));
        let of = if let Some(record) = prog.record(name) {
            let mut fields = Vec::with_capacity(record.fields.len());
            for field in &record.fields {
                fields.push((Arc::from(field.name.as_str()), self.kind(used.place(&field.ty))?));
            }
            fields.sort_by(|(a, _), (b, _)| order(a, b));
            Parts::Fields(fields)
        } else if let Some(one) = prog.enum_of(name) {
            let mut tags = Vec::with_capacity(one.tags.len());
            for tag in &one.tags {
                let held = tag.holds.iter().map(|kind| self.kind(used.place(kind))).collect::<Result<_, _>>()?;
                tags.push((plain_tag(name, &tag.name).into(), held));
            }
            Parts::Tags(tags)
        } else {
            return Err(said.ty.clone());
        };
        // A mistake is told to whoever wrote the JSON, to whom the modules of a program say nothing: `Page[Line]`.
        let shown = shown.split_inclusive(|c| "[](), ".contains(c)).map(own_name).collect::<String>().into();
        self.named[at] = Some(Named { name: name.as_str().into(), shown, of });
        Ok(at)
    }
}
