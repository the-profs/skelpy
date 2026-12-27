//! The kinds of time beside an instant: a length of time, `1d 2h 30min`; a day of the calendar, `2026-12-25`; a time of
//! day, `09:30`; and an instant read in a zone, `2026-12-25T09:30:00+01:00 Europe/Rome`. The calendar is the proleptic
//! one of ISO 8601, and the zones are those of the binary (`zones`), so each is worked out alike on every machine.

use crate::zones::{Zone, civil, days_of, instant_of, read_day, read_wall, show_day};
use std::cmp::Ordering;
use std::fmt::Write as _;

/// A day, in milliseconds.
const DAY: i64 = 86_400_000;

/// The units of a length of time as a program writes them, `10.min`, each with its milliseconds.
pub const UNITS: [(&str, i64); 9] = [
    ("ms", 1),
    ("s", 1000),
    ("min", 60_000),
    ("hour", 3_600_000),
    ("hours", 3_600_000),
    ("day", DAY),
    ("days", DAY),
    ("year", 365 * DAY),
    ("years", 365 * DAY),
];

/// The milliseconds of a unit of a length of time, `min`; none of a word that is no unit.
#[must_use]
pub fn unit_ms(word: &str) -> Option<i64> {
    UNITS.iter().find(|(unit, _)| *unit == word).map(|(_, ms)| *ms)
}

/// A length of time as a program writes it, in the largest unit it is a whole number of, `90.min`, `2.days`.
#[must_use]
pub fn write_duration(ms: i64) -> String {
    let of = SHOWN.iter().find(|(_, size)| ms != 0 && ms.unsigned_abs().is_multiple_of(*size));
    let (unit, size) = of.copied().unwrap_or(("ms", 1));
    let sign = if ms < 0 { "-" } else { "" };
    format!("{sign}{}", count_of(ms.unsigned_abs() / size, unit))
}

/// As `write_duration`, and one that is over 999 of its unit as the sum of more, which is what is read of it,
/// `1.day + 20.hours + 7.min`.
#[must_use]
pub fn write_duration_by_units(ms: i64) -> String {
    let mut left = ms.unsigned_abs();
    if SHOWN.iter().any(|(_, size)| left.is_multiple_of(*size) && left / size < 1000) {
        return write_duration(ms);
    }
    let mut parts = Vec::new();
    for (unit, size) in SHOWN {
        if left >= size {
            parts.push(count_of(left / size, unit));
        }
        left %= size;
    }
    let sum = parts.join(" + ");
    match (ms < 0, parts.len()) {
        (false, _) => sum,
        (true, 1) => format!("-{sum}"),
        (true, _) => format!("-({sum})"),
    }
}

// So many of a unit of `SHOWN`, as a program writes them.
fn count_of(count: u64, unit: &str) -> String {
    let unit = match unit {
        "d" if count == 1 => "day",
        "d" => "days",
        "h" if count == 1 => "hour",
        "h" => "hours",
        other => other,
    };
    format!("{count}.{unit}")
}

/// The units a length of time is shown by, the longest first.
const SHOWN: [(&str, u64); 5] = [("d", 86_400_000), ("h", 3_600_000), ("min", 60_000), ("s", 1000), ("ms", 1)];

/// A length of time as a text shows it, by its units, `1d 2h 30min`, `-5s`; none of it is `0s`.
#[must_use]
pub fn show_duration(ms: i64) -> String {
    let mut left = ms.unsigned_abs();
    if left == 0 {
        return "0s".into();
    }
    let mut out = String::new();
    if ms < 0 {
        out.push('-');
    }
    let mut first = true;
    for (unit, size) in SHOWN {
        let count = left / size;
        left %= size;
        if count > 0 {
            let space = if first { "" } else { " " };
            let _ = write!(out, "{space}{count}{unit}");
            first = false;
        }
    }
    out
}

