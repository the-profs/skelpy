//! The library as the checker knows it (docs/reference.md, "The library"): every method of each kind, and what a kind
//! is asked of itself, `Date.of(2026, 12, 25)`, with what each takes and gives. What is not here does not compile.
//!
//! Each is declared as a pure of a program is, `map[U](each: pure(T) -> U) -> List[U]`, and a call of it is read as one of
//! such a pure is: what it is asked of and what it is given say what the kinds it takes stand for.

use super::types::{Ty, TyKind, plain};
use crate::signature::ALGORITHMS;
use crate::syntax::ast::{Expr, ExprKind, FUNCTION, KindParam, SELF, SType, TUPLE};
use crate::syntax::parser::{parse_kind, parse_signature};
use crate::value::json::JSON;
use crate::value::number::{Number, ROUNDINGS};
use std::sync::OnceLock;

/// What a method takes.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Takes {
    /// A value of a kind, or a function.
    Kind(Ty),
    /// How a result is rounded, written.
    Rounding,
    /// How a message is signed, written.
    Algorithm,
    /// A share in whole parts of a hundred, or a `Decimal` of them.
    Share,
    /// A pattern, written, what it finds being `Found`.
    Pattern,
}

/// A method. One name may be of two, which take as many values as the other does not.
#[derive(Debug)]
pub(super) struct Method {
    /// Its name.
    pub(super) name: String,
    /// The kinds it takes: those of what it is asked of, the `T` of a `List[T]`, with what it asks of each, and its own.
    pub(super) kinds: Vec<KindParam>,
    /// What it is asked of.
    pub(super) of: Ty,
    /// What it is given.
    pub(super) takes: Vec<Takes>,
    /// The name of each value it is given.
    pub(super) names: Vec<String>,
    /// What it gives.
    pub(super) gives: Ty,
}

/// What is asked of a kind: its methods as they are written, a line for each. One is read when a program first asks for
/// it, so that a program pays for what it uses.
pub(super) struct Asked {
    of: &'static str,
    written: &'static str,
    lines: OnceLock<Vec<Line>>,
}

struct Line {
    name: &'static str,
    written: &'static str,
    read: OnceLock<Method>,
}

const fn asked_of(of: &'static str, written: &'static str) -> Asked {
    Asked { of, written, lines: OnceLock::new() }
}

