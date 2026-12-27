//! The values of a kind that a test is tried with, each made from a row of numbers (`draws`): one that is small or
//! empty most of the time, now and then one at the end of what its kind holds, one that was made before, or one that the
//! program writes, so that what a program does at its own bounds is tried too.

use super::super::START;
use super::super::simulate::Random;
use super::draws::Draws;
use super::known::{Known, Said, Sort};
use skelpy_core::check::given;
use skelpy_core::check::json::reads_of;
use skelpy_core::check::program::Program;
use skelpy_core::syntax::ast::SType;
use skelpy_core::value::held::Held;
use skelpy_core::value::json::{Kind, Parts};
use skelpy_core::value::key::{Key, map_of, set_of};
use skelpy_core::value::number::{DIGITS, Decimal, Fixed, Float, Number, Whole};
use skelpy_core::value::rec::{Rec, Shape};
use skelpy_core::value::time::{Date, TimeOfDay, Zoned};
use skelpy_core::value::{Value, json::JSON};
use skelpy_core::zones::Zone;
use std::sync::Arc;

/// How deep a value nests, and how many numbers it takes, before what may hold more holds no more.
const DEEP: usize = 5;
const NUMBERS: usize = 1000;

const DAY: i64 = 86_400_000;

/// What makes the values of a kind.
#[derive(Debug)]
pub(super) struct Maker {
    kind: Kind,
    named: Vec<Made>,
    // How deep the least value of each of `named` nests.
    least: Vec<usize>,
}

/// The most that the digits of a `Decimal` come to, and those of a `Float` that are written.
pub(super) const DECIMAL_MOST: i128 = 10_i128.pow(DIGITS) - 1;
pub(super) const FLOAT_MOST: i128 = 10_i128.pow(17) - 1;

/// How many places the point of a `Float` is moved by, to the left and to the right.
pub(super) const FLOAT_LEFT: u128 = 340;
pub(super) const FLOAT_RIGHT: u128 = 308;

/// The place of a kind that has forms among those of a value, beside the records and the enums that it names.
const OPTION: usize = usize::MAX;
const RESULT: usize = usize::MAX - 1;
const ANY_JSON: usize = usize::MAX - 2;

/// A record or an enum of a kind.
#[derive(Debug)]
enum Made {
    Record(Arc<Shape>, Vec<Kind>),
    // Its tags, those with the least in them first.
    Enum(Vec<(Arc<str>, Vec<Kind>)>),
}

impl Maker {
    /// What makes the values of a kind that the checker read.
    pub(super) fn new(prog: &Program, kind: &SType) -> Maker {
        let reads = reads_of(prog, given::Said::new(kind)).expect("a kind whose values are made, as the checker found");
        let mut least = vec![usize::MAX; reads.named.len()];
        // Each round finds the least of what holds only what the rounds before it found.
        loop {
            let found: Vec<usize> = reads.named.iter().map(|one| least_of(&one.of, &least)).collect();
            if found == least {
                break;
            }
            least = found;
        }
        let named = reads.named.into_iter().map(|one| match one.of {
            Parts::Fields(fields) => {
                let names: Vec<&Arc<str>> = fields.iter().map(|(name, _)| name).collect();
                let shape = Shape::of(&names, Some(&(one.name.clone(), prog.version_of(&one.name))));
                Made::Record(shape, fields.into_iter().map(|(_, kind)| kind).collect())
            }
            Parts::Tags(mut tags) => {
                tags.sort_by_key(|(_, held)| deepest(held, &least));
                Made::Enum(tags)
            }
        });
        Maker { named: named.collect(), kind: reads.kind, least }
    }