/// The length of time a text says by its units, the longest first and each once, `1d 2h 30min`, `90min`, `-5s`, or as
/// ISO 8601 writes one, `PT1H30M`; none of a text that is not one, or that 64 bits of milliseconds do not hold.
#[must_use]
pub fn parse_duration(text: &str) -> Option<i64> {
    let (minus, body) = text.strip_prefix('-').map_or((false, text), |rest| (true, rest));
    let size = if let Some(iso) = body.strip_prefix('P') { iso_size(iso)? } else { sum(body.split(' '), &SHOWN)? };
    i64::try_from(if minus { -size } else { size }).ok()
}

// The milliseconds of parts that are each digits and a unit, the longest unit first and each once.
fn sum<'t>(parts: impl Iterator<Item = &'t str>, units: &[(&str, u64)]) -> Option<i128> {
    let mut units = units.iter();
    let mut total: i128 = 0;
    for part in parts {
        let (count, unit) = part.split_at(part.bytes().take_while(u8::is_ascii_digit).count());
        let (_, size) = units.find(|(name, _)| *name == unit)?;
        total = total.checked_add(i128::from(count.parse::<u64>().ok()?).checked_mul(i128::from(*size))?)?;
    }
    Some(total)
}

// The milliseconds of what ISO 8601 writes after the `P` of a length of time: weeks and days, of 24 hours each, and after
// a `T` hours, minutes, and seconds, which may have a part, to the thousandth. Years and months are of no one length.
fn iso_size(text: &str) -> Option<i128> {
    let units = |text| str::split_inclusive(text, |letter: char| letter.is_ascii_uppercase());
    let (days, clock) = text.split_once('T').map_or((text, None), |(days, clock)| (days, Some(clock)));
    if clock.unwrap_or(days).is_empty() {
        return None;
    }
    let days = sum(units(days), &[("W", 604_800_000), ("D", 86_400_000)])?;
    let clock = clock.unwrap_or_default();
    let (clock, part) = match clock.split_once('.') {
        Some((whole, part)) => {
            let part = part.strip_suffix('S')?.trim_end_matches('0');
            let digits = part.len() <= 3 && part.bytes().all(|b| b.is_ascii_digit());
            (format!("{whole}S"), digits.then(|| format!("{part:0<3}").parse::<i128>().ok()).flatten()?)
        }
        None => (clock.to_string(), 0),
    };
    Some(days + sum(units(&clock), &[("H", 3_600_000), ("M", 60_000), ("S", 1000)])? + part)
}

/// A length of time as ISO 8601 writes one, in hours, minutes, and seconds, `PT1H30M`, `-PT5.250S`; none of it is `PT0S`.
/// A day is 24 hours there, since a day of a calendar may be of another length.
#[must_use]
pub fn iso_duration(ms: i64) -> String {
    let size = ms.unsigned_abs();
    let (hours, minutes, seconds, part) = (size / 3_600_000, size / 60_000 % 60, size / 1000 % 60, size % 1000);
    let mut out = String::from(if ms < 0 { "-PT" } else { "PT" });
    if hours > 0 {
        let _ = write!(out, "{hours}H");
    }
    if minutes > 0 {
        let _ = write!(out, "{minutes}M");
    }
    if part > 0 {
        let _ = write!(out, "{seconds}.{part:03}S");
    } else if seconds > 0 || size < 1000 {
        let _ = write!(out, "{seconds}S");
    }
    out
}

/// A day of the calendar, from the year 1 to the year 9999, as its count of days since 1970.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date(i32);

impl Date {
    /// The first day a `Date` is.
    pub const FIRST: Date = Date(-719_162);
    /// The last.
    pub const LAST: Date = Date(2_932_896);

    /// The day so many days after the first of 1970, when it is one a `Date` holds.
    #[must_use]
    pub fn of_days(days: i64) -> Option<Date> {
        let day = Date(i32::try_from(days).ok()?);
        (Date::FIRST..=Date::LAST).contains(&day).then_some(day)
    }

    /// Its count of days since 1970.
    #[must_use]
    pub fn days(self) -> i64 {
        i64::from(self.0)
    }

