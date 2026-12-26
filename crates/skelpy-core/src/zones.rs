//! The time zones a program may name, `every 1.day at "03:00" in "Europe/Rome"`: a name of the time-zone database,
//! read without regard to case, or an offset from UTC, `+01:00`, `-0530`, or `+01`. The names are those the calendar
//! of every system knows, written by `scripts/zones.ts` with the offsets of each from 1970 to 2100, which the calendar
//! reads, so an hour of a day is the same instant on every system. They are in the binary of a server; a
//! window is given them when its program reads a zone in it (`give`), and has none before.

use crate::map::Map;
use std::cmp::Ordering;
use std::fmt::Write as _;
use std::sync::OnceLock;

#[cfg(not(target_arch = "wasm32"))]
const OFFSETS: &str = include_str!("../data/offsets.txt");
#[cfg(target_arch = "wasm32")]
const OFFSETS: &str = "";

/// A day, in milliseconds.
const DAY: i64 = 86_400_000;

/// The changes of a zone's offset: the instant of each, in seconds since the epoch, and the offset in seconds before
/// the first and from each one on.
#[derive(Default)]
struct Changes {
    at: Vec<i64>,
    offset: Vec<i64>,
}

// A name of the table: how it is written, what its line says of its offsets, and those, read when first asked.
struct Named {
    name: &'static str,
    text: &'static str,
    changes: OnceLock<Changes>,
}

/// The names in the order of the file, and the place of each by its small letters.
struct Table {
    zones: Vec<Named>,
    places: Map<String, u16>,
}

static TABLE: OnceLock<Table> = OnceLock::new();

fn table() -> &'static Table {
    TABLE.get_or_init(|| read_table(OFFSETS))
}

/// The table of the zones given to a window, whose module does not hold it; what is given after the first is not read.
pub fn give(offsets: String) {
    TABLE.get_or_init(|| read_table(Box::leak(offsets.into_boxed_str())));
}

/// The table of the zones as a server gives it to a window.
#[must_use]
pub fn given() -> &'static str {
    OFFSETS
}

// A line for each zone, after one with the version of the database: its name and its offsets, or its name, `=`, and the
// zone whose offsets are its own.
fn read_table(text: &'static str) -> Table {
    let mut zones: Vec<Named> = Vec::new();
    let mut places: Map<String, u16> = Map::default();
    let mut links: Vec<(usize, &str)> = Vec::new();
    for line in text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
        let (name, text) = line.split_once(' ').unwrap_or((line, ""));
        let (name, same) = name.split_once('=').unwrap_or((name, ""));
        if !same.is_empty() {
            links.push((zones.len(), same));
        }
        places.insert(name.to_ascii_lowercase(), u16::try_from(zones.len()).unwrap_or(u16::MAX));
        zones.push(Named { name, text, changes: OnceLock::new() });
    }
    for (at, same) in links {
        if let Some(of) = places.get(&same.to_ascii_lowercase()) {
            zones[at].text = zones[usize::from(*of)].text;
        }
    }
    Table { zones, places }
}

impl Named {
    fn changes(&self) -> &Changes {
        self.changes.get_or_init(|| {
            let mut parts = self.text.split(' ');
            let start = parts.next().and_then(|start| start.parse().ok()).unwrap_or(0);
            let mut changes = Changes { at: Vec::new(), offset: vec![start] };
            // The table starts at 1970, and each change is counted from the one before.
            let mut at = 0;
            for piece in parts {
                let Some((since, offset)) = piece.split_once(':') else { continue };
                at += i64::from_str_radix(since, 36).unwrap_or(0);
                changes.at.push(at);
                changes.offset.push(offset.parse().unwrap_or(0));
            }
            changes
        })
    }
}

/// A time zone: a name of the database, by its place in the table, or minutes ahead of UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Zone {
    /// A name.
    Named(u16),
    /// Minutes ahead of UTC, less than a day either way.
    Offset(i16),
}

impl Zone {
    /// UTC, as an offset.
    pub const UTC: Zone = Zone::Offset(0);

    /// The zone a text names, in any case, or none.
    #[must_use]
    pub fn of(text: &str) -> Option<Zone> {
        if let Some(rest) = text.strip_prefix(['+', '-']) {
            let minutes = fixed_offset(rest)?;
            return Some(Zone::Offset(if text.starts_with('-') { -minutes } else { minutes }));
        }
        let places = &table().places;
        // A name written as the table writes it in small letters is found without making another text.
        if let Some(at) = places.get(text) {
            return Some(Zone::Named(*at));
        }
        places.get(&text.to_ascii_lowercase()).copied().map(Zone::Named)
    }