// The methods of each kind of value. `Self` is the kind of what one is asked of, where it is not one alone.
static OF_VALUES: [Asked; 15] = [
    asked_of(
        "Text",
        "length() -> Int
        contains(part: Text) -> Bool
        contains(part: Pattern) -> Bool
        starts_with(start: Text) -> Bool
        ends_with(end: Text) -> Bool
        matches(whole: Pattern) -> Bool
        find[Found](part: Pattern) -> Option[Found]
        find_all[Found](part: Pattern) -> List[Found]
        index_of(part: Text) -> Option[Int]
        index_of(part: Pattern) -> Option[Int]
        split(by: Text) -> List[Text]
        split(by: Pattern) -> List[Text]
        split_once(by: Text) -> Option[(Text, Text)]
        split_once(by: Pattern) -> Option[(Text, Text)]
        lines() -> List[Text]
        chars() -> List[Text]
        codes() -> List[Int]
        take(many: Int) -> Text
        skip(many: Int) -> Text
        slice(start: Int, end: Int) -> Text
        replace(part: Text, with: Text) -> Text
        replace(part: Pattern, with: Text) -> Text
        replace_by[Found](part: Pattern, by: pure(Found) -> Text) -> Text
        repeat(many: Int) -> Text
        pad_start(to: Int) -> Text
        pad_start(to: Int, with: Text) -> Text
        pad_end(to: Int) -> Text
        pad_end(to: Int, with: Text) -> Text
        trim() -> Text
        lower() -> Text
        upper() -> Text
        plain() -> Text
        bytes() -> Bytes",
    ),
    asked_of(
        "List[T]",
        "length() -> Int
        first() -> Option[T]
        last() -> Option[T]
        filter(test: pure(T) -> Bool) -> List[T]
        map[U](each: pure(T) -> U) -> List[U]
        filter_map[U](each: pure(T) -> Option[U]) -> List[U]
        flat_map[U](each: pure(T) -> List[U]) -> List[U]
        try_map[U, E](each: pure(T) -> Result[U, E]) -> Result[List[U], E]
        take(many: Int) -> List[T]
        skip(many: Int) -> List[T]
        take_while(test: pure(T) -> Bool) -> List[T]
        skip_while(test: pure(T) -> Bool) -> List[T]
        slice(start: Int, end: Int) -> List[T]
        enumerate() -> List[(Int, T)]
        zip[U](other: List[U]) -> List[(T, U)]
        chunks(size: Int) -> List[List[T]]
        windows(size: Int) -> List[List[T]]
        reverse() -> List[T]
        sort[T: Ordered]() -> List[T]
        sort_by[Key: Ordered](key: pure(T) -> Key) -> List[T]
        unique[T: Key]() -> List[T]
        unique_by[Group: Key](key: pure(T) -> Group) -> List[T]
        group_by[Group: Key](key: pure(T) -> Group) -> Map[Group, List[T]]
        partition(test: pure(T) -> Bool) -> (List[T], List[T])
        with(at: Int, item: T) -> List[T]
        has(item: T) -> Bool
        index_of(item: T) -> Option[Int]
        find(test: pure(T) -> Bool) -> Option[T]
        find_index(test: pure(T) -> Bool) -> Option[Int]
        any(test: pure(T) -> Bool) -> Bool
        all(test: pure(T) -> Bool) -> Bool
        count(test: pure(T) -> Bool) -> Int
        sum() -> T
        sum[U](each: pure(T) -> U) -> U
        mean() -> Option[T]
        mean[U](each: pure(T) -> U) -> Option[U]
        fold[A](start: A, next: pure(A, T) -> A) -> A
        min[T: Ordered]() -> Option[T]
        max[T: Ordered]() -> Option[T]
        min_by[Key: Ordered](key: pure(T) -> Key) -> Option[T]
        max_by[Key: Ordered](key: pure(T) -> Key) -> Option[T]
        join[T: Shown](between: Text) -> Text",
    ),
    asked_of(
        "Money",
        "abs() -> Self
        clamp(least: Self, most: Self) -> Self
        percent(share: Share, how: Rounding) -> Self
        times(by: Decimal, how: Rounding) -> Self
        divide(by: Self, places: Int, how: Rounding) -> Decimal
        divide(by: Share, how: Rounding) -> Self
        split(parts: Int) -> List[Self]
        grouped(by: Text, point: Text) -> Text",
    ),
    asked_of("Id", "short() -> Text"),
    asked_of(
        "Int",
        "abs() -> Self
        pow(to: Int) -> Self
        modulo(by: Self) -> Self
        clamp(least: Self, most: Self) -> Self
        count_ones() -> Int
        leading_zeros() -> Int
        trailing_zeros() -> Int
        rotate_left(by: Int) -> Self
        rotate_right(by: Int) -> Self
        wrapping_add(other: Self) -> Self
        wrapping_sub(other: Self) -> Self
        wrapping_mul(other: Self) -> Self
        grouped(by: Text) -> Text
        in_base(base: Int) -> Text",
    ),
    asked_of(
        "Decimal",
        "abs() -> Decimal
        pow(to: Int) -> Decimal
        clamp(least: Decimal, most: Decimal) -> Decimal
        divide(by: Decimal, places: Int, how: Rounding) -> Decimal
        round(places: Int, how: Rounding) -> Decimal
        fixed(places: Int) -> Text
        grouped(places: Int, by: Text, point: Text) -> Text",
    ),
    asked_of(
        "Float",
        "abs() -> Float
        modulo(by: Float) -> Float
        clamp(least: Float, most: Float) -> Float
        floor() -> Float
        ceil() -> Float
        trunc() -> Float
        round() -> Float
        sqrt() -> Float
        cbrt() -> Float
        pow(to: Float) -> Float
        exp() -> Float
        ln() -> Float
        log2() -> Float
        log10() -> Float
        sin() -> Float
        cos() -> Float
        tan() -> Float
        asin() -> Float
        acos() -> Float
        atan() -> Float
        atan2(other: Float) -> Float
        sinh() -> Float
        cosh() -> Float
        tanh() -> Float
        hypot(other: Float) -> Float
        fixed(places: Int) -> Text
        grouped(places: Int, by: Text, point: Text) -> Text",
    ),
    asked_of(
        "Time",
        "in_zone(zone: Zone) -> Zoned
        floor(step: Duration) -> Time
        ceil(step: Duration) -> Time
        unix() -> Int",
    ),
    asked_of(
        "Duration",
        "abs() -> Duration
        floor(step: Duration) -> Duration
        ceil(step: Duration) -> Duration
        clamp(least: Duration, most: Duration) -> Duration",
    ),
    asked_of(
        "Date",
        "year() -> Int
        month() -> Int
        day() -> Int
        weekday() -> Int
        plus_months(many: Int) -> Date
        plus_years(many: Int) -> Date
        at(time: TimeOfDay, zone: Zone) -> Zoned
        start(zone: Zone) -> Zoned",
    ),
    asked_of(
        "TimeOfDay",
        "hour() -> Int
        minute() -> Int
        second() -> Int
        floor(step: Duration) -> TimeOfDay",
    ),
    asked_of(
        "Zoned",
        "time() -> Time
        date() -> Date
        time_of_day() -> TimeOfDay
        hour() -> Int
        minute() -> Int
        second() -> Int
        weekday() -> Int
        offset() -> Duration
        zone() -> Zone
        plus_days(many: Int) -> Zoned
        plus_months(many: Int) -> Zoned
        plus_years(many: Int) -> Zoned",
    ),
    asked_of(
        "Bytes",
        "length() -> Int
        slice(start: Int, end: Int) -> Bytes
        list() -> List[u8]
        hex() -> Text
        base64() -> Text
        base64_url() -> Text
        text() -> Option[Text]
        sha256() -> Bytes
        sha512() -> Bytes
        hmac_sha256(key: Bytes) -> Bytes
        hmac_sha512(key: Bytes) -> Bytes
        verify(message: Bytes, signature: Bytes, how: Algorithm) -> Bool",
    ),
    asked_of(
        "Map[K, V]",
        "length() -> Int
        first() -> Option[(K, V)]
        last() -> Option[(K, V)]
        has(key: K) -> Bool
        with(key: K, value: V) -> Map[K, V]
        without(key: K) -> Map[K, V]
        keys() -> List[K]
        values() -> List[V]
        entries() -> List[(K, V)]
        map_values[W](each: pure(V) -> W) -> Map[K, W]",
    ),
    asked_of(
        "Set[T]",
        "length() -> Int
        first() -> Option[T]
        last() -> Option[T]
        has(item: T) -> Bool
        with(item: T) -> Set[T]
        without(item: T) -> Set[T]
        within(other: Set[T]) -> Bool
        list() -> List[T]",
    ),
];

