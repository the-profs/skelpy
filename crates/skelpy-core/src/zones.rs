//! The time zones a program may name, `every 1.day at "03:00" in "Europe/Rome"`: a name of the time-zone database,
//! read without regard to case, or an offset from UTC, `+01:00`, `-0530`, or `+01`. The names are those the calendar
//! of the TypeScript build knows, written by `bun scripts/zones.ts`.

const NAMES: &str = include_str!("../data/zones.txt");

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

#[cfg(test)]
mod tests {
    use super::known_zone;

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
}