    /// The day of a year, a month, and a day of the month, when the calendar has it.
    #[must_use]
    pub fn of(year: i64, month: i64, day: i64) -> Option<Date> {
        if !(1..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=month_days(year, month)).contains(&day) {
            return None;
        }
        Date::of_days(days_of(year, month, day))
    }

    /// Its year, its month, and its day of the month.
    #[must_use]
    pub fn parts(self) -> (i64, i64, i64) {
        civil(self.days())
    }

    /// Its day of the week, 1 for Monday to 7 for Sunday, as ISO 8601 counts them.
    #[must_use]
    pub fn weekday(self) -> i64 {
        // 1970 began on a Thursday.
        (self.days() + 3).rem_euclid(7) + 1
    }

    /// So many days later.
    #[must_use]
    pub fn plus_days(self, days: i64) -> Option<Date> {
        Date::of_days(self.days().checked_add(days)?)
    }

    /// The same day of the month so many months later, or the last day of a month that is shorter.
    #[must_use]
    pub fn plus_months(self, months: i64) -> Option<Date> {
        let (year, month, day) = self.parts();
        let count = (year * 12 + month - 1).checked_add(months)?;
        let (year, month) = (count.div_euclid(12), count.rem_euclid(12) + 1);
        if !(1..=9999).contains(&year) {
            return None;
        }
        Date::of(year, month, day.min(month_days(year, month)))
    }

    /// The day `2026-12-25` writes, in ten characters and no others.
    #[must_use]
    pub fn parse(text: &str) -> Option<Date> {
        read_day(text).filter(|_| text.len() == 10).and_then(Date::of_days)
    }

    /// The day as ISO 8601 writes it, `2026-12-25`.
    #[must_use]
    pub fn show(self) -> String {
        show_day(self.days())
    }

    /// The instant the clocks of a zone show a time of this day (`instant_of`).
    #[must_use]
    pub fn at(self, clock: TimeOfDay, zone: Zone) -> Zoned {
        Zoned { at: instant_of(self.days() * DAY + clock.ms(), zone), zone }
    }
}

// How many days a month has.
fn month_days(year: i64, month: i64) -> i64 {
    match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// A time of day, what a clock on a wall shows, `09:30`, as its count of milliseconds after midnight.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimeOfDay(u32);

impl TimeOfDay {
    /// The start of the day, `00:00`.
    pub const MIDNIGHT: TimeOfDay = TimeOfDay(0);

    /// The time so many milliseconds after midnight, when the day has it.
    #[must_use]
    pub fn of_ms(ms: i64) -> Option<TimeOfDay> {
        u32::try_from(ms).ok().filter(|ms| i64::from(*ms) < DAY).map(TimeOfDay)
    }

    /// Its count of milliseconds after midnight.
    #[must_use]
    pub fn ms(self) -> i64 {
        i64::from(self.0)
    }

    /// The time of an hour, a minute, and a second, when a clock shows it.
    #[must_use]
    pub fn of(hour: i64, minute: i64, second: i64) -> Option<TimeOfDay> {
        let shown = (0..24).contains(&hour) && (0..60).contains(&minute) && (0..60).contains(&second);
        shown.then(|| TimeOfDay::of_ms(((hour * 60 + minute) * 60 + second) * 1000)).flatten()
    }

    /// The hour it shows, from 0 to 23.
    #[must_use]
    pub fn hour(self) -> i64 {
        self.ms() / 3_600_000
    }

    /// The minute it shows.
    #[must_use]
    pub fn minute(self) -> i64 {
        self.ms() / 60_000 % 60
    }

    /// The second it shows.
    #[must_use]
    pub fn second(self) -> i64 {
        self.ms() / 1000 % 60
    }

    /// The time `09:30`, `09:30:15`, or `09:30:15.250` writes, two digits for each and three for the thousandths; none
    /// of a text that is not one.
    #[must_use]
    pub fn parse(text: &str) -> Option<TimeOfDay> {
        fn number(digits: &str, many: usize) -> Option<i64> {
            (digits.len() == many && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().ok()).flatten()
        }
        let (hour, rest) = text.split_once(':')?;
        let (minute, rest) = rest.split_once(':').map_or((rest, None), |(minute, rest)| (minute, Some(rest)));
        let (second, ms) = match rest.map(|rest| rest.split_once('.').map_or((rest, None), |(s, ms)| (s, Some(ms)))) {
            None => (0, 0),
            Some((second, ms)) => (number(second, 2)?, ms.map_or(Some(0), |ms| number(ms, 3))?),
        };
        TimeOfDay::of_ms(TimeOfDay::of(number(hour, 2)?, number(minute, 2)?, second)?.ms() + ms)
    }

    /// The time as ISO 8601 writes it, `09:30`, with its seconds when it has some, `09:30:15`, and its thousandths of one
    /// when it has some, `09:30:15.250`.
    #[must_use]
    pub fn show(self) -> String {
        let mut out = format!("{:02}:{:02}", self.hour(), self.minute());
        let ms = self.ms() % 1000;
        if self.second() != 0 || ms != 0 {
            let _ = write!(out, ":{:02}", self.second());
        }
        if ms != 0 {
            let _ = write!(out, ".{ms:03}");
        }
        out
    }
}

/// An instant, and the zone it is read in. Two are equal when both are; they are ordered by their instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Zoned {
    /// The instant, in milliseconds since 1970.
    pub at: i64,
    /// The zone.
    pub zone: Zone,
}