    /// A value of the kind, made of the numbers that come next.
    pub(super) fn value<'m>(&'m self, draws: &mut Draws<'m>, known: &'m Known) -> Value {
        Making { maker: self, known }.value(&self.kind, draws, 0)
    }

    /// Whether some value of the kind has a place for what is written of a sort.
    pub(super) fn holds(&self, sort: Sort) -> bool {
        let named = self.named.iter().flat_map(|made| match made {
            Made::Record(_, fields) => fields.iter().collect::<Vec<_>>(),
            Made::Enum(tags) => tags.iter().flat_map(|(_, held)| held).collect(),
        });
        std::iter::once(&self.kind).chain(named).any(|kind| has_place(kind, sort))
    }
}

// Whether a value of a kind has a place for what is written of a sort, but for one in a record or an enum that it names.
fn has_place(kind: &Kind, sort: Sort) -> bool {
    match kind {
        Kind::Number(Number::Decimal) => sort == Sort::Decimal,
        Kind::Number(Number::Float) => sort == Sort::Float,
        Kind::Number(_) => sort == Sort::Whole,
        Kind::Money(_) => sort == Sort::Amount,
        Kind::Text => matches!(sort, Sort::Text | Sort::Size),
        Kind::Bytes => sort == Sort::Size,
        Kind::Json => matches!(sort, Sort::Decimal | Sort::Text | Sort::Size),
        Kind::Written(name) => match &**name {
            "Date" => sort == Sort::Day,
            "TimeOfDay" => sort == Sort::Clock,
            "Zone" => false,
            _ => sort == Sort::Length,
        },
        Kind::List(of) => sort == Sort::Size || has_place(of, sort),
        Kind::Option(of) | Kind::Set(of) => has_place(of, sort),
        Kind::Result(of) | Kind::Map(of) => of.iter().any(|of| has_place(of, sort)),
        Kind::Tuple(of) => of.iter().any(|of| has_place(of, sort)),
        Kind::Bool | Kind::Id | Kind::Named(_) => false,
    }
}

// How deep the least value of a record or of an enum nests, as far as is known.
fn least_of(of: &Parts, known: &[usize]) -> usize {
    let least = match of {
        Parts::Fields(fields) => fields.iter().map(|(_, kind)| least_in(kind, known)).max().unwrap_or(0),
        Parts::Tags(tags) => tags.iter().map(|(_, held)| deepest(held, known)).min().unwrap_or(0),
    };
    least.saturating_add(1)
}

fn deepest(held: &[Kind], known: &[usize]) -> usize {
    held.iter().map(|kind| least_in(kind, known)).max().unwrap_or(0)
}

fn least_in(kind: &Kind, known: &[usize]) -> usize {
    match kind {
        Kind::Named(at) => known[*at],
        Kind::Tuple(of) => deepest(of, known),
        Kind::Result(of) => least_in(&of[0], known).min(least_in(&of[1], known)),
        _ => 0,
    }
}

// Whether a value is as deep, or as large, as one is made by a seed.
fn ends(draws: &Draws<'_>, deep: usize) -> bool {
    deep > DEEP || draws.row.len() > NUMBERS
}

// Any JSON, for what is made of it again.
static JSON_KIND: Kind = Kind::Json;

struct Making<'m> {
    maker: &'m Maker,
    known: &'m Known,
}

impl<'m> Making<'m> {
    // A value of a kind, in `deep` others.
    fn value(&self, kind: &'m Kind, draws: &mut Draws<'m>, deep: usize) -> Value {
        match kind {
            // What is one number is chosen again by itself.
            Kind::Bool | Kind::Number(_) | Kind::Money(_) | Kind::Text | Kind::Id | Kind::Written(_) => {
                self.made(kind, draws, deep)
            }
            _ => draws.with_again(kind, |draws| self.made(kind, draws, deep)),
        }
    }