    /// How it is written, one way for each: `Europe/Rome`, `+01:00`.
    #[must_use]
    pub fn name(self) -> String {
        match self {
            Zone::Named(at) => {
                table().zones.get(usize::from(at)).map_or_else(String::new, |zone| zone.name.to_string())
            }
            Zone::Offset(minutes) => {
                let sign = if minutes < 0 { '-' } else { '+' };
                let minutes = minutes.unsigned_abs();
                format!("{sign}{:02}:{:02}", minutes / 60, minutes % 60)
            }
        }
    }

    /// How far its clock is ahead of UTC at an instant, in milliseconds, to the second.
    #[must_use]
    pub fn offset_at(self, instant: i64) -> i64 {
        match self {
            Zone::Offset(minutes) => i64::from(minutes) * 60_000,
            Zone::Named(at) => {
                let Some(zone) = table().zones.get(usize::from(at)) else { return 0 };
                let changes = zone.changes();
                let seconds = instant.div_euclid(1000);
                // The last change at or before the instant.
                let at = changes.at.partition_point(|change| *change <= seconds);
                changes.offset[at] * 1000
            }
        }
    }
}

impl PartialOrd for Zone {
    fn partial_cmp(&self, other: &Zone) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Zone {
    // By their names, so the order is the same whatever table of the zones a machine has.
    fn cmp(&self, other: &Zone) -> Ordering {
        if self == other { Ordering::Equal } else { self.name().cmp(&other.name()) }
    }
}

// `HH`, `HH:MM`, or `HHMM`, with hours below 24 and minutes below 60, in minutes.
fn fixed_offset(text: &str) -> Option<i16> {
    let bytes = text.as_bytes();
    if !text.is_ascii() || (bytes.len() == 5 && bytes[2] != b':') || !matches!(bytes.len(), 2 | 4 | 5) {
        return None;
    }
    let two = |at: usize| -> Option<i16> {
        let digits = &text[at..at + 2];
        digits.bytes().all(|b| b.is_ascii_digit()).then(|| digits.parse().ok()).flatten()
    };
    let (hours, minutes) = (two(0)?, if bytes.len() == 2 { 0 } else { two(bytes.len() - 2)? });
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

// The wall time in the zone at an instant, to the second, written as if it were UTC.
fn wall(instant: i64, zone: Zone) -> i64 {
    instant.div_euclid(1000) * 1000 + zone.offset_at(instant)
}

/// The instant at which the clocks of a zone show a wall time. A wall time that happens twice, when the clocks go
/// back, is its first. One that does not happen, when they go forward, is the instant the gap ends at: a job set for
/// 02:30 on the night the clocks go from 02:00 to 03:00 runs at 03:00, and is not skipped.
#[must_use]
pub fn instant_of(local: i64, zone: Zone) -> i64 {
    // The clocks show whole seconds, and what is less than one goes on alike.
    let (local, below) = (local.div_euclid(1000) * 1000, local.rem_euclid(1000));
    // No clock is a day ahead of UTC or behind it, so a day before is before what the clocks of the zone show, whatever
    // they are ahead by, and a day after is after it.
    let before = zone.offset_at(local - DAY);
    let after = zone.offset_at(local + DAY);
    if let Some(found) =
        [local - before, local - after].into_iter().filter(|instant| wall(*instant, zone) == local).min()
    {
        return found + below;
    }
    // The clocks changed between the two instants that would have shown it: the change is found by halves, to the
    // second, where the offset stops being the one before.
    let mut low = local - after;
    let mut high = local - before;
    while high - low > 1000 {
        let middle = low + (high - low).div_euclid(2000) * 1000;
        if zone.offset_at(middle) == before {
            low = middle;
        } else {
            high = middle;
        }
    }
    high
}

/// The first instant after `after` at which a job is due: the minute of the day in the zone, on a day whose count
/// from the epoch in that zone is a multiple of `days`.
#[must_use]
pub fn next_at(after: i64, minute: i64, days: i64, zone: Zone) -> i64 {
    let today = wall(after, zone).div_euclid(DAY);
    for day in today - 1..=today + days + 1 {
        if day.rem_euclid(days) != 0 {
            continue;
        }
        let at = instant_of(day * DAY + minute * 60_000, zone);
        if at > after {
            return at;
        }
    }
    // A day after the next always comes; this is past every one of them.
    instant_of((today + days + 2) * DAY + minute * 60_000, zone)
}

/// The date of a count of days since 1970, in the proleptic calendar: its year, its month, and its day.
#[must_use]
pub fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// The count of days since 1970 of a date of the proleptic calendar.
#[must_use]
pub fn days_of(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A day by its count since 1970, as ISO 8601 writes it, `2026-12-25`: a year before 0 or after 9999 with its sign and at
/// least six digits, `+010000-01-01`, so that a year is never taken for another.
#[must_use]
pub fn show_day(days: i64) -> String {
    let (year, month, day) = civil(days);
    let mut out = String::with_capacity(27);
    let _ = if (0..=9999).contains(&year) { write!(out, "{year:04}") } else { write!(out, "{year:+07}") };
    let _ = write!(out, "-{month:02}-{day:02}");
    out
}

/// The day that a text writes as `show_day` does, as its count since 1970; none for one that no calendar has.
#[must_use]
pub fn read_day(text: &str) -> Option<i64> {
    let (sign, digits) = match text.as_bytes().first()? {
        b'+' => (1, &text[1..]),
        b'-' => (-1, &text[1..]),
        _ => (1, text),
    };
    let mut parts = digits.split('-');
    let mut number = |long: std::ops::RangeInclusive<usize>| -> Option<i64> {
        let part = parts.next().filter(|part| long.contains(&part.len()))?;
        part.bytes().all(|b| b.is_ascii_digit()).then(|| part.parse().ok()).flatten()
    };
    let year = number(if digits.len() == text.len() { 4..=4 } else { 6..=9 })? * sign;
    let (month, day) = (number(2..=2)?, number(2..=2)?);
    let days = days_of(year, month, day);
    // A day past the end of its month is one of another.
    (parts.next().is_none() && civil(days) == (year, month, day)).then_some(days)
}

/// An instant as a command reads one, as JavaScript's `Date.parse` reads the same text: a day alone, `2026-12-05`, at
/// midnight UTC; a day and a time, `2026-12-05T10:00` or with seconds and their fraction, in the zone it says, `Z` or
/// `+01:00`, and without one in `local`, the zone of the machine. None for a text that is not one.
#[must_use]
pub fn read_instant(text: &str, local: Zone) -> Option<i64> {
    let (day, time) = text.split_once('T').map_or((text, None), |(day, time)| (day, Some(time)));
    let mut parts = day.split('-');
    let (year, month, date) = (number(parts.next()?)?, number(parts.next()?)?, number(parts.next()?)?);
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&date) {
        return None;
    }
    let midnight = days_of(year, month, date).checked_mul(DAY)?;
    let Some(time) = time else { return Some(midnight) };
    let (clock, zone) = match time.find(['Z', '+', '-']) {
        Some(at) => (&time[..at], Some(&time[at..])),
        None => (time, None),
    };
    let wall = midnight.checked_add(read_clock(clock)?)?;
    Some(match zone {
        Some("Z") => wall,
        Some(zone) => wall.checked_sub(Zone::of(zone)?.offset_at(0))?,
        None => instant_of(wall, local),
    })
}

fn number(part: &str) -> Option<i64> {
    (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())).then(|| part.parse().ok()).flatten()
}

// The milliseconds after midnight that a clock shows, `10:00` or `10:00:30.25`.
fn read_clock(text: &str) -> Option<i64> {
    let mut fields = text.split(':');
    let (hours, minutes) = (number(fields.next()?)?, number(fields.next()?)?);
    let (seconds, millis) = match fields.next() {
        None => (0, 0),
        Some(seconds) => {
            let (whole, fraction) = seconds.split_once('.').unwrap_or((seconds, ""));
            // A fraction is read to the millisecond, the rest dropped.
            let millis = format!("{:0<3}", fraction.get(..3.min(fraction.len())).unwrap_or(""));
            (number(whole)?, if fraction.is_empty() { 0 } else { number(&millis)? })
        }
    };
    (hours <= 24 && minutes <= 59 && seconds <= 59).then(|| ((hours * 60 + minutes) * 60 + seconds) * 1000 + millis)
}

/// An instant as a program and a service write one, `2026-12-23T11:12:00Z`, with its zone, `Z` or an offset: a time that
/// says none is of no instant, and not read. Its day is one of the calendar and its hour one of the day.
#[must_use]
pub fn read_time(text: &str) -> Option<i64> {
    let zone = text.find('T').and_then(|clock| Some(clock + text[clock..].find(['Z', '+', '-'])?))?;
    let (wall, zone) = text.split_at(zone);
    let zone =
        if zone == "Z" { Zone::Offset(0) } else { Zone::of(zone).filter(|zone| matches!(zone, Zone::Offset(_)))? };
    i64::try_from(read_wall(wall)? - i128::from(zone.offset_at(0))).ok()
}

/// What the calendar and the clock of a zone show, `2026-12-25T09:30:00`, in milliseconds as if it were UTC, which may
/// be a little before the first instant there is or after the last.
#[must_use]
pub fn read_wall(text: &str) -> Option<i128> {
    let (day, clock) = text.split_once('T')?;
    let hour: i64 = clock.get(..2)?.parse().ok()?;
    let clock = read_clock(clock).filter(|_| hour <= 23)?;
    Some(i128::from(read_day(day)?) * i128::from(DAY) + i128::from(clock))
}

/// An instant as JavaScript's `toISOString` writes it, in UTC to the millisecond: `2026-12-16T09:30:00.000Z`.
#[must_use]
pub fn iso_instant(instant: i64) -> String {
    let ms = instant.rem_euclid(DAY);
    let (hour, minute, second) = (ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60);
    let mut out = show_day(instant.div_euclid(DAY));
    let _ = write!(out, "T{hour:02}:{minute:02}:{second:02}.{:03}Z", ms % 1000);
    out
}

#[cfg(test)]
mod tests {
    use super::{Zone, civil, days_of, instant_of, iso_instant, next_at, read_instant, read_time, table};

