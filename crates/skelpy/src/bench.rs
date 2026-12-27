//! `skelpy bench`: measure the benches of a program, or of every program under a folder, one after another, and say what
//! a turn of the lines each measures costs with each of its values, and beside an earlier measure when one is given.

use crate::End;
use crate::args::Parsed;
use crate::programs::{Compiled, Part, Programs};
use crate::reader::Reader;
use skelpy_core::text::counted;
use skelpy_core::value::json::{Json, parse_json};
use skelpy_core::value::time::parse_duration;
use skelpy_runtime::world::{Cost, Tests};
use std::time::Duration;

/// How long a bench is measured with each of its values, unless it is said.
const TIME: Duration = Duration::from_secs(1);

/// Runs `skelpy bench`.
pub fn run(args: &Parsed) -> End {
    let time = args.value("--time").and_then(parse_duration).and_then(|ms| u64::try_from(ms).ok());
    let time = time.map_or(TIME, Duration::from_millis);
    let before = match args.value("--against").map(Before::read).transpose() {
        Ok(before) => before,
        Err(why) => return End::Failed(why),
    };
    let mut programs = Programs::new(Part::Benches, Reader::of(args), args.value("--only"));
    let mut found = Vec::new();
    let done = programs.each(args.program.as_deref().unwrap_or("."), |programs, of| {
        measure(programs, of, time, before.as_ref(), &mut found);
    });
    if programs.reader.is_json() {
        println!("{}", programs.json(Some(found)).line());
    } else if let Err(why) = done {
        return End::Failed(why);
    }
    End::Code(u8::from(!programs.is_ok()))
}

// The benches of a program, measured, said, and kept in what was found.
fn measure(programs: &mut Programs, of: &Compiled, time: Duration, before: Option<&Before>, found: &mut Vec<Json>) {
    let tests = Tests::of(&of.prog);
    // What a turn starts from, and the turns before the first round, take time beside it.
    let about = time.saturating_mul(u32::try_from(tests.measures()).unwrap_or(u32::MAX));
    if about.as_secs() >= 2 {
        programs.reader.say(&format!("{}: about {:.0} s", of.file, about.as_secs_f64()));
    } else {
        programs.reader.say(&of.file);
    }
    let before = before.map(|before| before.of_file(&of.file));
    let measured = tests.measure(time);
    for bench in measured.chunk_by(|a, b| a.bench == b.bench) {
        let name = &bench[0].bench;
        programs.reader.say(&format!("  {name}"));
        let mut rows = Vec::new();
        // The first of its values that it stopped with, as of a test.
        let mut stopped = None;
        for (at, measured) in bench.iter().enumerate() {
            let cost = match &measured.came_to {
                Ok(cost) => cost,
                Err(why) => {
                    stopped.get_or_insert(why);
                    continue;
                }
            };
            // A long value is written short, so two rows may say the same: the first is the first of them before too.
            let nth = bench[..at].iter().filter(|one| one.with == measured.with).count();
            let was = before.as_ref().map(|before| before.cost(name, &measured.with, nth));
            let with: Vec<String> = measured.with.iter().map(|(name, value)| format!("{name} = {value}")).collect();
            rows.push(row(with.join(", "), cost, was.as_ref().map(|was| changed(was.as_ref(), cost))));
            let mut one = vec![
                ("file".to_string(), Json::Text(of.file.clone())),
                ("bench".into(), Json::Text(name.clone())),
                ("with".into(), values(&measured.with)),
            ];
            one.extend(fields(cost));
            if let Some(was) = was.flatten() {
                let mut fields = fields(&was);
                fields.insert(0, ("now".into(), Json::Text(Change::between(&was, cost).word().into())));
                one.push(("before".into(), Json::Object(fields)));
            }
            found.push(Json::Object(one));
        }
        for line in lined_up(&rows) {
            programs.reader.say(&format!("    {line}"));
        }
        if let Some(stopped) = stopped {
            programs.failure(of, name, "", stopped, Vec::new());
        }
    }
}