    fn made(&self, kind: &'m Kind, draws: &mut Draws<'m>, deep: usize) -> Value {
        match kind {
            Kind::Bool => Value::Bool(draws.second(50)),
            Kind::Number(kind) => self.number(*kind, draws),
            Kind::Money(currency) => {
                let said = draws.put(Sort::Amount);
                let said = said.and_then(|said| if let Said::Amount(cents) = said { Some(*cents) } else { None });
                let amount = whole(i64::MIN, i64::MAX, said, &self.known.amounts, draws);
                Value::Money { amount, currency: *currency }
            }
            Kind::Text => self.text(draws, deep),
            Kind::Id => id(draws),
            Kind::Written(name) => self.written(name, draws),
            Kind::Bytes => {
                let byte = |random: &mut Random| random.up_to(255);
                let size = size_said(draws);
                let count = |random: &mut Random| size.unwrap_or_else(|| many(random, deep));
                let bytes = draws.items(count, |draws, _| draws.number(255, byte));
                Value::Bytes(bytes.into_iter().filter_map(|byte| u8::try_from(byte).ok()).collect())
            }
            Kind::Json => draws.forms(ANY_JSON, |draws| self.json(draws, deep)),
            Kind::Option(of) => draws.forms(OPTION, |draws| {
                if draws.second(if ends(draws, deep) { 0 } else { 70 }) {
                    Value::Some(Arc::new(self.value(of, draws, deep + 1)))
                } else {
                    Value::None
                }
            }),
            Kind::Result(of) => {
                let [ok, err] = &**of;
                // The simpler of the two is the one that ends sooner, which an ok is when they are alike.
                let is_first = least_in(ok, &self.maker.least) <= least_in(err, &self.maker.least);
                draws.forms(RESULT, |draws| {
                    if draws.second(if ends(draws, deep) { 0 } else { 40 }) == is_first {
                        Value::Err(Arc::new(self.value(err, draws, deep + 1)))
                    } else {
                        Value::Ok(Arc::new(self.value(ok, draws, deep + 1)))
                    }
                })
            }
            Kind::List(of) => {
                let size = size_said(draws);
                Value::List(self.list(of, size, draws, deep).into())
            }
            Kind::Set(of) => {
                Value::Set(set_of(self.list(of, None, draws, deep).into_iter().filter_map(Key::of).collect()))
            }
            Kind::Map(of) => {
                let [key, value] = &**of;
                let entry = |draws: &mut Draws<'m>, _| {
                    let key = Key::of(self.value(key, draws, deep + 1))?;
                    Some((key, self.value(value, draws, deep + 1)))
                };
                Value::Map(map_of(draws.items(|random| many(random, deep), entry).into_iter().flatten().collect()))
            }
            Kind::Tuple(of) => Value::Tuple(of.iter().map(|kind| self.value(kind, draws, deep + 1)).collect()),
            Kind::Named(at) => draws.forms(*at, |draws| self.named(*at, draws, deep)),
        }
    }

    // The items of a list, as many as is said when something is.
    fn list(&self, of: &'m Kind, size: Option<usize>, draws: &mut Draws<'m>, deep: usize) -> Vec<Value> {
        let ends = ends(draws, deep);
        let count = |random: &mut Random| size.unwrap_or_else(|| if ends { 0 } else { many(random, deep) });
        draws.items(count, |draws, _| self.value(of, draws, deep + 1))
    }

    fn named(&self, at: usize, draws: &mut Draws<'m>, deep: usize) -> Value {
        match &self.maker.named[at] {
            Made::Record(shape, fields) => {
                let values: Vec<Value> = fields.iter().map(|kind| self.value(kind, draws, deep + 1)).collect();
                Value::Rec(Rec::of(shape.clone(), values.into_iter()))
            }
            Made::Enum(tags) => {
                let last = tags.len().saturating_sub(1);
                let ends = ends(draws, deep);
                let tag = draws.number(last as u128, |random| if ends { 0 } else { random.up_to(last as u128) });
                let Some((name, held)) = usize::try_from(tag).ok().and_then(|tag| tags.get(tag)) else {
                    return Value::None;
                };
                let held: Vec<Value> = held.iter().map(|kind| self.value(kind, draws, deep + 1)).collect();
                if held.is_empty() {
                    Value::Tag(name.clone())
                } else {
                    Value::Held(Held::new(name.clone(), held.into_iter()))
                }
            }
        }
    }

    fn number(&self, kind: Number, draws: &mut Draws<'m>) -> Value {
        let known = &self.known.wholes;
        match kind {
            Number::Decimal => self.decimal(draws),
            Number::Float => self.float(draws),
            Number::Int => {
                let said = whole_said(draws).and_then(|n| i64::try_from(n).ok());
                Value::Int(whole(i64::MIN, i64::MAX, said, known, draws))
            }
            Number::Fixed(width) => {
                let said = match draws.put(Sort::Whole) {
                    Some(Said::Whole(n)) if Fixed::of(width, *n).is_some() => Some(*n),
                    _ => None,
                };
                // The size and the sign of what the kind holds at its ends.
                let bits = 8 * u32::try_from(width.bytes()).unwrap_or(16);
                let minus = width.is_signed()
                    && draws.number(1, |random| {
                        let made = random.below(100) < 33;
                        u128::from(said.map_or(made, |n| n.minus))
                    }) == 1;
                let most = match (width.is_signed(), minus) {
                    (true, true) => 1 << (bits - 1),
                    (true, false) => (1 << (bits - 1)) - 1,
                    (false, _) => u128::MAX >> (128 - bits),
                };
                let size = draws.number(most, |random| {
                    let made = size(random, most, known);
                    said.map_or(made, |n| n.size)
                });
                let whole = Whole { minus: minus && size > 0, size };
                Fixed::of(width, whole).map_or_else(|| kind.zero(), Value::Fixed)
            }
        }
    }

    fn decimal(&self, draws: &mut Draws<'m>) -> Value {
        let said = draws.put(Sort::Decimal);
        let said = said.and_then(|said| if let Said::Decimal(n) = said { Some(n.parts()) } else { None });
        let (from, most) = (draws.row.len(), u128::from(DIGITS));
        let places = draws.number(most, |random| {
            let most = if random.below(4) == 0 { 12 } else { 3 };
            let made = random.up_to(most);
            said.map_or(made, |(_, places)| u128::from(places))
        });
        let known = &self.known.wholes;
        let units = draws.whole(-DECIMAL_MOST, DECIMAL_MOST, said.map(|(units, _)| units), |random| {
            near_zero(random, -DECIMAL_MOST, DECIMAL_MOST, known)
        });
        Value::Decimal(decimal_of(draws, from, places, units))
    }

    // Digits, and how many places their point is moved by: a whole number, one of a few places, or any there is, by the
    // fewest digits that say it. So one that is made smaller is one that is shorter to write.
    fn float(&self, draws: &mut Draws<'m>) -> Value {
        const ENDS: [f64; 6] = [f64::MAX, f64::MIN, f64::MIN_POSITIVE, f64::EPSILON, 0.1, 1.0 / 3.0];
        const WHOLE: i128 = 1 << 53;
        let said = draws.put(Sort::Float);
        let said = said.and_then(|said| if let Said::Float(n) = said { Some(n.get()) } else { None });
        let known = &self.known.wholes;
        let made = draws.chosen(|random| {
            let any = match random.below(3) {
                0 => return said.map_or_else(|| (0, near_zero(random, -WHOLE, WHOLE, known)), of_float),
                1 => return said.map_or_else(|| (2, near_zero(random, -WHOLE, WHOLE, known)), of_float),
                _ => match ENDS.get(random.below(2 * ENDS.len())) {
                    Some(end) => *end,
                    None => f64::from_bits(u64::try_from(random.up_to(u128::from(u64::MAX))).unwrap_or(0)),
                },
            };
            of_float(said.unwrap_or(any))
        });
        let from = draws.row.len();
        let moved = draws.next(FLOAT_LEFT + FLOAT_RIGHT, made.map(|(moved, _)| moved));
        let digits = draws.whole(-FLOAT_MOST, FLOAT_MOST, None, |_| made.map_or(0, |(_, digits)| digits));
        Value::Float(float_of(draws, from, moved, digits))
    }

    fn text(&self, draws: &mut Draws<'m>, deep: usize) -> Value {
        let (said, size, again) = (draws.put(Sort::Text), size_said(draws), draws.text_again());
        let places = |text: &str| text.chars().map(place_of).collect::<Vec<u128>>();
        let chosen: Option<Vec<u128>> = draws.chosen(|random| {
            let texts = &self.known.texts;
            let made = |many: usize, random: &mut Random| -> Vec<u128> {
                (0..many).map(|_| place_of(character(random))).collect()
            };
            match (said, size, again) {
                (Some(Said::Text(text)), ..) => places(text),
                (Some(Said::Around(text)), ..) => {
                    let mut all = made(random.below(4), random);
                    all.extend(places(text));
                    all.extend(made(random.below(4), random));
                    all
                }
                (_, Some(size), _) => made(size, random),
                // The same as one before, or as it begins, or as it is and more.
                (_, _, Some(mut before)) => {
                    match random.below(4) {
                        0 => before.truncate(random.below(before.len())),
                        1 => before.extend(made(1 + random.below(3), random)),
                        _ => {}
                    }
                    before
                }
                _ if !texts.is_empty() && random.below(8) == 0 => places(&texts[random.below(texts.len())]),
                _ => {
                    let many = many(random, deep);
                    made(many + random.below(many + 1), random)
                }
            }
        });
        let many = chosen.as_ref().map_or(0, Vec::len);
        let place = |draws: &mut Draws<'m>, at: usize| {
            draws.next(PLACES, chosen.as_ref().and_then(|chosen| chosen.get(at).copied()))
        };
        let made = draws.items(|_| many, place);
        draws.keep_text(&made);
        Value::text(made.into_iter().map(at_place).collect::<String>())
    }

    // A value that a text writes: a time, near the one a test starts at, a day, near its day, and the like.
    fn written(&self, name: &str, draws: &mut Draws<'m>) -> Value {
        match name {
            "Duration" => {
                let said = length_said(draws);
                Value::Duration(whole(i64::MIN, i64::MAX, said, &self.known.lengths, draws))
            }
            "Date" => Value::Date(day(draws)),
            "TimeOfDay" => {
                let said = draws.put(Sort::Clock);
                let said = said.and_then(|said| if let Said::Clock(time) = said { Some(time.ms()) } else { None });
                let said = said.and_then(|ms| u128::try_from(ms).ok());
                let mut of = |unit: u128, most: u128, one_in: usize| {
                    draws.number(most, |random| {
                        let made = if random.below(one_in) == 0 { random.up_to(most) } else { 0 };
                        said.map_or(made, |ms| ms / unit % (most + 1))
                    })
                };
                let ms = of(60_000, 1439, 1) * 60_000 + of(1000, 59, 3) * 1000 + of(1, 999, 9);
                let ms = i64::try_from(ms).unwrap_or(0);
                Value::TimeOfDay(TimeOfDay::of_ms(ms).unwrap_or(TimeOfDay::MIDNIGHT))
            }
            "Zone" => Value::Zone(zone(draws)),
            "Zoned" => {
                let at = self.time(draws);
                Value::Zoned(Zoned { at, zone: zone(draws) })
            }
            _ => Value::Time(self.time(draws)),
        }
    }

    fn time(&self, draws: &mut Draws<'m>) -> i64 {
        let least = Date::FIRST.days() * DAY - START;
        let most = (Date::LAST.days() + 1) * DAY - 1 - START;
        // A length that is written is before the time a test starts at, or after it.
        let said = length_said(draws);
        let is_before = draws.chosen(|random| random.below(2) == 0) == Some(true);
        let said = if is_before { said.and_then(i64::checked_neg) } else { said };
        START + whole(least, most, said, &self.known.lengths, draws)
    }

    // Any JSON, which is a value of the enum `Json`.
    fn json(&self, draws: &mut Draws<'m>, deep: usize) -> Value {
        let form = draws.number(5, |random| random.up_to(if deep > 2 { 3 } else { 5 }));
        let (tag, held) = match form {
            0 => ("Null", None),
            1 => ("Bool", Some(Value::Bool(draws.second(50)))),
            2 => ("Number", Some(self.decimal(draws))),
            3 => ("Text", Some(self.text(draws, deep + 1))),
            4 => {
                let size = size_said(draws);
                ("List", Some(Value::List(self.list(&JSON_KIND, size, draws, deep + 1).into())))
            }
            _ => {
                let count = |random: &mut Random| many(random, deep + 1);
                let entry = |draws: &mut Draws<'m>, _| {
                    let key = Key::of(self.text(draws, deep + 2))?;
                    Some((key, self.value(&JSON_KIND, draws, deep + 2)))
                };
                ("Object", Some(Value::Map(map_of(draws.items(count, entry).into_iter().flatten().collect()))))
            }
        };
        let name: Arc<str> = format!("{JSON}.{tag}").into();
        held.map_or_else(
            || Value::Tag(name.clone()),
            |held| Value::Held(Held::new(name.clone(), std::iter::once(held))),
        )
    }
}

