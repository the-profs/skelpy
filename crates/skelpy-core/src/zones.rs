//! The time zones a program may name, `every 1.day at "03:00" in "Europe/Rome"`: a name of the time-zone database,
//! read without regard to case, or an offset from UTC, `+01:00`, `-0530`, or `+01`. The names are those the calendar
//! of every system knows, written by `node scripts/zones.ts`, with the offsets of each from 1970 to 2100, which the
//! calendar reads, so a job at a time of day runs at the same instant on every system.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock};

const NAMES: &str = include_str!("../data/zones.txt");
const OFFSETS: &str = include_str!("../data/offsets.txt");

/// A day, in milliseconds.
const DAY: i64 = 86_400_000;

/// The changes of a zone's offset: the instant of each, in seconds since the epoch, and the offset in seconds before
/// the first and from each one on.
struct Changes {
    at: Vec<i64>,
    offset: Vec<i64>,
}

/// The table of offsets, by each zone's name in small letters; a zone whose changes are another's shares them.
static TABLE: LazyLock<HashMap<String, Arc<Changes>>> = LazyLock::new(|| {
    let mut found: HashMap<String, Arc<Changes>> = HashMap::new();
    let mut links: Vec<(&str, &str)> = Vec::new();
    for line in OFFSETS.lines().filter(|line| !line.is_empty()) {
        let mut parts = line.split(' ');
        let name = parts.next().unwrap_or_default();
        let Some(start) = parts.next() else {
            if let Some((name, same)) = line.split_once('=') {
                links.push((name, same));
            }
            continue;
        };
        let mut changes = Changes { at: Vec::new(), offset: vec![start.parse().unwrap_or(0)] };
        // The table starts at 1970, and each change is counted from the one before.
        let mut at = 0;
        for piece in parts {
            let Some((since, offset)) = piece.split_once(':') else { continue };
            at += i64::from_str_radix(since, 36).unwrap_or(0);
            changes.at.push(at);
            changes.offset.push(offset.parse().unwrap_or(0));
        }
        found.insert(name.to_ascii_lowercase(), Arc::new(changes));
    }
    for (name, same) in links {
        if let Some(changes) = found.get(&same.to_ascii_lowercase()).cloned() {
            found.insert(name.to_ascii_lowercase(), changes);
        }
    }
    found
});

/// An offset from UTC a program writes as its zone, in seconds; none for a name.
fn fixed_offset(zone: &str) -> Option<i64> {
    if !offset(zone) {
        return None;
    }
    let sign = if zone.starts_with('-') { -1 } else { 1 };
    let digits: String = zone[1..].chars().filter(char::is_ascii_digit).collect();
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = if digits.len() == 4 { digits[2..].parse().ok()? } else { 0 };
    Some(sign * (hours * 3600 + minutes * 60))
}

/// How far a zone's clock is ahead of UTC at an instant, in milliseconds, to the second.
#[must_use]
pub fn offset_at(instant: i64, zone: &str) -> i64 {
    if let Some(fixed) = fixed_offset(zone) {
        return fixed * 1000;
    }
    let Some(changes) = TABLE.get(&zone.to_ascii_lowercase()) else { return 0 };
    let seconds = instant.div_euclid(1000);
    // The last change at or before the instant.
    let at = changes.at.partition_point(|change| *change <= seconds);
    changes.offset[at] * 1000
}

// The wall time in the zone at an instant, to the second, written as if it were UTC.
fn wall(instant: i64, zone: &str) -> i64 {
    instant.div_euclid(1000) * 1000 + offset_at(instant, zone)
}