// The values a bench was measured with, as JSON.
fn values(with: &[(String, String)]) -> Json {
    Json::Object(with.iter().map(|(name, value)| (name.clone(), Json::Text(value.clone()))).collect())
}

// A cost as the fields of JSON that `cost_of` reads again.
fn fields(cost: &Cost) -> Vec<(String, Json)> {
    let whole = |n: u64| Json::Int(i64::try_from(n).unwrap_or(i64::MAX));
    // To the tenth of a nanosecond, which is less than any clock tells.
    let time = |ns: f64| Json::Number((ns * 10.0).round() / 10.0);
    let (low, high) = cost.range;
    let times = [("median", time(cost.median)), ("low", time(low)), ("high", time(high))];
    vec![
        ("nanoseconds".into(), Json::Object(times.map(|(name, ns)| (name.to_string(), ns)).into())),
        ("steps".into(), whole(cost.steps)),
        ("logged".into(), whole(cost.logged as u64)),
        ("turns".into(), whole(cost.turns)),
    ]
}

/// What an earlier `skelpy bench --json` printed.
struct Before(Vec<Json>);

/// What it printed of the benches of one file.
struct BeforeOf<'b>(Vec<&'b Json>);

impl Before {
    fn read(file: &str) -> Result<Before, String> {
        let text = std::fs::read_to_string(file).map_err(|err| format!("cannot read {file}: {err}"))?;
        let json = parse_json(&text).map_err(|why| format!("{file} is {why}"))?;
        match field(&json, "benches") {
            Some(Json::List(benches)) => Ok(Before(benches.clone())),
            _ => Err(format!("{file} is not what skelpy bench --json printed: it names no benches")),
        }
    }

    // The benches of a file. It was named then as it was given, from the folder the command ran in, and is the same
    // file when one of the two paths ends with the other: `games/board.sky` measured from the folder above is
    // `board.sky` measured in its own. When two files of the earlier measure end so, none is known to be it.
    fn of_file(&self, file: &str) -> BeforeOf<'_> {
        let now = parts(file);
        let then = |one: &Json| match field(one, "file") {
            Some(Json::Text(file)) => parts(file),
            _ => Vec::new(),
        };
        let ends = |long: &[String], short: &[String]| !short.is_empty() && long.ends_with(short);
        let mut same: Vec<Vec<String>> = self.0.iter().map(then).filter(|then| *then == now).collect();
        if same.is_empty() {
            same = self.0.iter().map(then).filter(|then| ends(then, &now) || ends(&now, then)).collect();
            same.dedup();
            if same.iter().any(|one| *one != same[0]) {
                same.clear();
            }
        }
        BeforeOf(self.0.iter().filter(|one| same.first() == Some(&then(one))).collect())
    }
}

impl BeforeOf<'_> {
    // What a bench cost then with these values, the one of so many rows before it that are written the same; none when
    // it was not measured.
    fn cost(&self, bench: &str, with: &[(String, String)], nth: usize) -> Option<Cost> {
        let is = |one: &&&Json| {
            field(one, "bench") == Some(&Json::Text(bench.into())) && field(one, "with") == Some(&values(with))
        };
        cost_of(self.0.iter().filter(is).nth(nth)?)
    }
}

// The parts of a path, however it is written: `./games/../games/board.sky` is `games`, `board.sky`.
fn parts(path: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for part in path.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            _ => out.push(part.to_string()),
        }
    }
    out
}

fn field<'a>(json: &'a Json, name: &str) -> Option<&'a Json> {
    let Json::Object(fields) = json else { return None };
    fields.iter().find(|(one, _)| one == name).map(|(_, value)| value)
}

fn cost_of(json: &Json) -> Option<Cost> {
    let time = |name: &str| match field(field(json, "nanoseconds")?, name)? {
        #[allow(clippy::cast_precision_loss)]
        Json::Int(ns) => Some(*ns as f64),
        Json::Number(ns) => Some(*ns),
        _ => None,
    };
    let whole = |name: &str| match field(json, name)? {
        Json::Int(n) => u64::try_from(*n).ok(),
        _ => None,
    };
    let (median, range) = (time("median")?, (time("low")?, time("high")?));
    let logged = usize::try_from(whole("logged")?).ok()?;
    Some(Cost { median, range, steps: whole("steps")?, logged, turns: whole("turns")? })
}