/// The `Decimal` of so many units, with their point moved to the left by so many places, whose numbers are those of the
/// row from one on.
pub(super) fn decimal_of(draws: &mut Draws<'_>, from: usize, places: u128, units: i128) -> Decimal {
    let sign = if units < 0 { "-" } else { "" };
    let places = usize::try_from(places).unwrap_or(0);
    let digits = format!("{:0>width$}", units.unsigned_abs(), width = places + 1);
    let (whole, part) = digits.split_at(digits.len() - places);
    let point = if part.is_empty() { "" } else { "." };
    let read = Decimal::parse(&format!("{sign}{whole}{point}{part}")).unwrap_or(Decimal::ZERO);
    let (units, places) = read.parts();
    draws.places(from, u128::from(places), units);
    read
}

/// The `Float` of these digits, with their point moved by so many places, whose numbers are those of the row from one
/// on.
pub(super) fn float_of(draws: &mut Draws<'_>, from: usize, moved: u128, digits: i128) -> Float {
    let (minus, right) = if moved > FLOAT_LEFT { ("", moved - FLOAT_LEFT) } else { ("-", moved) };
    let read: f64 = format!("{digits}e{minus}{right}").parse().unwrap_or(0.0);
    let read = Float::of(read.clamp(f64::MIN, f64::MAX)).unwrap_or(Float::ZERO);
    let (moved, digits) = of_float(read.get());
    draws.places(from, moved, digits);
    read
}