    fn zone(name: &str) -> Zone {
        Zone::of(name).expect("a zone")
    }

    #[test]
    fn an_instant_is_read_as_javascript_reads_it() {
        assert_eq!(read_instant("1970-01-02", zone("Europe/Rome")), Some(86_400_000));
        assert_eq!(read_instant("2026-12-05T10:00:00Z", zone("UTC")), Some(1_796_464_800_000));
        assert_eq!(read_instant("2026-12-05T11:00:00+01:00", zone("UTC")), Some(1_796_464_800_000));
        assert_eq!(read_instant("2026-12-05T11:00", zone("Europe/Rome")), Some(1_796_464_800_000));
        assert_eq!(read_instant("2026-12-05T10:00:00.25Z", zone("UTC")), Some(1_796_464_800_250));
        assert_eq!(read_instant("2026-13-05", zone("UTC")), None);
        for days in [-800_000, -1, 0, 1, 20_000, 800_000] {
            let (y, m, d) = civil(days);
            assert_eq!(days_of(y, m, d), days);
        }
    }

    #[test]
    fn every_instant_is_read_back_from_what_it_is_written_as() {
        for (at, text) in [
            (253_402_300_800_000, "+010000-01-01T00:00:00.000Z"),
            (253_402_300_799_999, "9999-12-31T23:59:59.999Z"),
            (-62_167_219_200_001, "-000001-12-31T23:59:59.999Z"),
            (-62_167_219_200_000, "0000-01-01T00:00:00.000Z"),
            (i64::MAX, "+292278994-08-17T07:12:55.807Z"),
            (i64::MIN, "-292275055-05-16T16:47:04.192Z"),
        ] {
            assert_eq!((iso_instant(at).as_str(), read_time(text)), (text, Some(at)));
        }
        for wrong in [
            // Past the last instant and before the first, a day no calendar has, and years and zones of no such form.
            "+292278994-08-17T07:12:55.808Z",
            "-292275055-05-16T16:47:04.191Z",
            "+999999999-01-01T00:00:00Z",
            "2026-02-29T00:00:00Z",
            "10000-01-01T00:00:00Z",
            "+2026-01-01T00:00:00Z",
            "+010000-1-01T00:00:00Z",
            "2026-01-01T00:00:00Zulu",
            "2026-01-01T24:00:00Z",
            "2026-01-01T00:00:00",
        ] {
            assert_eq!(read_time(wrong), None, "{wrong}");
        }
        assert_eq!(read_instant("99999999999-01-01", zone("UTC")), None);
    }