// What a kind is asked of itself, by its name.
static OF_KINDS: [Asked; 10] = [
    asked_of("Text", "of_codes(codes: List[Int]) -> Option[Text]"),
    asked_of(
        "Time",
        "parse(typed: Text) -> Option[Time]
        of_unix(seconds: Int) -> Time",
    ),
    asked_of("Duration", "parse(typed: Text) -> Option[Duration]"),
    asked_of(
        "Date",
        "of(year: Int, month: Int, day: Int) -> Date
        of_parts(year: Int, month: Int, day: Int) -> Option[Date]
        parse(typed: Text) -> Option[Date]",
    ),
    asked_of(
        "TimeOfDay",
        "of_parts(hour: Int, minute: Int) -> Option[TimeOfDay]
        of_parts(hour: Int, minute: Int, second: Int) -> Option[TimeOfDay]
        parse(typed: Text) -> Option[TimeOfDay]",
    ),
    asked_of("Zoned", "parse(typed: Text) -> Option[Zoned]"),
    asked_of("Zone", "parse(typed: Text) -> Option[Zone]"),
    asked_of(
        "Bytes",
        "of(items: List[u8]) -> Bytes
        of_hex(typed: Text) -> Option[Bytes]
        of_base64(typed: Text) -> Option[Bytes]
        of_base64_url(typed: Text) -> Option[Bytes]",
    ),
    asked_of("Map", "of[K, V](entries: List[(K, V)]) -> Map[K, V]"),
    asked_of("Set", "of[T](items: List[T]) -> Set[T]"),
];