/// The whole number that is to be here, when one is.
pub(super) fn whole_said(draws: &mut Draws<'_>) -> Option<i128> {
    if let Some(Said::Whole(n)) = draws.put(Sort::Whole) { n.signed() } else { None }
}

/// The day that is to be here, when one is, by its place among all of them.
pub(super) fn day_said(draws: &mut Draws<'_>) -> Option<i64> {
    if let Some(Said::Day(day)) = draws.put(Sort::Day) { Some(*day) } else { None }
}

// How many items the list that is here is to have, when that is said.
fn size_said(draws: &mut Draws<'_>) -> Option<usize> {
    if let Some(Said::Size(size)) = draws.put(Sort::Size) { Some(*size) } else { None }
}

/// The length that is to be here, when one is.
pub(super) fn length_said(draws: &mut Draws<'_>) -> Option<i64> {
    if let Some(Said::Length(ms)) = draws.put(Sort::Length) { Some(*ms) } else { None }
}

// A whole number of 64 bits, near 0 most of the time, or the one that is said.
fn whole(least: i64, most: i64, said: Option<i64>, known: &[u128], draws: &mut Draws<'_>) -> i64 {
    let (least, most) = (i128::from(least), i128::from(most));
    let made = draws.whole(least, most, said.map(i128::from), |random| near_zero(random, least, most, known));
    i64::try_from(made).unwrap_or_default()
}

