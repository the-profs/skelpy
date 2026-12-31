//! What a case expects of a text: the text itself, with placeholders where a value differs from run to run.
//!
//! `{{id}}` is an `Id`, 32 hex digits; `{{token}}` a token a server makes, 20 letters, digits, `-`, or `_` at least;
//! `{{int}}` a whole number; `{{time}}` an instant as ISO 8601 says it; `{{short}}` the short form of an `Id`,
//! `7KQH-3MZP`; `{{code}}` a code that links a device or the operator, `1KRP0-GWNT6`; `{{port}}` a port; `{{commit}}`
//! the commit a command was built at, 12 hex digits, or `source` for one built from a checkout; `{{stamp}}` the hash
//! of a file's bytes as the address of the file holds it, 12 hex digits; `{{text}}`
//! the rest of a line, at least one character; `{{any}}` anything, across lines too; `{{dir}}` the folder the case
//! runs in; and `{{open}}` the two braces `{{` themselves, so a text that holds them is written. A placeholder may be
//! named, `{{id:order}}`, and every place that names it must then hold the same value.

use regex::Regex;
use std::collections::BTreeMap;
use std::fmt::Write;

/// The folder a case runs in, as it is written in what a command printed, so `{{dir}}` matches it.
const DIR: &str = "\u{0}dir\u{0}";

/// A text a case expects, ready to match.
pub struct Pattern {
    regex: Regex,
    // The capture group of each named placeholder, and its name.
    binds: Vec<(String, String)>,
}

/// The first text a placeholder of `kind` matches in `text`, as a step keeps it for the steps after it.
pub fn first_of(kind: &str, text: &str) -> Option<String> {
    let piece = kind_regex(kind)?;
    Regex::new(piece).ok()?.find(text).map(|found| found.as_str().to_string())
}

fn kind_regex(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "any" => r"(?s:.*?)",
        "id" => r"[0-9a-f]{32}",
        "hash" => r"[0-9a-f]{16}",
        "int" => r"-?[0-9]+",
        "time" => r"[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]+)?Z",
        "short" => r"[0-9A-Z]{4}-[0-9A-Z]{4}",
        "code" => r"[0-9A-Z]{5}-[0-9A-Z]{5}",
        "port" => r"[0-9]{1,5}",
        "commit" => r"(?:source|[0-9a-f]{12})",
        "stamp" => r"[0-9a-f]{12}",
        "text" => r"[^\n]+?",
        "token" => r"[A-Za-z0-9_-]{20,}",
        _ => return None,
    })
}

impl Pattern {
    /// The pattern of an expected text, or what is wrong with a placeholder in it.
    pub fn new(expected: &str) -> Result<Pattern, String> {
        let mut source = String::from("^");
        let mut binds = Vec::new();
        let mut rest = expected;
        while let Some(start) = rest.find("{{") {
            source.push_str(&regex::escape(&rest[..start]));
            let after = &rest[start + 2..];
            let end = after.find("}}").ok_or_else(|| format!("`{{{{` without `}}}}` in {expected:?}"))?;
            let inner = &after[..end];
            let (kind, name) = inner.split_once(':').map_or((inner, None), |(kind, name)| (kind, Some(name)));
            if kind == "dir" {
                source.push_str(&regex::escape(DIR));
            } else if kind == "open" {
                source.push_str(&regex::escape("{{"));
            } else {
                let piece = kind_regex(kind).ok_or_else(|| format!("no placeholder {{{{{inner}}}}}"))?;
                match name {
                    Some(name) => {
                        let group = format!("b{}", binds.len());
                        let _ = write!(source, "(?P<{group}>{piece})");
                        binds.push((group, name.to_string()));
                    }
                    None => source.push_str(piece),
                }
            }
            rest = &after[end + 2..];
        }
        source.push_str(&regex::escape(rest));
        source.push('$');
        let regex = Regex::new(&source).map_err(|err| err.to_string())?;
        Ok(Pattern { regex, binds })
    }

    /// Whether the text holds what the pattern says, with each name bound to one value.
    pub fn matches(&self, got: &str) -> bool {
        self.matches_with(got, &mut BTreeMap::new())
    }

    /// As `matches`, with the values that names were bound to before, as by the other texts of one JSON: a name holds
    /// the value it had, and one bound here is added when the whole text matches.
    pub fn matches_with(&self, got: &str, bound: &mut BTreeMap<String, String>) -> bool {
        let Some(found) = self.regex.captures(got) else { return false };
        let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
        let holds = self.binds.iter().all(|(group, name)| {
            let value = found.name(group).map_or("", |m| m.as_str());
            bound.get(name).is_none_or(|had| had == value) && *seen.entry(name.as_str()).or_insert(value) == value
        });
        if holds {
            for (name, value) in seen {
                bound.insert(name.to_string(), value.to_string());
            }
        }
        holds
    }
}