/// The instant at which the clocks of a zone show a wall time. A wall time that happens twice, when the clocks go
/// back, is its first. One that does not happen, when they go forward, is the instant the gap ends at: a job set for
/// 02:30 on the night the clocks go from 02:00 to 03:00 runs at 03:00, and is not skipped.
#[must_use]
pub fn instant_of(local: i64, zone: &str) -> i64 {
    let before = offset_at(local - DAY / 2, zone);
    let after = offset_at(local + DAY / 2, zone);
    if let Some(found) =
        [local - before, local - after].into_iter().filter(|instant| wall(*instant, zone) == local).min()
    {
        return found;
    }
    // The clocks changed between the two instants that would have shown it: the change is found by halves, to the
    // second, where the offset stops being the one before.
    let mut low = local - after;
    let mut high = local - before;
    while high - low > 1000 {
        let middle = low + (high - low).div_euclid(2000) * 1000;
        if offset_at(middle, zone) == before {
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
pub fn next_at(after: i64, minute: i64, days: i64, zone: &str) -> i64 {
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

/// Whether a program may name this time zone.
#[must_use]
pub fn known_zone(zone: &str) -> bool {
    offset(zone) || NAMES.lines().any(|name| name.eq_ignore_ascii_case(zone))
}

// `+HH`, `+HH:MM`, or `+HHMM`, or the same after `-`, with hours below 24 and minutes below 60.
fn offset(zone: &str) -> bool {
    let Some(rest) = zone.strip_prefix(['+', '-']).filter(|rest| rest.is_ascii()) else { return false };
    let digits = |s: &str| s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
    let (hours, minutes) = match rest.len() {
        2 => (rest, "00"),
        4 => (&rest[..2], &rest[2..]),
        5 if rest.as_bytes()[2] == b':' => (&rest[..2], &rest[3..]),
        _ => return false,
    };
    digits(hours) && digits(minutes) && hours < "24" && minutes < "60"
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

/// An instant as a command reads one, as JavaScript's `Date.parse` reads the same text: a day alone, `2026-12-05`, at
/// midnight UTC; a day and a time, `2026-12-05T10:00` or with seconds and their fraction, in the zone it says, `Z` or
/// `+01:00`, and without one in `local`, the zone of the machine. None for a text that is not one.
#[must_use]
pub fn read_instant(text: &str, local: &str) -> Option<i64> {
    let number = |part: &str| -> Option<i64> {
        (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit())).then(|| part.parse().ok()).flatten()
    };
    let (day, time) = text.split_once('T').map_or((text, None), |(day, time)| (day, Some(time)));
    let mut parts = day.split('-');
    let (year, month, date) = (number(parts.next()?)?, number(parts.next()?)?, number(parts.next()?)?);
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&date) {
        return None;
    }
    let midnight = days_of(year, month, date) * DAY;
    let Some(time) = time else { return Some(midnight) };
    let (clock, zone) = match time.find(['Z', '+', '-']) {
        Some(at) => (&time[..at], Some(&time[at..])),
        None => (time, None),
    };
    let mut fields = clock.split(':');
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
    if hours > 24 || minutes > 59 || seconds > 59 {
        return None;
    }
    let wall = midnight + ((hours * 60 + minutes) * 60 + seconds) * 1000 + millis;
    Some(match zone {
        Some("Z") => wall,
        Some(zone) => wall - fixed_offset(zone)? * 1000,
        None => instant_of(wall, local),
    })
}

/// An instant as JavaScript's `toISOString` writes it, in UTC to the millisecond: `2026-12-16T09:30:00.000Z`.
#[must_use]
pub fn iso_instant(instant: i64) -> String {
    let days = instant.div_euclid(86_400_000);
    let ms = instant.rem_euclid(86_400_000);
    let (y, m, d) = civil(days);
    let year = if (0..=9999).contains(&y) {
        format!("{y:04}")
    } else {
        format!("{}{:06}", if y < 0 { '-' } else { '+' }, y.abs())
    };
    format!(
        "{year}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

#[cfg(test)]
mod tests {
    use super::{NAMES, OFFSETS, civil, days_of, instant_of, known_zone, next_at, read_instant};

    #[test]
    fn an_instant_is_read_as_javascript_reads_it() {
        assert_eq!(read_instant("1970-01-02", "Europe/Rome"), Some(86_400_000));
        assert_eq!(read_instant("2026-12-05T10:00:00Z", "UTC"), Some(1_796_464_800_000));
        assert_eq!(read_instant("2026-12-05T11:00:00+01:00", "UTC"), Some(1_796_464_800_000));
        assert_eq!(read_instant("2026-12-05T11:00", "Europe/Rome"), Some(1_796_464_800_000));
        assert_eq!(read_instant("2026-12-05T10:00:00.25Z", "UTC"), Some(1_796_464_800_250));
        assert_eq!(read_instant("2026-13-05", "UTC"), None);
        for days in [-800_000, -1, 0, 1, 20_000, 800_000] {
            let (y, m, d) = civil(days);
            assert_eq!(days_of(y, m, d), days);
        }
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

    #[test]
    fn a_time_the_clocks_skip_runs_when_the_skip_ends() {
        assert_eq!(iso(instant_of(utc(2026, 3, 29, 2, 30), "Europe/Rome")), "2026-03-29T01:00:00Z");
        assert_eq!(iso(instant_of(utc(2026, 10, 4, 2, 15), "Australia/Lord_Howe")), "2026-10-03T15:30:00Z");
        assert_eq!(iso(instant_of(utc(2026, 10, 25, 2, 30), "Europe/Rome")), "2026-10-25T00:30:00Z");
        let year50 = utc(50, 6, 1, 0, 0);
        assert_eq!(next_at(year50, 180, 1, "UTC"), year50 + 3 * 3_600_000);
        assert_eq!(iso(next_at(utc(2026, 7, 1, 12, 0), 180, 1, "europe/rome")), "2026-07-02T01:00:00Z");
        assert_eq!(iso(next_at(utc(2026, 7, 1, 12, 0), 180, 1, "+05:30")), "2026-07-01T21:30:00Z");
    }

    #[test]
    fn a_zone_is_a_name_of_the_database_or_an_offset() {
        assert!(
            known_zone("Europe/Rome") && known_zone("europe/rome") && known_zone("UTC") && known_zone("US/Pacific")
        );
        assert!(["+01:00", "-05:30", "+0100", "+01", "-00:00", "+23:59"].into_iter().all(known_zone));
        assert!(
            !["+24:00", "+23:60", "+1", "+01:0", "+01:00:00", " +01:00", "+0é:00", "Z", "Mars/Olympus", "Factory"]
                .into_iter()
                .any(known_zone)
        );
    }

    #[test]
    fn the_offsets_are_of_the_zones_listed_and_a_zone_some_system_does_not_know_is_not_one() {
        let listed: Vec<&str> = NAMES.lines().collect();
        let table: Vec<&str> = OFFSETS.lines().map(|line| line.split([' ', '=']).next().unwrap_or_default()).collect();
        assert!(listed.len() > 500, "{} zones", listed.len());
        assert_eq!(table, listed);
        // The zones of POSIX rules that the time-zone database of 2024b made links, which the calendar of macOS no
        // longer has.
        assert!(!["CST6CDT", "EST5EDT", "MST7MDT", "PST8PDT"].into_iter().any(known_zone));
    }
}