impl Zoned {
    // What its clock shows, in milliseconds, as if it were UTC.
    fn wall(self) -> i128 {
        i128::from(self.at) + i128::from(self.zone.offset_at(self.at))
    }

    // The day its calendar shows, as its count since 1970.
    fn day(self) -> i64 {
        i64::try_from(self.wall().div_euclid(i128::from(DAY))).expect("fewer days than milliseconds")
    }

    /// The day its calendar shows, when it is one a `Date` holds.
    #[must_use]
    pub fn date(self) -> Option<Date> {
        Date::of_days(self.day())
    }

    /// What its clock shows.
    #[must_use]
    pub fn clock(self) -> TimeOfDay {
        let ms = i64::try_from(self.wall().rem_euclid(i128::from(DAY)));
        ms.ok().and_then(TimeOfDay::of_ms).unwrap_or(TimeOfDay::MIDNIGHT)
    }

    /// The same hour of the day a `Date` moves to, in its zone. An hour that the clocks show twice stays the one of the
    /// two that it was, where both days have the offset it was read at.
    #[must_use]
    pub fn moved(self, to: impl FnOnce(Date) -> Option<Date>) -> Option<Zoned> {
        let to = to(self.date()?)?;
        let shown = to.days() * DAY + self.clock().ms();
        let alike = Zoned { at: shown - self.zone.offset_at(self.at), zone: self.zone };
        Some(if alike.wall() == i128::from(shown) { alike } else { to.at(self.clock(), self.zone) })
    }

    /// The instant and the zone a text writes, as `show` does, `2026-12-25T09:30:00+01:00 Europe/Rome`, or with an
    /// offset alone, which is then its zone; none of a text that says neither.
    #[must_use]
    pub fn parse(text: &str) -> Option<Zoned> {
        let (at, zone) = text.split_once(' ').map_or((text, None), |(at, name)| (at, Some(name)));
        let clock = at.find('T')?;
        let sign = clock + at.get(clock..)?.find(['+', '-', 'Z'])?;
        let (wall, offset) = at.split_at(sign);
        // An offset is of hours and minutes, but for a few zones before 1973, whose offset has seconds.
        let (minutes, seconds) = match offset.len() {
            9 => (offset.get(..6)?, offset.get(6..)?.strip_prefix(':')?),
            _ => (offset, "0"),
        };
        let fixed = if offset == "Z" { Zone::Offset(0) } else { Zone::of(minutes)? };
        let seconds: i64 = Some(seconds).filter(|s| s.bytes().all(|b| b.is_ascii_digit()))?.parse().ok()?;
        let ahead = fixed.offset_at(0) + if offset.starts_with('-') { -seconds } else { seconds } * 1000;
        let at = i64::try_from(read_wall(wall)? - i128::from(ahead)).ok()?;
        Some(Zoned { at, zone: zone.map_or(Some(fixed), Zone::of)? })
    }