/// Where a case runs, as what a command says names it.
#[derive(Debug, Default)]
pub struct Place {
    /// The names the system gives the folder of the case: as made, and as the system resolves it, `/private/var` on
    /// macOS for `/var`.
    pub dirs: Vec<String>,
    /// What the folders in it hold, each as the system writes the way to it from the folder of the case, where it does
    /// not write it with `/`: `app.sky.log\before` on Windows.
    pub inside: Vec<String>,
}

/// A text as a case compares it: its lines end in `\n` on every system, the folder the case runs in is `{{dir}}`,
/// under each of its names, and a path under it, or from it to what is in it, is written with `/`, as on Windows it is
/// written with `\`.
pub fn normalize(text: &str, place: &Place) -> String {
    let mut text = text.replace("\r\n", "\n");
    for way in &place.inside {
        let written = way.replace('\\', "/");
        // As the system writes it all, and as it goes on from what a command was given, which a case writes with `/`.
        for given in 0..way.matches('\\').count() {
            let way = way.replacen('\\', "/", given);
            text = text.replace(&way, &written).replace(&way.replace('\\', "\\\\"), &written);
        }
    }
    // The longest first, so `/private/var/x` is not seen as `/private` and `/var/x`.
    let mut names: Vec<String> =
        // As JSON writes it, too, where each `\\` of a Windows path is two.
        place.dirs.iter().flat_map(|dir| [dir.clone(), dir.replace('\\', "/"), dir.replace('\\', "\\\\")]).filter(|dir| !dir.is_empty()).collect();
    names.sort_by_key(|name| std::cmp::Reverse(name.len()));
    for name in &names {
        text = text.replace(name, DIR);
    }
    // What follows the folder up to the end of its path: its separators as `/`.
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(at) = rest.find(DIR) {
        out.push_str(&rest[..at + DIR.len()]);
        rest = &rest[at + DIR.len()..];
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`' | ')' | ',' | ':' | ';'))
            .unwrap_or(rest.len());
        out.push_str(&rest[..end].replace('\\', "/"));
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// Where an expected text and the text a command gave part: the first line that differs, said for a person.
pub fn first_difference(expected: &str, got: &str) -> String {
    let wanted: Vec<&str> = expected.split('\n').collect();
    let given: Vec<&str> = got.split('\n').collect();
    for (at, line) in wanted.iter().enumerate() {
        let Some(other) = given.get(at) else {
            return format!("line {}: expected {}, got the end", at + 1, shown(line));
        };
        // A line that holds `{{any}}` may stand for many lines: what follows it is not compared line by line.
        if line.contains("{{any") {
            return format!("from line {}: expected {}, got {}", at + 1, shown(line), shown(other));
        }
        let same = Pattern::new(line).is_ok_and(|pattern| pattern.matches(other));
        if !same {
            return format!("line {}: expected {}, got {}", at + 1, shown(line), shown(other));
        }
    }
    match given.get(wanted.len()) {
        Some(more) => format!("line {}: expected the end, got {}", wanted.len() + 1, shown(more)),
        None => "the text differs".to_string(),
    }
}

/// What a command gave, as a case that expected `expected` is written again to expect it: the folder of the case is
/// `{{dir}}`, two braces are `{{open}}`, and a line that one with placeholders still matches stays that one.
pub fn written(expected: &str, given: &str) -> String {
    let literal = |text: &str| text.replace("{{", "{{open}}").replace(DIR, "{{dir}}");
    let held: Vec<(&str, Pattern)> = expected
        .split('\n')
        .filter(|line| line.contains("{{") && !line.contains("{{any"))
        .filter_map(|line| Some((line, Pattern::new(line).ok()?)))
        .collect();
    let lines = given.split('\n').map(|line| {
        held.iter()
            .find(|(_, pattern)| pattern.matches(line))
            .map_or_else(|| literal(line), |(old, _)| (*old).to_string())
    });
    let kept = lines.collect::<Vec<_>>().join("\n");
    // Two lines may name one placeholder, and no longer hold the same there.
    if Pattern::new(&kept).is_ok_and(|pattern| pattern.matches(given)) { kept } else { literal(given) }
}

fn shown(line: &str) -> String {
    format!("`{}`", line.replace(DIR, "{{dir}}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(dirs: &[&str]) -> Place {
        Place { dirs: dirs.iter().map(ToString::to_string).collect(), inside: Vec::new() }
    }

    #[test]
    fn a_text_written_again_keeps_the_placeholders_that_still_match() {
        let old = "skelpy 0.6.0 ({{commit}})\n#1 {{time}} add\n{{id:a}} is {{id:a}}\n";
        let same = "0123456789abcdef0123456789abcdef";
        let given =
            format!("skelpy 0.6.0 (source)\n\n#1 2026-12-25T10:00:00Z add\n{same} is {same}\n{DIR}/app: {{{{ n }}}}\n");
        assert_eq!(
            written(old, &given),
            "skelpy 0.6.0 ({{commit}})\n\n#1 {{time}} add\n{{id:a}} is {{id:a}}\n{{dir}}/app: {{open}} n }}\n"
        );
        assert!(Pattern::new(&written(old, &given)).unwrap().matches(&given));
        assert_eq!(written("{{int:n}}\nand {{int:n}}", "1\nand 2"), "1\nand 2");
    }

    #[test]
    fn a_text_without_placeholders_is_itself() {
        let pattern = Pattern::new("ok (1 effect)\n").unwrap();
        assert!(pattern.matches("ok (1 effect)\n"));
        assert!(!pattern.matches("ok (1 effect)"));
        assert!(!pattern.matches("ok (2 effects)\n"));
    }

    #[test]
    fn placeholders_match_their_kind() {
        let pattern = Pattern::new("{{id}} at {{time}} on {{port}}, {{short}}, {{int}}").unwrap();
        assert!(
            pattern.matches("0123456789abcdef0123456789abcdef at 2026-12-15T01:02:03.456Z on 4173, 7KQH-3MZP, -12")
        );
        assert!(!pattern.matches("0123 at 2026-12-15T01:02:03Z on 4173, 7KQH-3MZP, 1"));
    }

    #[test]
    fn a_named_placeholder_is_one_value_everywhere() {
        let pattern = Pattern::new("{{id:a}} then {{id:a}}").unwrap();
        let one = "0123456789abcdef0123456789abcdef";
        let two = "ffffffffffffffffffffffffffffffff";
        assert!(pattern.matches(&format!("{one} then {one}")));
        assert!(!pattern.matches(&format!("{one} then {two}")));
    }

    #[test]
    fn any_spans_lines_and_dir_is_the_case_folder() {
        let pattern = Pattern::new("first\n{{any}}\nlast {{dir}}/app.sky").unwrap();
        let got = normalize("first\r\na\r\nb\r\nlast C:\\tmp\\case\\app.sky", &at(&["C:\\tmp\\case"]));
        assert!(pattern.matches(&got));
    }

    #[test]
    fn dir_is_the_case_folder_as_json_writes_it() {
        assert_eq!(
            normalize(r#"{"text":"C:\\t\\case is the folder"}"#, &at(&[r"C:\t\case"])),
            format!("{{\"text\":\"{DIR} is the folder\"}}")
        );
    }

    #[test]
    fn dir_is_the_case_folder_under_each_of_its_names() {
        let place = at(&["/var/t/case", "/private/var/t/case"]);
        assert_eq!(normalize("/private/var/t/case/a and /var/t/case/b", &place), format!("{DIR}/a and {DIR}/b"));
    }

    #[test]
    fn a_path_from_the_case_folder_is_written_with_slashes() {
        let place = Place { dirs: Vec::new(), inside: vec![r"app.sky.log\before".to_string()] };
        assert_eq!(normalize(r"kept in app.sky.log\before, which", &place), "kept in app.sky.log/before, which");
        assert_eq!(normalize(r#"{"log":"app.sky.log\\before\n"}"#, &place), r#"{"log":"app.sky.log/before\n"}"#);
        // `two/app.sky` is what the case gave, and the command went on from it.
        let place = Place { dirs: Vec::new(), inside: vec![r"two\app.sky.log\before".to_string()] };
        assert_eq!(
            normalize(r"kept in two/app.sky.log\before, which", &place),
            "kept in two/app.sky.log/before, which"
        );
        assert_eq!(
            normalize(r"kept in two\app.sky.log\before, which", &place),
            "kept in two/app.sky.log/before, which"
        );
    }

    #[test]
    fn open_is_two_braces() {
        assert!(Pattern::new("<p>{{open}} name }}</p>").unwrap().matches("<p>{{ name }}</p>"));
    }

    #[test]
    fn a_placeholder_that_is_not_one_is_said() {
        assert!(Pattern::new("{{nope}}").is_err());
        assert!(Pattern::new("{{id").is_err());
    }

    #[test]
    fn the_first_difference_is_the_line_that_differs() {
        assert_eq!(first_difference("a\nb\nc", "a\nx\nc"), "line 2: expected `b`, got `x`");
        assert_eq!(first_difference("a\nb", "a"), "line 2: expected `b`, got the end");
        assert_eq!(first_difference("a", "a\nb"), "line 2: expected the end, got `b`");
    }
}