impl Asked {
    fn kind(&self) -> &'static str {
        self.of.split('[').next().unwrap_or_default()
    }

    fn lines(&self) -> &[Line] {
        self.lines.get_or_init(|| {
            let named = |written: &'static str| {
                let written = written.trim();
                let name = written.split(['[', '(']).next().unwrap_or_default();
                Line { name, written, read: OnceLock::new() }
            };
            self.written.lines().map(named).collect()
        })
    }

    fn read(&self, written: &str) -> Method {
        let kind = parse_kind(self.of).expect("a kind of the library");
        let mut held: Vec<KindParam> = kind.args.iter().map(|arg| KindParam::named(&arg.name)).collect();
        if held.is_empty() && self.written.contains(SELF) {
            held.push(KindParam::named(SELF));
        }
        // Where a kind holds none, `Self` is all that is known of what is asked.
        let of =
            if kind.args.is_empty() { held.first().map_or_else(Ty::any, Ty::taken) } else { kind_of(&kind, &held) };
        let (own, one) = parse_signature(written).expect("a method of the library");
        let mut kinds = held;
        for kind in own {
            // `sort[T: Ordered]` asks something of the `T` that the list holds.
            if let Some(held) = kinds.iter_mut().find(|held| held.name == kind.name) {
                held.asks = kind.asks;
            } else {
                kinds.push(kind);
            }
        }
        let (names, takes) = one.params.into_iter().map(|param| (param.name, takes(&param.ty, &kinds))).unzip();
        Method { name: one.name, takes, names, gives: kind_of(&one.ret, &kinds), of, kinds }
    }

    /// The methods of a name.
    pub(super) fn named(&self, name: &str) -> impl Iterator<Item = &Method> {
        self.lines()
            .iter()
            .filter(move |line| line.name == name)
            .map(|line| line.read.get_or_init(|| self.read(line.written)))
    }

    /// The method of a name, for a call that is given these: one that takes as many, and a pattern where one is; the first
    /// of the name when none does.
    pub(super) fn method(&self, name: &str, given: &[Expr]) -> Option<&Method> {
        let as_many = |one: &&Method| one.takes.len() == given.len();
        let is_pattern = |given: &Expr| matches!(given.kind, ExprKind::Pattern(_));
        let fits = |one: &&Method| {
            as_many(one)
                && one.takes.iter().zip(given).all(|(takes, given)| (*takes == Takes::Pattern) == is_pattern(given))
        };
        self.named(name).find(fits).or_else(|| self.named(name).find(as_many)).or_else(|| self.named(name).next())
    }

    /// The names of its methods, each once.
    pub(super) fn names(&self) -> Vec<&'static str> {
        let mut names: Vec<&str> = self.lines().iter().map(|line| line.name).collect();
        names.dedup();
        names
    }
}

fn takes(ty: &SType, kinds: &[KindParam]) -> Takes {
    match ty.name.as_str() {
        "Rounding" => Takes::Rounding,
        "Algorithm" => Takes::Algorithm,
        "Share" => Takes::Share,
        "Pattern" => Takes::Pattern,
        _ => Takes::Kind(kind_of(ty, kinds)),
    }
}

// A kind as the library writes it, which are those of the language, and the ones a method takes.
fn kind_of(ty: &SType, kinds: &[KindParam]) -> Ty {
    if let Some(kind) = kinds.iter().find(|kind| kind.name == ty.name) {
        return Ty::taken(kind);
    }
    let mut held: Vec<Ty> = ty.args.iter().map(|arg| kind_of(arg, kinds)).collect();
    if let Some(kind) = Number::of(&ty.name).map(TyKind::Number).or_else(|| plain(&ty.name)) {
        return Ty::of(kind);
    }
    if ty.name == TUPLE {
        return Ty::of(TyKind::Tuple(held));
    }
    let last = held.pop().expect("a kind that holds one");
    match (ty.name.as_str(), held.pop()) {
        (FUNCTION, one) => Ty::func(held.into_iter().chain(one).collect(), last),
        ("Map", Some(key)) => Ty::map(key, last),
        ("Result", Some(ok)) => Ty::result(ok, last),
        ("Set", None) => Ty::set(last),
        ("Option", None) => Ty::opt(last),
        ("List", None) => Ty::list(last),
        (name, _) => unreachable!("{name} is no kind of the library"),
    }
}

/// The methods that take a pattern.
pub(super) fn of_patterns() -> Vec<&'static str> {
    let of = library(&TyKind::Text).expect("the methods of a Text");
    let mut names = of.names();
    names.retain(|name| of.named(name).any(|method| method.takes.contains(&Takes::Pattern)));
    names
}