fn near_zero(random: &mut Random, least: i128, most: i128, known: &[u128]) -> i128 {
    let is_below = least < 0 && random.below(3) == 0;
    let size = size(random, if is_below { least } else { most }.unsigned_abs(), known);
    let size = i128::try_from(size).unwrap_or(i128::MAX);
    if is_below { -size } else { size }
}

/// The digits that say a `Float`, and how many places their point is moved by, so many to the left, and one to the right
/// after those: none for a whole number that they hold, and the fewest digits for one that is not whole.
pub(super) fn of_float(n: f64) -> (u128, i128) {
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    if n.abs() <= FLOAT_MOST as f64 && n.fract() == 0.0 {
        return (0, n as i128);
    }
    let written = format!("{n:e}");
    let (digits, right) = written.split_once('e').unwrap_or((&written, "0"));
    let after = digits.split_once('.').map_or(0, |(_, after)| after.len());
    let mut digits: i128 = digits.replace('.', "").parse().unwrap_or(0);
    let mut right = right.parse::<i64>().unwrap_or(0) - i64::try_from(after).unwrap_or(0);
    // A larger one is of all the digits there are, so that of two the smaller is the one of smaller digits.
    while right > 0 && digits.abs() <= FLOAT_MOST / 10 {
        (digits, right) = (digits * 10, right - 1);
    }
    let moved = u128::from(right.unsigned_abs());
    (if right > 0 { FLOAT_LEFT + moved } else { moved }, digits)
}

