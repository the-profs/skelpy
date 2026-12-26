//! The kinds of data (docs/design/data.md): their bytes there and back, in one form; the order of keys; maps and sets
//! held against those of Rust; and days and zones against a calendar counted one day at a time.

use skelpy_core::value::codec::{decode, encode};
use skelpy_core::value::json::{json_of, parse_json};
use skelpy_core::value::key::{Key, map_of, set_of};
use skelpy_core::value::number::{Decimal, Float, Number};
use skelpy_core::value::time::{Date, TimeOfDay, Zoned, parse_duration, show_duration};
use skelpy_core::value::{Currency, Rec, Value};
use skelpy_core::zones::{Zone, read_time};
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

const DAY: i64 = 86_400_000;

// Values drawn in an order of their own, the same in every run.
struct Draw(u64);

impl Draw {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % n as u64).expect("small")
    }

    // Small numbers often, so that two values are equal now and then, and the ends of 64 bits.
    fn int(&mut self) -> i64 {
        match self.below(6) {
            0 => i64::MIN,
            1 => i64::MAX,
            2 => self.next().cast_signed(),
            _ => i64::try_from(self.below(5)).expect("small") - 2,
        }
    }

    fn day(&mut self) -> Date {
        let (first, last) = (Date::of(1, 1, 1).expect("a day").days(), Date::of(9999, 12, 31).expect("a day").days());
        let span = usize::try_from(last - first + 1).expect("days");
        Date::of_days(first + i64::try_from(self.below(span)).expect("days")).expect("a day of the calendar")
    }

    fn zone(&mut self) -> Zone {
        let names = ["UTC", "Europe/Rome", "America/New_York", "Asia/Kolkata", "Pacific/Apia", "+05:45", "-03:30"];
        Zone::of(names[self.below(names.len())]).expect("a zone")
    }

    fn clock(&mut self) -> TimeOfDay {
        TimeOfDay::of_ms(i64::try_from(self.below(86_400_000)).expect("small")).expect("a time of day")
    }

    fn text(&mut self) -> Value {
        Value::text(["", "a", "b", "ab", "é", "🌍", "A"][self.below(7)])
    }

    fn bytes(&mut self) -> Value {
        Value::Bytes((0..self.below(4)).map(|_| u8::try_from(self.below(256)).expect("a byte")).collect())
    }

    fn key(&mut self, depth: usize) -> Value {
        let kind = self.below(if depth < 2 { 15 } else { 14 });
        self.key_of(kind, depth)
    }

    fn key_of(&mut self, kind: usize, depth: usize) -> Value {
        match kind {
            0 => Value::Int(self.int()),
            1 => Value::Bool(self.below(2) == 0),
            2 => self.text(),
            3 => Value::Id([u8::try_from(self.below(3)).expect("a byte"); 16]),
            4 => Value::Time(self.int()),
            5 => Value::Duration(self.int()),
            6 => Value::Date(self.day()),
            7 => self.bytes(),
            8 => Value::Tag(["Open", "Paid"][self.below(2)].into()),
            9 => Value::Money { amount: self.int(), currency: Currency::of("EUR").expect("a currency") },
            10 => Value::Decimal(Decimal::parse(["0", "1.5", "-1.5", "10"][self.below(4)]).expect("a decimal")),
            11 => Value::Float(Float::of([0.0, 1.5, -1.5, 1e300][self.below(4)]).expect("a float")),
            12 => Value::TimeOfDay(self.clock()),
            13 => Value::Zone(self.zone()),
            _ => Value::Tuple((0..2 + self.below(2)).map(|_| self.key(depth + 1)).collect()),
        }
    }

    fn value(&mut self, depth: usize) -> Value {
        let many = if depth < 3 { self.below(4) } else { 0 };
        match self.below(9) {
            0 => Value::Zoned(Zoned { at: self.int() % (200 * 365 * DAY), zone: self.zone() }),
            1 => Value::Tuple((0..2 + many).map(|_| self.value(depth + 1)).collect::<Vec<_>>().into()),
            2 => {
                // The keys of a map are of one kind.
                let kind = self.below(15);
                let one = |draw: &mut Draw| match kind {
                    14 => key(Value::Tuple([draw.text(), draw.text()].into())),
                    kind => key(draw.key_of(kind, 1)),
                };
                Value::Map(map_of((0..many).map(|_| (one(self), self.value(depth + 1))).collect()))
            }
            3 => Value::Set(set_of((0..many).map(|_| key(self.key(1))).collect())),
            4 => Value::List((0..many).map(|_| self.value(depth + 1)).collect()),
            5 => {
                Value::Rec(Rec::sorted((0..many).map(|at| (format!("f{at}").into(), self.value(depth + 1))).collect()))
            }
            6 if depth < 3 => Value::Some(Arc::new(self.value(depth + 1))),
            _ => self.key(1),
        }
    }
}