impl Takes {
    /// The kind a value it takes is of; none when it is held to more than a kind.
    pub(super) fn kind(&self) -> Option<Ty> {
        match self {
            Takes::Kind(kind) => Some(kind.clone()),
            Takes::Rounding | Takes::Algorithm | Takes::Share | Takes::Pattern => None,
        }
    }

    /// The words it is one of, written; none of what is a value.
    pub(super) fn words(&self) -> Vec<&'static str> {
        match self {
            Takes::Rounding => ROUNDINGS.to_vec(),
            Takes::Algorithm => ALGORITHMS.iter().map(|(name, _)| *name).collect(),
            Takes::Kind(_) | Takes::Share | Takes::Pattern => Vec::new(),
        }
    }

    /// What it takes, as a mistake says it, where a kind it takes is `shown`.
    pub(super) fn said(&self, shown: impl Fn(&Ty) -> String) -> String {
        match self {
            Takes::Kind(kind) => return shown(kind),
            Takes::Rounding => "rounding",
            Takes::Algorithm => "an algorithm",
            Takes::Share => "Int or Decimal",
            Takes::Pattern => "a pattern",
        }
        .to_string()
    }

    /// Whether a value is one of its words.
    pub(super) fn is_word(&self, given: &Expr) -> bool {
        matches!(&given.kind, ExprKind::Text(text) if self.words().contains(&text.as_str()))
    }
}

/// The methods of a kind of value.
pub(super) fn library(kind: &TyKind) -> Option<&'static Asked> {
    named(
        &OF_VALUES,
        match kind {
            TyKind::Text => "Text",
            TyKind::List(_) => "List",
            TyKind::Money(_) => "Money",
            TyKind::Id => "Id",
            TyKind::Number(Number::Decimal) => "Decimal",
            TyKind::Number(Number::Float) => "Float",
            TyKind::Number(_) => "Int",
            TyKind::Time => "Time",
            TyKind::Duration => "Duration",
            TyKind::Date => "Date",
            TyKind::TimeOfDay => "TimeOfDay",
            TyKind::Zoned => "Zoned",
            TyKind::Bytes => "Bytes",
            TyKind::Map(..) => "Map",
            TyKind::Set(_) => "Set",
            _ => return None,
        },
    )
}

fn named(all: &'static [Asked], name: &str) -> Option<&'static Asked> {
    all.iter().find(|one| one.kind() == name)
}

/// The kinds whose values have a method, by their names, for one asked of a value of another kind.
pub(super) fn kinds_with(method: &str) -> Vec<&'static str> {
    OF_VALUES.iter().filter(|of| of.lines().iter().any(|line| line.name == method)).map(Asked::kind).collect()
}

/// Whether a name is a kind that is asked something itself, `Id.new()`, `u8.of(x)`, `Date.parse(text)`,
/// `Json.write(order)`.
pub(super) fn is_asked(name: &str) -> bool {
    matches!(name, "Id" | JSON) || Number::of(name).is_some() || asked(name).is_some()
}

/// How a program makes a value of a kind of the language, where it writes the name of the kind for one, `Int(typed)`;
/// none of a name that is no kind.
pub(super) fn made(name: &str) -> Option<String> {
    Some(match name {
        "Text" => "a text shows a value in a hole: \"{x}\"".into(),
        "List" => "a list is written [1, 2], and 0..3 is one of the numbers from 0 up to 3".into(),
        JSON => "Json.read[Json](text) reads one, and Json.Null, Json.Text(text), and its other tags are some".into(),
        _ if Number::of(name).is_some() => {
            format!(
                "{name}.of(n) makes one of another number, and {name}.parse(text) is an Option of what a text writes"
            )
        }
        _ => {
            let names: Vec<String> = asked(name)?.names().iter().map(|of| format!("{name}.{of}(...)")).collect();
            match names.as_slice() {
                [first @ .., last] if first.len() > 1 => format!("{}, or {last}", first.join(", ")),
                few => few.join(" or "),
            }
        }
    })
}

/// What a kind is asked of itself, by its name.
pub(super) fn asked(name: &str) -> Option<&'static Asked> {
    named(&OF_KINDS, name)
}