    /// The instant as ISO 8601 writes it, with its offset and its zone when the zone has a name:
    /// `2026-12-25T09:30:00+01:00 Europe/Rome`, with the thousandths of a second when there are some.
    #[must_use]
    pub fn show(self) -> String {
        let clock = self.clock();
        let mut out = show_day(self.day());
        let _ = write!(out, "T{:02}:{:02}:{:02}", clock.hour(), clock.minute(), clock.second());
        if clock.ms() % 1000 != 0 {
            let _ = write!(out, ".{:03}", clock.ms() % 1000);
        }
        // An offset is of whole minutes, but for a few zones before 1973.
        let offset = self.zone.offset_at(self.at) / 1000;
        let sign = if offset < 0 { '-' } else { '+' };
        let offset = offset.abs();
        let _ = write!(out, "{sign}{:02}:{:02}", offset / 3600, offset / 60 % 60);
        if offset % 60 != 0 {
            let _ = write!(out, ":{:02}", offset % 60);
        }
        if let Zone::Named(_) = self.zone {
            out.push(' ');
            out.push_str(&self.zone.name());
        }
        out
    }
}

impl PartialOrd for Zoned {
    fn partial_cmp(&self, other: &Zoned) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Zoned {
    fn cmp(&self, other: &Zoned) -> Ordering {
        self.at.cmp(&other.at).then_with(|| self.zone.cmp(&other.zone))
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Date, TimeOfDay, Zoned, iso_duration, parse_duration, show_duration, write_duration, write_duration_by_units,
    };
    use crate::zones::Zone;

    // On 25 October 2026 the clocks of Rome show each minute from 02:00 to 03:00 twice.
    #[test]
    fn an_hour_shown_twice_stays_the_one_of_the_two_that_it_was() {
        let read = |text: &str| Zoned::parse(text).expect(text);
        for text in ["2026-10-25T02:30:00+02:00 Europe/Rome", "2026-10-25T02:30:00+01:00 Europe/Rome"] {
            assert_eq!(read(text).moved(Some), Some(read(text)), "{text}");
        }
        let day_after = |text: &str| read(text).moved(|date| date.plus_days(1)).map(Zoned::show);
        let noon = "2026-10-26T02:30:00+01:00 Europe/Rome";
        assert_eq!(day_after("2026-10-25T02:30:00+02:00 Europe/Rome").as_deref(), Some(noon));
        // A day that does not have the offset it was read at shows the first of the two.
        let first = "2026-10-25T02:30:00+02:00 Europe/Rome";
        assert_eq!(day_after("2026-10-24T02:30:00+02:00 Europe/Rome").as_deref(), Some(first));
    }

    #[test]
    fn a_duration_is_written_as_iso_8601_does_and_read_back() {
        for (ms, text) in [
            (0, "PT0S"),
            (1, "PT0.001S"),
            (-300_000, "-PT5M"),
            (5_400_000, "PT1H30M"),
            (90_061_001, "PT25H1M1.001S"),
            (i64::MAX, "PT2562047788015H12M55.807S"),
            (i64::MIN, "-PT2562047788015H12M55.808S"),
        ] {
            assert_eq!(iso_duration(ms), text);
            assert_eq!(parse_duration(text), Some(ms), "{text}");
        }
        for (ms, text) in [(86_400_000, "P1D"), (694_800_000, "P1W1DT1H"), (90_000, "PT90S"), (1500, "PT1.50000S")] {
            assert_eq!(parse_duration(text), Some(ms), "{text}");
        }
        // A year and a month are of no one length, and what is under a millisecond is not dropped.
        for wrong in
            ["P", "PT", "P1Y", "P1M", "P1DT", "PT1", "PT1M1H", "P1H", "PT.5S", "PT1.0001S", "PT1.5M", "PT1h", "p1D"]
        {
            assert_eq!(parse_duration(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_duration_is_shown_by_its_units_and_read_back() {
        for (ms, text) in [
            (0, "0s"),
            (1, "1ms"),
            (-5000, "-5s"),
            (5_400_000, "1h 30min"),
            (95_400_000, "1d 2h 30min"),
            (90_061_001, "1d 1h 1min 1s 1ms"),
            (i64::MAX, "106751991167d 7h 12min 55s 807ms"),
            (i64::MIN, "-106751991167d 7h 12min 55s 808ms"),
        ] {
            assert_eq!(show_duration(ms), text);
            assert_eq!(parse_duration(text), Some(ms), "{text}");
        }
        assert_eq!(parse_duration("90min"), Some(5_400_000));
        for (ms, text) in
            [(0, "0.ms"), (5_400_000, "90.min"), (86_400_000, "1.day"), (-7_200_000, "-2.hours"), (1, "1.ms")]
        {
            assert_eq!(write_duration(ms), text);
            assert_eq!(write_duration_by_units(ms), text);
        }
        for (ms, text) in [
            (159_420_000, "1.day + 20.hours + 17.min"),
            (-159_420_000, "-(1.day + 20.hours + 17.min)"),
            (999_000, "999.s"),
            (1_001_000, "16.min + 41.s"),
            (1001, "1.s + 1.ms"),
            (i64::MIN, "-(106751991167.days + 7.hours + 12.min + 55.s + 808.ms)"),
        ] {
            assert_eq!(write_duration_by_units(ms), text);
        }
        for wrong in ["", "-", "5", "s", "1s 2min", "1min  2s", "1min 1min", "+1s", "1.5h", "106751991168d", "1 s"] {
            assert_eq!(parse_duration(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_date_is_a_day_of_the_calendar() {
        let day = |text: &str| Date::parse(text).unwrap_or_else(|| panic!("{text}"));
        assert_eq!((day("0001-01-01"), day("9999-12-31")), (Date::FIRST, Date::LAST));
        assert_eq!(day("1970-01-01").days(), 0);
        assert_eq!((day("2026-12-25").weekday(), day("1969-12-29").weekday()), (5, 1));
        assert_eq!(day("2026-01-31").plus_months(1), Some(day("2026-02-28")));
        assert_eq!(day("2024-02-29").plus_months(12), Some(day("2025-02-28")));
        assert_eq!(day("2026-03-31").plus_months(-13), Some(day("2025-02-28")));
        assert_eq!(
            (Date::LAST.plus_days(1), Date::LAST.plus_months(1), Date::FIRST.plus_months(-1)),
            (None, None, None)
        );
        assert_eq!((Date::LAST.plus_days(i64::MAX), Date::LAST.plus_months(i64::MAX)), (None, None));
        for wrong in ["2026-02-29", "2026-13-01", "2026-00-10", "0000-01-01", "2026-1-1", "26-01-01", "2026-12-25 "] {
            assert_eq!(Date::parse(wrong), None, "{wrong}");
        }
        for days in (Date::FIRST.days()..=Date::LAST.days()).step_by(997) {
            let day = Date::of_days(days).expect("a day");
            assert_eq!(Date::parse(&day.show()), Some(day));
        }
    }

    #[test]
    fn a_time_in_a_zone_shows_its_clock_and_moves_by_its_calendar() {
        let rome = Zone::of("Europe/Rome").expect("a zone");
        let at = |day: &str, clock: &str| {
            Date::parse(day).expect("a day").at(TimeOfDay::parse(clock).expect("a time"), rome)
        };
        assert_eq!(at("2026-12-25", "09:30").show(), "2026-12-25T09:30:00+01:00 Europe/Rome");
        // Nine in the morning is nine in the morning the day after the clocks change, 23 hours later.
        let next = at("2026-03-28", "09:00").moved(|day| day.plus_days(1)).expect("a day");
        assert_eq!((next, next.at - at("2026-03-28", "09:00").at), (at("2026-03-29", "09:00"), 23 * 3_600_000));
        // An hour the clocks skip is the end of the gap, and one they show twice the first.
        assert_eq!(at("2026-03-29", "02:30").show(), "2026-03-29T03:00:00+02:00 Europe/Rome");
        assert_eq!(at("2026-10-25", "02:30").show(), "2026-10-25T02:30:00+02:00 Europe/Rome");
        let offset = Zoned { at: 1, zone: Zone::Offset(-330) };
        assert_eq!(offset.show(), "1969-12-31T18:30:00.001-05:30");
        assert_eq!(offset.date(), Date::parse("1969-12-31"));
        assert_eq!((offset.clock().show(), offset.clock().ms()), ("18:30:00.001".into(), 66_600_001));
        // What it shows is read back, an offset of seconds and an hour shown twice among them.
        let paris = Zoned { at: -2_000_000_000_000, zone: Zone::of("Europe/Paris").expect("a zone") };
        let twice = Zoned { at: at("2026-10-25", "02:30").at + 3_600_000, zone: rome };
        // The last day of UTC is a day of the year 10000 where the clocks are ahead of it, and one is no `Date`.
        let ahead = Zoned { at: 253_402_300_799_999, zone: Zone::Offset(840) };
        assert_eq!((ahead.show().as_str(), ahead.date()), ("+010000-01-01T13:59:59.999+14:00", None));
        let ends =
            [i64::MIN, i64::MAX].map(|at| [Zone::Offset(-720), Zone::Offset(840)].map(|zone| Zoned { at, zone }));
        let others = [next, offset, twice, paris, ahead, Zoned { at: 0, zone: Zone::Offset(0) }];
        for one in ends.into_iter().flatten().chain(others) {
            assert_eq!(Zoned::parse(&one.show()), Some(one), "{}", one.show());
        }
        assert_eq!(Zoned::parse("1970-01-01T00:00:00Z"), Some(Zoned { at: 0, zone: Zone::Offset(0) }));
        for wrong in ["2026-12-25", "2026-12-25T09:30:00", "2026-12-25T09:30:00+01:00 Mars/One", "T+01:00", "+01:00"] {
            assert_eq!(Zoned::parse(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_time_of_day_is_what_a_clock_shows() {
        for (ms, text) in [
            (0, "00:00"),
            (34_200_000, "09:30"),
            (34_215_000, "09:30:15"),
            (34_200_250, "09:30:00.250"),
            (86_399_999, "23:59:59.999"),
        ] {
            let time = TimeOfDay::of_ms(ms).expect("a time");
            assert_eq!((time.show().as_str(), TimeOfDay::parse(text)), (text, Some(time)));
        }
        assert_eq!(TimeOfDay::parse("09:30:00"), TimeOfDay::of(9, 30, 0));
        assert_eq!((TimeOfDay::of_ms(-1), TimeOfDay::of_ms(86_400_000)), (None, None));
        assert_eq!((TimeOfDay::of(24, 0, 0), TimeOfDay::of(0, 60, 0), TimeOfDay::of(0, 0, -1)), (None, None, None));
        for wrong in [
            "",
            ":",
            "9:30",
            "24:00",
            "09:60",
            "09:30:60",
            "09:30:1",
            "0930",
            "09-30",
            "09:30:15.5",
            "09:30.250",
            "+9:30",
            "09:30:",
            "09:30:15.",
            "09:30:15.250.1",
            "09:30:15:10",
        ] {
            assert_eq!(TimeOfDay::parse(wrong), None, "{wrong}");
        }
    }
}
