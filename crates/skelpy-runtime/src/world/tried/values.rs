//! The values of a kind that a test is tried with, each made from a row of numbers (`draws`): one that is small or
//! empty most of the time, now and then one at the end of what its kind holds or beside one that the program names, so
//! that what a program does at its own bounds is tried too.

use super::super::START;
use super::super::simulate::Random;
use super::draws::Draws;
use skelpy_core::check::given::Said;
use skelpy_core::check::json::reads_of;
use skelpy_core::check::program::Program;
use skelpy_core::check::walk::walk_item;
use skelpy_core::syntax::ast::{ExprKind, SType};
use skelpy_core::value::held::Held;
use skelpy_core::value::json::{Kind, Parts};
use skelpy_core::value::key::{Key, map_of, set_of};
use skelpy_core::value::number::{Decimal, Fixed, Float, Number, Whole};
use skelpy_core::value::rec::{Rec, Shape};
use skelpy_core::value::time::{Date, TimeOfDay, Zoned};
use skelpy_core::value::{Value, json::JSON};
use skelpy_core::zones::Zone;
use std::sync::Arc;

/// How deep a value nests, and how many numbers it takes, before what may hold more holds no more.
const DEEP: usize = 5;
const NUMBERS: usize = 1000;

/// How many of each kind of what a program names are kept.
const KEPT: usize = 100;

const DAY: i64 = 86_400_000;

/// What the program names, which a value is of or beside now and then.
#[derive(Debug, Default)]
pub(crate) struct Known {
    wholes: Vec<u128>,
    amounts: Vec<u128>,
    lengths: Vec<u128>,
    texts: Vec<Arc<str>>,
}

impl Known {
    /// What is named anywhere in the program, its tests included.
    pub(crate) fn of(prog: &Program) -> Known {
        fn keep<T: PartialEq>(kept: &mut Vec<T>, one: T) {
            if kept.len() < KEPT && !kept.contains(&one) {
                kept.push(one);
            }
        }
        let mut known = Known::default();
        for item in &prog.items {
            walk_item(item, &mut |e| match &e.kind {
                ExprKind::Int(n) => keep(&mut known.wholes, n.unsigned_abs()),
                ExprKind::Number(Value::Duration(ms)) => keep(&mut known.lengths, u128::from(ms.unsigned_abs())),
                ExprKind::Number(value) => {
                    if let Some(n) = Whole::of_value(value) {
                        keep(&mut known.wholes, n.size);
                    }
                }
                ExprKind::Money { cents, .. } => keep(&mut known.amounts, u128::from(cents.unsigned_abs())),
                // An amount before a brace, `if price > 500 eur {`, is read as a number and its currency.
                ExprKind::Currency { a, .. } => {
                    if let ExprKind::Int(n) = &a.kind {
                        keep(&mut known.amounts, n.unsigned_abs());
                    }
                }
                ExprKind::Text(text) if text.len() <= 100 => keep(&mut known.texts, text.as_str().into()),
                _ => {}
            });
        }
        known
    }
}

impl Known {
    /// The whole numbers, without their signs.
    pub(super) fn wholes(&self) -> &[u128] {
        &self.wholes
    }
}

/// What makes the values of a kind.
#[derive(Debug)]
pub(super) struct Maker {
    kind: Kind,
    named: Vec<Made>,
    // How deep the least value of each of `named` nests.
    least: Vec<usize>,
}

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
        let reads = reads_of(prog, Said::new(kind)).expect("a kind whose values are made, as the checker found");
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
    pub(super) fn value(&self, draws: &mut Draws<'_>, known: &Known) -> Value {
        Making { maker: self, known }.value(&self.kind, draws, 0)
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

struct Making<'m> {
    maker: &'m Maker,
    known: &'m Known,
}