/// The least that a time changes by to be said to: a twentieth. Two measures of the same lines on one machine come out
/// further apart than their own rounds do, as where the system put the program differs.
const LEAST: f64 = 1.05;

/// How the time of a bench changed: it did when no round of the one measure took as long as a round of the other, and
/// the two are a twentieth apart or more.
#[derive(PartialEq)]
enum Change {
    Slower,
    Faster,
    None,
}

impl Change {
    fn between(was: &Cost, now: &Cost) -> Change {
        if now.range.0 > was.range.1 && now.median >= was.median * LEAST {
            Change::Slower
        } else if now.range.1 < was.range.0 && was.median >= now.median * LEAST {
            Change::Faster
        } else {
            Change::None
        }
    }

    fn word(&self) -> &'static str {
        match self {
            Change::Slower => "slower",
            Change::Faster => "faster",
            Change::None => "as before",
        }
    }
}

// What a bench costs, in the parts of a line: its values, the time, how far it may be from that, the steps, what it
// logs, and how that changed, when an earlier measure is given.
fn row(with: String, now: &Cost, change: Option<String>) -> Vec<String> {
    let (unit, size) = unit_of(now.median);
    let (median, (low, high)) = (now.median / size, now.range);
    let digits = digits_of(median);
    let logged = |bytes: usize| if bytes == 0 { String::new() } else { format!("{} logged", counted(bytes, "byte")) };
    let mut row = vec![
        with,
        format!("{median:.digits$} {unit}"),
        format!("{:.digits$} to {:.digits$}", low / size, high / size),
        counted(usize::try_from(now.steps).unwrap_or(usize::MAX), "step"),
        logged(now.logged),
    ];
    row.extend(change);
    row
}

// How what a bench costs changed from what it was, if it was measured then.
fn changed(was: Option<&Cost>, now: &Cost) -> String {
    let Some(was) = was else { return "not measured before".into() };
    let (unit, size) = unit_of(was.median);
    let median = was.median / size;
    let then = format!("{median:.0$} {unit} before", digits_of(median));
    let change = Change::between(was, now);
    let mut said = vec![match change {
        Change::Slower => format!("{:.2} times as long, {then}", now.median / was.median),
        Change::Faster => format!("{:.2} times as fast, {then}", was.median / now.median),
        Change::None => "as before".into(),
    }];
    if was.steps != now.steps {
        said.push(format!("{} before", counted(usize::try_from(was.steps).unwrap_or(usize::MAX), "step")));
    } else if change != Change::None {
        // The program computes what it did: each step takes another time, or the machine does.
        said.push("the same steps".into());
    }
    if was.logged != now.logged {
        said.push(format!("{} logged before", counted(was.logged, "byte")));
    }
    said.join(", ")
}

// How many digits a number of a unit has after its point: three are said of it in all, and all of a thousand.
fn digits_of(size: f64) -> usize {
    if size < 10.0 { 2 } else { usize::from(size < 100.0) }
}

// The unit a time is said in, and how many nanoseconds it is.
fn unit_of(ns: f64) -> (&'static str, f64) {
    match ns {
        _ if ns < 1e3 => ("ns", 1.0),
        _ if ns < 1e6 => ("µs", 1e3),
        _ if ns < 1e9 => ("ms", 1e6),
        _ => ("s", 1e9),
    }
}