    fn iso(instant: i64) -> String {
        // The day and the time of an instant in UTC, as the cases say them.
        let days = instant.div_euclid(86_400_000);
        let ms = instant.rem_euclid(86_400_000);
        let (y, m, d) = civil(days);
        format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60)
    }

    fn utc(y: i64, m: i64, d: i64, h: i64, min: i64) -> i64 {
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let mp = if m > 2 { m - 3 } else { m + 9 };
        let doy = (153 * mp + 2) / 5 + d - 1;
        let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
        (era * 146_097 + doe - 719_468) * 86_400_000 + h * 3_600_000 + min * 60_000
    }

    // The clocks of Cuba stayed on summer time in the winter of 2026, as the version 2026f of the database says.
    #[test]
    fn a_zone_has_the_offsets_of_the_last_version_of_the_database() {
        let hours = |y, m| zone("America/Havana").offset_at(utc(y, m, 15, 12, 0)) / 3_600_000;
        assert_eq!(
            [hours(2025, 12), hours(2026, 7), hours(2026, 12), hours(2027, 7), hours(2027, 12)],
            [-5, -4, -4, -4, -5]
        );
        assert!(Zone::of("# 2026f").is_none() && Zone::of("2026f").is_none());
    }

    #[test]
    fn a_time_the_clocks_skip_runs_when_the_skip_ends() {
        assert_eq!(iso(instant_of(utc(2026, 3, 29, 2, 30), zone("Europe/Rome"))), "2026-03-29T01:00:00Z");
        assert_eq!(iso(instant_of(utc(2026, 10, 4, 2, 15), zone("Australia/Lord_Howe"))), "2026-10-03T15:30:00Z");
        assert_eq!(iso(instant_of(utc(2026, 10, 25, 2, 30), zone("Europe/Rome"))), "2026-10-25T00:30:00Z");
        // Zones that are more than half a day ahead, and one that left a day out.
        assert_eq!(iso(instant_of(utc(2026, 9, 27, 2, 30), zone("Pacific/Auckland"))), "2026-09-26T14:00:00Z");
        assert_eq!(iso(instant_of(utc(2026, 4, 5, 2, 30), zone("Pacific/Auckland"))), "2026-04-04T13:30:00Z");
        assert_eq!(iso(instant_of(utc(2026, 9, 27, 3, 0), zone("Pacific/Chatham"))), "2026-09-26T14:00:00Z");
        assert_eq!(iso(instant_of(utc(2011, 12, 30, 12, 0), zone("Pacific/Apia"))), "2011-12-30T10:00:00Z");
        assert_eq!(iso(instant_of(utc(2011, 12, 31, 0, 0), zone("Pacific/Apia"))), "2011-12-30T10:00:00Z");
        let year50 = utc(50, 6, 1, 0, 0);
        assert_eq!(next_at(year50, 180, 1, zone("UTC")), year50 + 3 * 3_600_000);
        assert_eq!(iso(next_at(utc(2026, 7, 1, 12, 0), 180, 1, zone("europe/rome"))), "2026-07-02T01:00:00Z");
        assert_eq!(iso(next_at(utc(2026, 7, 1, 12, 0), 180, 1, zone("+05:30"))), "2026-07-01T21:30:00Z");
    }