fn key(value: Value) -> Key {
    Key::of(value).expect("a key")
}

#[test]
fn a_value_is_read_back_from_its_bytes_and_two_equal_values_are_the_same_bytes() {
    let mut draw = Draw(20_261_223);
    let mut before: Option<(Value, Vec<u8>)> = None;
    let mut same = 0;
    for _ in 0..20_000 {
        let value = draw.value(0);
        let bytes = encode(&value).expect("it is short");
        assert_eq!(decode(&bytes).as_ref(), Ok(&value), "{}", value.show());
        if let Some((other, others)) = before.take() {
            assert_eq!(value == other, bytes == others, "{} and {}", value.show(), other.show());
            same += usize::from(value == other);
        }
        // Its JSON is JSON, and reads back as what was written.
        let json = json_of(&value, &mut |_| unreachable!("nobody's value is here"));
        assert_eq!(parse_json(&json.line()).expect("JSON").line(), json.line(), "{}", value.show());
        before = Some((value, bytes));
    }
    assert!(same > 20, "{same} pairs were equal");
}

#[test]
fn bytes_that_are_cut_or_changed_are_refused_or_are_of_another_value_in_its_one_form() {
    let mut draw = Draw(7);
    let (mut refused, mut read) = (0, 0);
    for _ in 0..4_000 {
        let value = draw.value(0);
        let mut bytes = encode(&value).expect("it is short");
        assert!(decode(&bytes[..draw.below(bytes.len())]).is_err(), "{} cut short is read", value.show());
        let at = draw.below(bytes.len());
        bytes[at] ^= 1 << draw.below(8);
        match decode(&bytes) {
            Err(_) => refused += 1,
            Ok(other) => {
                // A byte of a truth other than 1 is false, the one thing read of two forms.
                read += 1;
                let again = encode(&other).expect("it is short");
                assert_eq!(decode(&again), Ok(other), "{}", value.show());
            }
        }
    }
    assert!(refused > 500 && read > 500, "{refused} refused and {read} read");
}

#[test]
fn the_order_of_keys_is_one_order_and_two_keys_are_equal_as_their_values_are() {
    let mut draw = Draw(11);
    let mut keys: Vec<Key> = (0..400).map(|_| key(draw.key(0))).collect();
    for a in &keys {
        for b in &keys {
            assert_eq!(a.cmp(b), b.cmp(a).reverse(), "{} and {}", a.value().show(), b.value().show());
            assert_eq!(a.cmp(b) == Ordering::Equal, a.value() == b.value(), "{}", a.value().show());
        }
    }
    // An order that is not one, a < b < c < a, leaves a sorted list out of order somewhere.
    keys.sort();
    for (at, a) in keys.iter().enumerate() {
        assert!(keys[at..].iter().all(|b| a <= b), "{} is not in its place", a.value().show());
    }
}

#[test]
fn a_map_and_a_set_are_those_of_rust() {
    let mut draw = Draw(13);
    for _ in 0..200 {
        let (mut map, mut set) = (map_of(Vec::new()), set_of(Vec::new()));
        let (mut maps, mut sets): (BTreeMap<i64, i64>, BTreeSet<i64>) = (BTreeMap::new(), BTreeSet::new());
        for step in 0..i64::try_from(draw.below(300)).expect("small") {
            let n = i64::try_from(draw.below(80)).expect("small");
            let at = key(Value::Int(n));
            if draw.below(3) == 0 {
                assert_eq!(map.get(&at).is_some(), maps.contains_key(&n));
                (map, set) = (map.remove(&at), set.remove(&at));
                maps.remove(&n);
                sets.remove(&n);
            } else {
                (map, set) = (map.insert(at.clone(), Value::Int(step)), set.insert(at, ()));
                maps.insert(n, step);
                sets.insert(n);
            }
        }
        let entries = maps.iter().map(|(n, step)| (key(Value::Int(*n)), Value::Int(*step)));
        // Made one key after another or whole, a map is one value.
        assert_eq!(Value::Map(map.clone()), Value::Map(map_of(entries.clone().rev().collect())));
        assert!(map.iter().map(|(at, value)| (at.clone(), value.clone())).eq(entries));
        let held = sets.iter().map(|n| key(Value::Int(*n)));
        assert_eq!(Value::Set(set), Value::Set(set_of(held.rev().collect())));
        assert_eq!((map.len(), map.is_empty()), (maps.len(), maps.is_empty()));
    }
}