// Rows as lines, each part under those of the others: what is a number to the right, and what is said to the left.
fn lined_up(rows: &[Vec<String>]) -> Vec<String> {
    let width = |at: usize| rows.iter().map(|row| row[at].chars().count()).max().unwrap_or_default();
    let line = |row: &Vec<String>| {
        let parts = row.iter().enumerate().filter(|(at, _)| width(*at) > 0).map(|(at, part)| {
            let width = width(at);
            if (1..=4).contains(&at) { format!("{part:>width$}") } else { format!("{part:<width$}") }
        });
        parts.collect::<Vec<_>>().join("   ").trim_end().to_string()
    };
    rows.iter().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cost(median: f64, low: f64, high: f64, steps: u64) -> Cost {
        Cost { median, range: (low, high), steps, logged: 0, turns: 1 }
    }

    // A row as `--json` prints one.
    fn measured(file: &str, bench: &str, with: &str, median: f64) -> Json {
        let mut row = vec![
            ("file".to_string(), Json::Text(file.into())),
            ("bench".into(), Json::Text(bench.into())),
            ("with".into(), values(&[("cards".into(), with.into())])),
        ];
        row.extend(fields(&cost(median, median, median, 9)));
        Json::Object(row)
    }

    fn median_of(before: &BeforeOf, with: &str, nth: usize) -> Option<f64> {
        before.cost("sorted", &[("cards".into(), with.into())], nth).map(|cost| cost.median)
    }

    #[test]
    fn a_time_changed_when_the_rounds_are_apart_and_by_a_twentieth() {
        let was = cost(100.0, 99.0, 101.0, 9);
        // Every round took longer, and by less than the machine differs from one measure to the next.
        assert_eq!(changed(Some(&was), &cost(102.0, 101.5, 103.0, 9)), "as before");
        // The rounds of the two meet.
        assert_eq!(changed(Some(&was), &cost(140.0, 100.5, 150.0, 9)), "as before");
        assert_eq!(
            changed(Some(&was), &cost(140.0, 139.0, 141.0, 9)),
            "1.40 times as long, 100 ns before, the same steps"
        );
        assert_eq!(
            changed(Some(&was), &cost(50.0, 49.0, 51.0, 5)),
            "2.00 times as fast, 100 ns before, 9 steps before"
        );
        assert_eq!(changed(Some(&was), &cost(100.0, 99.0, 101.0, 12)), "as before, 9 steps before");
        assert_eq!(changed(None, &was), "not measured before");
    }

    #[test]
    fn a_file_is_known_by_the_end_of_its_path() {
        let before = Before(vec![
            measured("games/board.sky", "sorted", "5", 1.0),
            measured("./games/cards/deck.sky", "sorted", "5", 2.0),
            measured("tools\\deck.sky", "sorted", "5", 3.0),
        ]);
        let of = |file: &str| median_of(&before.of_file(file), "5", 0);
        assert_eq!(of("games/board.sky"), Some(1.0));
        // Measured in its own folder, from the one above, and written another way.
        assert_eq!(of("board.sky"), Some(1.0));
        assert_eq!(of("../all/games/board.sky"), Some(1.0));
        assert_eq!(of("games/./cards/../cards/deck.sky"), Some(2.0));
        assert_eq!(of("tools/deck.sky"), Some(3.0));
        // Two files of the measure end so, and another file of that name is none of them.
        assert_eq!(of("deck.sky"), None);
        assert_eq!(of("other/board.sky"), None);
        assert_eq!(of("card.sky"), None);
    }

    #[test]
    fn rows_that_are_written_the_same_are_told_by_their_order() {
        // Two lists that start alike are written short, and the same.
        let before = Before(vec![
            measured("board.sky", "sorted", "[1, 2, ...]", 1.0),
            measured("board.sky", "sorted", "[1, 2, ...]", 2.0),
            measured("board.sky", "sorted", "[9]", 3.0),
        ]);
        let before = before.of_file("board.sky");
        let found = [("[1, 2, ...]", 0), ("[1, 2, ...]", 1), ("[9]", 0), ("[1, 2, ...]", 2), ("[9]", 1)];
        let found: Vec<Option<f64>> = found.iter().map(|(with, nth)| median_of(&before, with, *nth)).collect();
        assert_eq!(found, [Some(1.0), Some(2.0), Some(3.0), None, None]);
    }
}