    #[test]
    fn a_zone_is_a_name_of_the_database_or_an_offset() {
        for (given, name) in [
            ("Europe/Rome", "Europe/Rome"),
            ("europe/rome", "Europe/Rome"),
            ("UTC", "UTC"),
            ("US/Pacific", "US/Pacific"),
            ("+01:00", "+01:00"),
            ("-05:30", "-05:30"),
            ("+0100", "+01:00"),
            ("+01", "+01:00"),
            ("-00:00", "+00:00"),
            ("+23:59", "+23:59"),
        ] {
            assert_eq!(Zone::of(given).map(Zone::name).as_deref(), Some(name));
        }
        for wrong in [
            "",
            "+",
            "+24:00",
            "+23:60",
            "+1",
            "+01:0",
            "+01:00:00",
            " +01:00",
            "+0é:00",
            "Z",
            "Mars/Olympus",
            "Factory",
        ] {
            assert_eq!(Zone::of(wrong), None, "{wrong}");
        }
        // The zones of POSIX rules that the time-zone database of 2024b made links, which the calendar of macOS no
        // longer has.
        assert!(!["CST6CDT", "EST5EDT", "MST7MDT", "PST8PDT"].into_iter().any(|name| Zone::of(name).is_some()));
    }

    #[test]
    fn each_zone_of_the_table_has_its_offsets() {
        let zones = &table().zones;
        assert!(zones.len() > 500, "{} zones", zones.len());
        assert!(
            zones
                .iter()
                .all(|zone| zone.text.split(' ').all(|piece| piece.contains(':') || piece.parse::<i64>().is_ok()))
        );
        assert_eq!(zone("Asia/Calcutta").offset_at(0), zone("Asia/Kolkata").offset_at(0));
        assert_eq!(zone("Europe/Rome").offset_at(1_796_464_800_000), 3_600_000);
        assert_eq!(zone("Europe/Rome").offset_at(1_780_000_000_000), 7_200_000);
    }
}