impl Making<'_> {
    // A value of a kind, in `deep` others.
    fn value(&self, kind: &Kind, draws: &mut Draws<'_>, deep: usize) -> Value {
        match kind {
            Kind::Bool => Value::Bool(draws.second(50)),
            Kind::Number(kind) => self.number(*kind, draws),
            Kind::Money(currency) => {
                let amount = whole(i64::MIN, i64::MAX, &self.known.amounts, draws);
                Value::Money { amount, currency: *currency }
            }
            Kind::Text => self.text(draws, deep),
            Kind::Id => id(draws),
            Kind::Written(name) => self.written(name, draws),
            Kind::Bytes => {
                let byte = |random: &mut Random| random.up_to(255);
                let bytes = draws.items(|random| many(random, deep), |draws, _| draws.number(255, byte));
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
            Kind::List(of) => Value::List(self.list(of, draws, deep).into()),
            Kind::Set(of) => Value::Set(set_of(self.list(of, draws, deep).into_iter().filter_map(Key::of).collect())),
            Kind::Map(of) => {
                let [key, value] = &**of;
                let entry = |draws: &mut Draws<'_>, _| {
                    let key = Key::of(self.value(key, draws, deep + 1))?;
                    Some((key, self.value(value, draws, deep + 1)))
                };
                Value::Map(map_of(draws.items(|random| many(random, deep), entry).into_iter().flatten().collect()))
            }
            Kind::Tuple(of) => Value::Tuple(of.iter().map(|kind| self.value(kind, draws, deep + 1)).collect()),
            Kind::Named(at) => draws.forms(*at, |draws| self.named(*at, draws, deep)),
        }
    }

    fn list(&self, of: &Kind, draws: &mut Draws<'_>, deep: usize) -> Vec<Value> {
        let ends = ends(draws, deep);
        draws.items(|random| if ends { 0 } else { many(random, deep) }, |draws, _| self.value(of, draws, deep + 1))
    }

    fn named(&self, at: usize, draws: &mut Draws<'_>, deep: usize) -> Value {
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

    fn number(&self, kind: Number, draws: &mut Draws<'_>) -> Value {
        let known = &self.known.wholes;
        match kind {
            Number::Int => Value::Int(whole(i64::MIN, i64::MAX, known, draws)),
            Number::Fixed(width) => {
                // The size and the sign of what the kind holds at its ends.
                let bits = 8 * u32::try_from(width.bytes()).unwrap_or(16);
                let minus = width.is_signed() && draws.second(33);
                let most = match (width.is_signed(), minus) {
                    (true, true) => 1 << (bits - 1),
                    (true, false) => (1 << (bits - 1)) - 1,
                    (false, _) => u128::MAX >> (128 - bits),
                };
                let size = draws.number(most, |random| size(random, most, known));
                let whole = Whole { minus: minus && size > 0, size };
                Fixed::of(width, whole).map_or_else(|| kind.zero(), Value::Fixed)
            }
            Number::Decimal => {
                let places = draws.number(12, |random| {
                    let most = if random.below(4) == 0 { 12 } else { 3 };
                    random.up_to(most)
                });
                let units = whole(i64::MIN, i64::MAX, known, draws);
                let sign = if units < 0 { "-" } else { "" };
                let places = usize::try_from(places).unwrap_or(0);
                let digits = format!("{:0>width$}", units.unsigned_abs(), width = places + 1);
                let (whole, part) = digits.split_at(digits.len() - places);
                let point = if part.is_empty() { "" } else { "." };
                let read = Decimal::parse(&format!("{sign}{whole}{point}{part}"));
                Value::Decimal(read.unwrap_or(Decimal::ZERO))
            }
            Number::Float => Value::Float(self.float(draws)),
        }
    }

    // A whole number, one of a few places, or any there is.
    #[allow(clippy::cast_precision_loss)]
    fn float(&self, draws: &mut Draws<'_>) -> Float {
        const WHOLE: i64 = 1 << 53;
        const ENDS: [f64; 6] = [f64::MAX, f64::MIN, f64::MIN_POSITIVE, f64::EPSILON, 0.1, 1.0 / 3.0];
        let form = draws.number(2, |random| random.up_to(2));
        let made = match form {
            0 => whole(-WHOLE, WHOLE, &self.known.wholes, draws) as f64,
            1 => whole(-WHOLE, WHOLE, &self.known.wholes, draws) as f64 / 100.0,
            _ => {
                let any = |random: &mut Random| {
                    let end = ENDS.get(random.below(2 * ENDS.len())).map(|end| u128::from(end.to_bits()));
                    end.unwrap_or_else(|| random.up_to(u128::from(u64::MAX)))
                };
                f64::from_bits(u64::try_from(draws.number(u128::from(u64::MAX), any)).unwrap_or(0))
            }
        };
        Float::of(made).unwrap_or(Float::ZERO)
    }

    fn text(&self, draws: &mut Draws<'_>, deep: usize) -> Value {
        let chosen: Option<Vec<u128>> = draws.chosen(|random| {
            if !self.known.texts.is_empty() && random.below(8) == 0 {
                return self.known.texts[random.below(self.known.texts.len())].chars().map(place_of).collect();
            }
            (0..2 * many(random, deep)).map(|_| place_of(character(random))).collect()
        });
        let many = chosen.as_ref().map_or(0, Vec::len);
        let place = |draws: &mut Draws<'_>, at: usize| {
            draws.next(PLACES, chosen.as_ref().and_then(|chosen| chosen.get(at).copied()))
        };
        Value::text(draws.items(|_| many, place).into_iter().map(at_place).collect::<String>())
    }

    // A value that a text writes: a time, near the one a test starts at, a day, near its day, and the like.
    fn written(&self, name: &str, draws: &mut Draws<'_>) -> Value {
        match name {
            "Duration" => Value::Duration(whole(i64::MIN, i64::MAX, &self.known.lengths, draws)),
            "Date" => Value::Date(day(draws)),
            "TimeOfDay" => {
                let minute = draws.number(1439, |random| random.up_to(1439));
                let second = draws.number(59, |random| if random.below(3) == 0 { random.up_to(59) } else { 0 });
                let ms = i64::try_from((minute * 60 + second) * 1000).unwrap_or(0);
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

    fn time(&self, draws: &mut Draws<'_>) -> i64 {
        let least = Date::FIRST.days() * DAY - START;
        let most = (Date::LAST.days() + 1) * DAY - 1 - START;
        START + whole(least, most, &self.known.lengths, draws)
    }

    // Any JSON, which is a value of the enum `Json`.
    fn json(&self, draws: &mut Draws<'_>, deep: usize) -> Value {
        let form = draws.number(5, |random| random.up_to(if deep > 2 { 3 } else { 5 }));
        let (tag, held) = match form {
            0 => ("Null", None),
            1 => ("Bool", Some(self.value(&Kind::Bool, draws, deep + 1))),
            2 => ("Number", Some(self.value(&Kind::Number(Number::Decimal), draws, deep + 1))),
            3 => ("Text", Some(self.value(&Kind::Text, draws, deep + 1))),
            4 => ("List", Some(self.value(&Kind::List(Box::new(Kind::Json)), draws, deep + 1))),
            _ => ("Object", Some(self.value(&Kind::Map(Box::new([Kind::Text, Kind::Json])), draws, deep + 1))),
        };
        let name: Arc<str> = format!("{JSON}.{tag}").into();
        held.map_or_else(
            || Value::Tag(name.clone()),
            |held| Value::Held(Held::new(name.clone(), std::iter::once(held))),
        )
    }
}

// A whole number of 64 bits, near 0 most of the time.
fn whole(least: i64, most: i64, known: &[u128], draws: &mut Draws<'_>) -> i64 {
    let (least, most) = (i128::from(least), i128::from(most));
    let made = draws.whole(least, most, |random| {
        let is_below = least < 0 && random.below(3) == 0;
        let size = size(random, if is_below { least } else { most }.unsigned_abs(), known);
        let size = i128::try_from(size).unwrap_or(i128::MAX);
        if is_below { -size } else { size }
    });
    i64::try_from(made).unwrap_or_default()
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
    let after = draws.whole(i128::from(least), i128::from(most), chosen);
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