// How many items a list has: a few, none now and then, and many less often, the fewer the deeper it is.
fn many(random: &mut Random, deep: usize) -> usize {
    let many = match random.below(20) {
        0..=1 => 0,
        2..=13 => 1 + random.below(4),
        14..=18 => random.below(10),
        _ => random.below(40),
    };
    many >> (deep / 3)
}

/// A size up to `most`: most often a small one, then one that the program names or beside it, one of any number of bits,
/// and one at the end or at half of it.
pub(super) fn size(random: &mut Random, most: u128, known: &[u128]) -> u128 {
    match random.below(20) {
        0..=7 => random.up_to(most.min(16)),
        8..=11 => {
            let bits = 1 + random.below((128 - most.leading_zeros()).max(1) as usize);
            random.up_to(most.min(u128::MAX >> (128 - bits)))
        }
        12..=17 if !known.is_empty() => {
            let beside = known[random.below(known.len())].saturating_add(random.up_to(2));
            beside.saturating_sub(1).min(most)
        }
        12..=17 => random.up_to(most.min(1000)),
        18 => most - random.up_to(most.min(1)),
        _ => (most / 2 + random.up_to(1)).min(most),
    }
}

// One of a few identities most of the time, so that two are often the same. They are none that a server gives.
fn id(draws: &mut Draws<'_>) -> Value {
    let any = |random: &mut Random| {
        let most = if random.below(5) == 0 { 1 << 16 } else { 7 };
        random.up_to(most)
    };
    let nth = u32::try_from(draws.number(u128::from(u32::MAX - 1), any)).unwrap_or(0);
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&(nth + 1).to_be_bytes());
    Value::Id(bytes)
}