// Whether a year of the calendar has a 29 February.
fn leap(year: i64) -> bool {
    year % 4 == 0 && (year % 100 != 0 || year % 400 == 0)
}

fn length(year: i64, month: i64) -> i64 {
    match month {
        2 if leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

#[test]
fn every_day_of_the_calendar_follows_the_one_before() {
    let mut days = Date::of(1, 1, 1).expect("the first day").days();
    // The first day of the year 1 is a Monday.
    let mut weekday = 1;
    for year in 1..=9999 {
        for month in 1..=12 {
            let last = length(year, month);
            for day in 1..=last {
                let date = Date::of(year, month, day).expect("a day");
                assert_eq!((date.days(), date.parts(), date.weekday()), (days, (year, month, day), weekday));
                days += 1;
                weekday = weekday % 7 + 1;
            }
            assert_eq!(Date::of(year, month, last + 1), None);
        }
    }
    assert_eq!(Date::of_days(days), None);
}

#[test]
fn a_month_added_keeps_the_day_or_takes_the_last_one() {
    let mut draw = Draw(17);
    for _ in 0..20_000 {
        let from = draw.day();
        let months = i64::try_from(draw.below(4_000)).expect("small") - 2_000;
        let (year, month, day) = from.parts();
        let count = year * 12 + month - 1 + months;
        let (year, month) = (count.div_euclid(12), count.rem_euclid(12) + 1);
        let expected = Date::of(year, month, day.min(length(year, month)));
        assert_eq!(from.plus_months(months), expected, "{} and {months} months", from.show());
        assert_eq!(Date::parse(&from.show()), Some(from));
    }
    for far in [i64::MIN, i64::MAX] {
        assert_eq!((draw.day().plus_months(far), draw.day().plus_days(far)), (None, None));
    }
}

#[test]
fn an_hour_of_a_day_in_a_zone_is_the_instant_that_shows_it_there() {
    let mut draw = Draw(19);
    let (mut shown, mut skipped) = (0, 0);
    let first = Date::of(1970, 1, 2).expect("a day").days();
    for _ in 0..40_000 {
        let zone = draw.zone();
        let day = Date::of_days(first + i64::try_from(draw.below(130 * 365)).expect("small")).expect("a day");
        let clock = TimeOfDay::of_ms(i64::try_from(draw.below(86_400)).expect("small") * 1000).expect("a time of day");
        let there = day.at(clock, zone);
        // An hour a clock skips is the one after the gap, a day at most later; any other is shown as it was asked.
        if (there.date(), there.clock()) == (Some(day), clock) {
            shown += 1;
            let hour_before = Zoned { at: there.at - 3_600_000, zone };
            assert_ne!((hour_before.date(), hour_before.clock()), (Some(day), clock), "the first of two is taken");
        } else {
            skipped += 1;
            let days = there.date().expect("a day").days() - day.days();
            let late = days * DAY + there.clock().ms() - clock.ms();
            assert!((1..=DAY).contains(&late), "{} for {} at {}", there.show(), day.show(), clock.show());
        }
        // The text of a time in a zone holds its instant.
        let text = there.show();
        assert_eq!(read_time(text.split(' ').next().expect("an instant")), Some(there.at), "{text}");
    }
    assert!(shown > 39_000 && skipped > 0, "{shown} shown and {skipped} skipped");
}

#[test]
fn a_length_of_time_is_read_back_from_its_text() {
    let mut draw = Draw(23);
    for _ in 0..20_000 {
        let ms = draw.int() >> draw.below(50);
        assert_eq!(parse_duration(&show_duration(ms)), Some(ms), "{ms}");
    }
}

#[test]
fn the_kinds_of_numbers_are_keys_by_their_value() {
    let read = |kind: &str, text: &str| Number::of(kind).and_then(|kind| kind.parse(text)).expect("a number");
    assert_eq!(key(read("Decimal", "1.50")), key(read("Decimal", "1.5")));
    assert!(key(read("u64", "18446744073709551615")) > key(read("u64", "9")));
    assert!(key(read("i8", "-1")) < key(read("i8", "1")));
}