fn day(draws: &mut Draws<'_>) -> Date {
    let start = START.div_euclid(DAY);
    let (least, most) = (Date::FIRST.days() - start, Date::LAST.days() - start);
    let chosen = |random: &mut Random| {
        let year = 1996 + i64::try_from(random.below(60)).unwrap_or(0);
        let month = 1 + i64::try_from(random.below(12)).unwrap_or(0);
        let day = match random.below(8) {
            0..=2 => return i128::from(start_near(random)),
            3 => Date::of(year, month, 1).map(|first| first.days() - 1),
            4 => Date::of(year, 2, 29).or(Date::of(year, 3, 1)).map(Date::days),
            5 => Date::of(year, 12, 31).map(Date::days),
            6 => Date::of(year, month, 15).map(Date::days),
            _ => Some(if random.below(2) == 0 { Date::FIRST.days() } else { Date::LAST.days() }),
        };
        i128::from(day.unwrap_or(start) - start)
    };
    let said = day_said(draws).map(|day| i128::from(day - start));
    let after = draws.whole(i128::from(least), i128::from(most), said, chosen);
    Date::of_days(start + i64::try_from(after).unwrap_or(0)).unwrap_or(Date::FIRST)
}

// A few days after or before the day a test starts.
fn start_near(random: &mut Random) -> i64 {
    let days = i64::try_from(random.below(40)).unwrap_or(0);
    if random.below(3) == 0 { -days } else { days }
}

// Zones that a program that is right in one is often wrong in: with a half and a quarter of an hour, one that changes by
// half an hour, and those at the two ends.
fn zone(draws: &mut Draws<'_>) -> Zone {
    const ZONES: [&str; 12] = [
        "UTC",
        "Europe/Rome",
        "America/New_York",
        "Asia/Tokyo",
        "Asia/Kolkata",
        "Asia/Kathmandu",
        "America/St_Johns",
        "Australia/Lord_Howe",
        "Africa/Casablanca",
        "Pacific/Apia",
        "Pacific/Kiritimati",
        "Pacific/Pago_Pago",
    ];
    let last = ZONES.len() as u128 - 1;
    let nth = usize::try_from(draws.number(last, |random| random.up_to(last))).unwrap_or(0);
    ZONES.get(nth).and_then(|name| Zone::of(name)).unwrap_or(Zone::UTC)
}

// The characters of a text, the simplest first: a letter, a digit, what else a key writes, and then every other.
const FIRST: &str = "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .,-_:;!?'\"()[]{}<>/\\|@#$%^&*+=~`";
const OF_FIRST: u128 = FIRST.len() as u128;
const PLACES: u128 = OF_FIRST + (char::MAX as u128 - 0x800);

fn place_of(character: char) -> u128 {
    if let Some(at) = FIRST.find(character) {
        return at as u128;
    }
    let code = character as u128;
    OF_FIRST + if code < 0xd800 { code } else { code - 0x800 }
}

fn at_place(place: u128) -> char {
    let Some(after) = place.checked_sub(OF_FIRST) else {
        return usize::try_from(place).ok().and_then(|at| FIRST.as_bytes().get(at)).map_or('a', |byte| *byte as char);
    };
    let code = if after < 0xd800 { after } else { after + 0x800 };
    u32::try_from(code).ok().and_then(char::from_u32).unwrap_or('a')
}

fn character(random: &mut Random) -> char {
    // What a program that reads a text by its bytes, or writes it in another form, is often wrong with: an end of a
    // line, a letter of more bytes, one that is more in capitals, one with a mark after it, and one that shows nothing.
    const HARD: [char; 14] =
        ['\n', '\t', '\r', 'é', 'ß', 'İ', 'ﬁ', '中', '😀', '\u{301}', '\u{200d}', '\u{a0}', '\u{202e}', '\u{feff}'];
    let first = |from: usize, many: usize, random: &mut Random| at_place((from + random.below(many)) as u128);
    match random.below(20) {
        0..=8 => first(0, 26, random),
        9..=10 => first(26, 26, random),
        11..=13 => first(52, 10, random),
        14..=17 => first(62, FIRST.len() - 62, random),
        _ => HARD[random.below(HARD.len())],
    }
}
