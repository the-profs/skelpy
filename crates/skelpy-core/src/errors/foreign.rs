//! What other languages write, and what Skelpy writes for it. A person comes from one of them, and a model has read them
//! all, so a word or a sign of theirs is said with ours beside it, instead of as a thing never heard of.

use super::suggest::Slip;
use super::{Replace, Span};

// What says a record with a field changed, for the ways of others to say it.
const CHANGED: &str = "a record with a field changed is Order { ..order, total: 3 }";

/// A word of another language and ours for it, as a slip the compiler is sure of: what to try, and the edit.
#[must_use]
pub fn written(span: &Span, word: &str, ours: &str) -> Slip {
    let edit = Replace::Text { span: span.clone(), old: word.into(), text: ours.into(), short: None };
    Slip { help: Some(format!("it is written {ours}")), replace: vec![edit] }
}

/// The kind of Skelpy that another language names so; none of a name that is of no kind.
#[must_use]
pub fn kind(name: &str) -> Option<&'static str> {
    Some(match name {
        "Array" | "Vec" | "Vector" | "Sequence" | "Seq" | "Slice" | "list" | "array" => "List",
        "String" | "string" | "str" | "Str" | "text" => "Text",
        "Boolean" | "boolean" | "bool" => "Bool",
        "Integer" | "integer" | "int" | "Number" | "number" | "Long" | "long" | "i64" => "Int",
        "Double" | "double" | "float" | "f64" => "Float",
        "BigDecimal" | "decimal" => "Decimal",
        "Dict" | "Dictionary" | "HashMap" | "BTreeMap" | "map" | "dict" => "Map",
        "HashSet" | "BTreeSet" | "set" => "Set",
        "Optional" | "Maybe" | "Nullable" | "option" => "Option",
        "Either" | "result" => "Result",
        "DateTime" | "Datetime" | "Timestamp" | "Instant" => "Time",
        "LocalDate" | "DateOnly" | "PlainDate" | "date" => "Date",
        "LocalTime" | "TimeOnly" | "PlainTime" | "Clock" => "TimeOfDay",
        "ZonedDateTime" | "OffsetDateTime" => "Zoned",
        "ZoneId" | "TimeZone" | "Timezone" | "ZoneInfo" => "Zone",
        "UUID" | "Uuid" | "uuid" => "Id",
        "Blob" | "Buffer" | "bytes" => "Bytes",
        "JSON" | "json" | "JsonValue" | "JsonNode" | "Any" | "any" => "Json",
        _ => return None,
    })
}

/// The value of Skelpy that another language names so.
#[must_use]
pub fn value(name: &str) -> Option<&'static str> {
    Some(match name {
        "null" | "nil" | "undefined" | "None" | "Nothing" | "NULL" => "none",
        "True" | "TRUE" => "true",
        "False" | "FALSE" => "false",
        "JSON" | "json" => "Json",
        _ => return None,
    })
}

/// What a program writes for a method that an `Option` or a `Result` has in another language.
#[must_use]
pub fn of_option(name: &str) -> Option<&'static str> {
    Some(match name {
        "unwrap" | "unwrap_or" | "unwrap_or_default" | "unwrap_or_else" | "or" | "or_else" | "orElse" | "getOrElse"
        | "getOrDefault" | "get_or" | "get" | "expect" | "value" => {
            "x.default(0) is what it holds, or 0 when it holds nothing"
        }
        "is_some" | "isSome" | "isPresent" | "isDefined" | "is_none" | "isNone" | "is_empty" | "isEmpty" => {
            "x is some says that it holds something, and x is none that it does not"
        }
        "is_ok" | "isOk" | "is_err" | "isErr" => "x is ok says that it went well, and x is err that it did not",
        _ => return None,
    })
}

/// What a program writes for a method, or a call, that another language has: the method of ours when it is one of the
/// same name's sense, and the form that does it otherwise.
#[must_use]
pub fn method(name: &str) -> Option<&'static str> {
    Some(match name {
        "len" | "size" | "count" => "xs.length() says how many there are, and xs.count(|x| x > 1) how many hold",
        "map" => "xs.map(|x| x + 1)",
        "filter" => "xs.filter(|x| x > 1)",
        "find" => "xs.find(|x| x > 1) is an Option of the first it finds",
        "reduce" | "fold" => "xs.fold(0, |total, x| total + x)",
        "sum" => "xs.sum(), or xs.sum(|x| x + 1)",
        "mean" | "average" | "avg" => "xs.mean() is an Option of it, as a list may be empty",
        "min" | "minimum" | "least" => "min(a, b) is the least of two, and xs.min() that of a list, an Option",
        "max" | "maximum" | "greatest" => "max(a, b) is the most of two, and xs.max() that of a list, an Option",
        "minBy" | "maxBy" => {
            "xs.min_by(|x| x.size) is the one of the least size, an Option, and xs.max_by the other end"
        }
        "sorted" | "sortBy" | "sort_by_key" | "sortedBy" | "sortWith" | "orderBy" | "order_by" => {
            "xs.sort(), or xs.sort_by(|x| x.size)"
        }
        "reversed" | "rev" => "xs.reverse()",
        "distinct" | "uniq" | "dedup" | "distinctBy" | "uniqBy" => "xs.unique(), or xs.unique_by(|x| x.name)",
        "groupBy" | "group" | "groupingBy" | "countBy" | "count_by" => {
            "xs.group_by(|x| x.kind) is a Map of the values of each kind"
        }
        "flatMap" | "flatten" | "flat" | "concatMap" | "concat_map" => {
            "xs.flat_map(|x| x) is one list of those it holds"
        }
        "filterMap" | "compactMap" | "compact" | "mapNotNull" => {
            "xs.filter_map(|x| x) is what the Options that it holds have"
        }
        "indexOf" | "index" | "position" | "findIndex" => {
            "xs.index_of(x) is an Option of where it is first, and xs.find_index(|x| x > 1) of the first it finds"
        }
        "drop" | "tail" => "xs.skip(1) is without the first",
        "limit" | "head" => "xs.take(2) is the first two",
        "takeWhile" | "dropWhile" | "drop_while" | "skipWhile" => {
            "xs.take_while(|x| x > 1) ends before the first that does not hold, and xs.skip_while(|x| x > 1) starts there"
        }
        "chunk" | "chunked" | "batch" | "windowed" | "window" | "pairwise" => {
            "xs.chunks(2) is every two of them, and xs.windows(2) each with the next"
        }
        "withIndex" | "with_index" | "each_with_index" | "mapIndexed" | "enumerated" | "indexed" => {
            "xs.enumerate() is each with its place, (0, x)"
        }
        "mod" | "rem" | "rem_euclid" | "floorMod" => {
            "a.modulo(b), which is not less than 0 when b is more; a % b has the sign of a"
        }
        "joined" | "implode" | "joinToString" | "mkString" => "xs.join(\", \")",
        "insert" => "xs.slice(0, at) + [x] + xs.skip(at)",
        "remove" | "delete" | "removeAt" | "remove_at" | "pop" => {
            "xs.filter(|x| x != 1) is without some, and xs.slice(0, at) + xs.skip(at + 1) without the one at a place"
        }
        "is_empty" | "isEmpty" | "empty" => "xs.length() == 0",
        "any" | "some" | "exists" | "every" | "all" => {
            "xs.any(|x| x > 1) says whether one does, and xs.all(|x| x > 1) whether each does"
        }
        "forEach" | "for_each" | "each" => "for x in xs { ... } is a line of a pure, and of an effect with a limit",
        "with" | "copy" | "copyWith" => CHANGED,
        "push" | "append" | "add" | "concat" => "xs + [x], or rows <- append(rows, row)",
        "get" => "xs[at] is an Option of what is there",
        "to_string" | "toString" | "str" | "format" => "a text shows a value in a hole: \"{x}\"",
        "to_upper" | "toUpperCase" | "to_uppercase" => "text.upper()",
        "to_lower" | "toLowerCase" | "to_lowercase" => "text.lower()",
        "json" | "to_json" | "toJson" | "toJSON" | "stringify" | "from_json" | "fromJson" | "of_json" => {
            "Json.write(x) is the JSON of a value, and Json.read[Order](text) the Order that a text of JSON says"
        }
        "md5" | "sha1" | "sha" | "hash" | "digest" | "checksum" => {
            "text.bytes().sha256() is a hash; two contents are made with the same MD5 or SHA-1, so neither is here"
        }
        "hmac" => "body.bytes().hmac_sha256(key) is the code of a message under a key",
        "strip" => "text.trim()",
        "trimStart" | "trim_start" | "lstrip" | "trimLeft" => "text.replace(r\"^\\s+\", \"\")",
        "trimEnd" | "trim_end" | "rstrip" | "trimRight" => "text.replace(r\"\\s+$\", \"\")",
        "replaceAll" | "replace_all" | "gsub" | "sub" => {
            "text.replace(\"a\", \"b\") puts one in place of each other, and text.replace_by(r\"\\d+\", |n| \"<{n}>\") what a function gives"
        }
        "substring" | "substr" | "subSequence" => "text.slice(1, 4) is from the place 1, counted from 0, up to 4",
        "charAt" | "char_at" | "charCodeAt" | "codePointAt" | "ord" => {
            "text.slice(at, at + 1) is the character at a place, text.chars() a list of them, and text.codes() of their numbers"
        }
        "chr" | "fromCharCode" | "fromCodePoint" | "from_u32" => "Text.of_codes([233]) is an Option of \"é\"",
        "rjust" | "zfill" | "padLeft" => "text.pad_start(5, \"0\")",
        "ljust" | "padRight" => "text.pad_end(5)",
        "splitlines" | "split_lines" => "text.lines()",
        "splitn" | "split_n" => "text.split_once(\"=\") is an Option of what is before the first and after it",
        "search" | "exec" | "matchAll" | "match_all" | "finditer" | "scan" | "is_match" => {
            "text.matches(r\"\\d+\") asks whether all of it is one, text.find(r\"\\d+\") gives an Option of the first, and text.find_all(r\"\\d+\") each"
        }
        "isdigit" | "isDigit" | "isnumeric" => "text.matches(r\"\\d+\")",
        "isalpha" | "isLetter" | "is_alphabetic" => "text.matches(r\"\\p{L}+\")",
        "startsWith" => "text.starts_with(\"a\")",
        "endsWith" => "text.ends_with(\"a\")",
        "includes" => "text.contains(\"a\"), and xs.has(x) of a list",
        "plus_days" | "add_days" | "addDays" => "a Date moves by a number of days, day + 1",
        _ => return None,
    })
}

/// What a program writes where another language writes these signs or this word: the one before, and the one where the
/// reading stopped, with the one after it. None when they are of no other language.
#[must_use]
pub fn sign(before: &str, here: &str, after: &str) -> Option<&'static str> {
    Some(match (before, here, after) {
        ("&", "&", _) => "both is written `and`: a and b",
        ("|", "|", _) => "either is written `or`: a or b",
        (_, "!", _) => "the opposite is written `not`: not a",
        ("+" | "-" | "*" | "/" | "%", "=", _) | ("+", "+", _) => {
            "a shared value is written again whole, n <- n + 1, and a var, as a value of the screen, n = n + 1"
        }
        ("?", "?", _) => "what may be missing has a value to take its place: a.default(0)",
        (_, "?", _) => "one of two values is an if: if a { 1 } else { 2 }",
        (_, "=", ">") | (_, "->", _) => "a function names what it takes between bars, |x| x + 1",
        ("(" | "," | "=", "/", _) => "a pattern is written r\"\\d+\"",
        (_, "#", _) => "a comment starts with //",
        (_, ";", _) => "a line ends where it ends, with nothing to close it",
        (_, "'" | "`", _) => {
            "a text is between double quotes, \"tea\", or, with quotes in it or of several lines, between \"\"\""
        }
        (_, "fn" | "func" | "function" | "def" | "fun", _) => {
            "pure f(a: Int) -> Int { a + 1 } gives a value, and effect f(a: Int) { ... } changes the state"
        }
        (_, "struct" | "class" | "type", _) => "record Order { id: Id, total: Int }",
        (_, "trait" | "protocol", _) => "interface Priced { pure price(self) -> Money[eur] }",
        ("loop", _, _) | (_, "loop", _) => {
            "while left > 0 { ... } goes on as long as it holds, and for row in rows { ... } over a list"
        }
        (_, word, _) if else_if(word) => "if a { 1 } else if b { 2 } else { 3 }",
        ("switch", _, _) | (_, "switch" | "case", _) => "match state { Open -> 1, Closed -> 2 }",
        ("const" | "mut", _, _) | (_, "const" | "mut", _) => {
            "let total = 1 names a value, var total = 1 one that the lines of a pure change, and shared total = 1 one of the state"
        }
        (_, "throw" | "raise" | "try" | "catch", _) => {
            "reject \"why\" ends an effect, and changes nothing, and a pure gives a Result, ok(value) or err(why)"
        }
        (_, "with", "{") => CHANGED,
        (_, "async" | "await", _) => "a call waits by itself, and says nothing of it",
        (number, digits, _) if digits.starts_with('_') && number.ends_with(|c: char| c.is_ascii_digit()) => {
            "each _ of a number is between two digits, 1_000"
        }
        _ => return None,
    })
}

/// Whether another language goes on from an `if` with this word, where ours is `else if`.
#[must_use]
pub fn else_if(word: &str) -> bool {
    matches!(word, "elif" | "elsif" | "elseif")
}

/// Whether another language starts a function where it is used with this word, `fn(x) { x + 1 }`.
#[must_use]
pub fn function(word: &str) -> bool {
    matches!(word, "fn" | "func" | "function" | "def" | "fun" | "lambda")
}

#[cfg(test)]
mod tests {
    use crate::check::compile::compile;
    use crate::syntax::parser::parse;

    // What a mistake of a program says to do.
    fn help(program: &str) -> String {
        let err = match parse(program, None) {
            Ok(items) => compile(items).expect_err("a mistake"),
            Err(err) => err,
        };
        let first = err.all.into_iter().next().map_or(err.help, |first| first.help);
        first.unwrap_or_default()
    }

    #[test]
    fn what_another_language_writes_is_said_with_what_is_written_here() {
        for (program, says) in [
            ("pure f(a: Bool, b: Bool) -> Bool { a && b }", "a and b"),
            ("pure f(a: Bool, b: Bool) -> Bool { a || b }", "a or b"),
            ("pure f(a: Bool) -> Bool { !a }", "not a"),
            ("shared n = 0\neffect f() {\n  allow anyone\n  n += 1\n}", "n <- n + 1"),
            ("pure f(a: Bool) -> Int { a ? 1 : 2 }", "if a { 1 } else { 2 }"),
            ("pure f(a: Option[Int]) -> Int { a ?? 1 }", "a.default(0)"),
            ("enum S { A, B }\npure f(a: S) -> Int { switch a { A -> 1 } }", "match state {"),
            ("pure f(xs: List[Int]) -> List[Int] { xs.map(x -> x + 1) }", "|x| x + 1"),
            ("pure f(xs: List[Int]) -> List[Int] { map(xs, |x| x + 1) }", "xs.map(|x| x + 1)"),
            ("pure f(xs: List[Int]) -> List[Int] { xs.map { x in x + 1 } }", "|x| x + 1"),
            ("pure f(xs: List[Int]) -> List[Int] { map(xs) { x -> x + 1 } }", "|x| x + 1"),
            ("pure f(xs: List[Int]) -> Int { sum(xs) }", "xs.sum()"),
            ("pure f(xs: List[Int]) -> Option[Int] { first(xs + xs) }", "(xs + xs).first()"),
            ("pure f(xs: List[Int]) -> Int { count(xs) }", "xs.length()"),
            ("pure f(xs: List[Int]) -> Option[Int] { xs.first(|x| x > 1) }", "xs.find(|x| x > 1)"),
            ("pure f(xs: List[Int]) -> Option[Int] { xs.last(|x| x > 1) }", "xs.filter(|x| x > 1).last()"),
            ("pure f(xs: List[Int]) -> Int { xs.length(|x| x > 1) }", "xs.count(|x| x > 1)"),
            ("# a\nshared a = 1", "//"),
            ("shared a = 'tea'", "double quotes"),
            ("fn f(a: Int) -> Int { a }", "pure f"),
            ("effect f() -> Int {\n  allow anyone\n  return 1\n}", "the last line"),
            ("effect f() {\n  allow anyone\n  while true { }\n}", "limit 20"),
            ("effect f() {\n  allow anyone\n  var n = 1\n}", "let names a value"),
            ("pure f() -> Int { mut n = 1 n }", "var total = 1"),
            ("pure f(xs: List[Int]) -> List[Int] { filter(xs, |x| x > 1) }", "xs.filter(|x| x > 1)"),
            ("pure f(xs: List[Int]) -> List[Int] { xs.filter(x => x > 1) }", "|x| x + 1"),
            ("pure f(a: Int) -> Int { if a > 1 { 1 } elif a > 2 { 2 } else { 3 } }", "else if"),
            ("pure f() -> Int { 1_ }", "1_000"),
            ("record R { a: Int, b: Int }\npure f(r: R) -> R { r with { a: 1 } }", "Order { ..order, total: 3 }"),
            ("record R { a: Int, b: Int }\npure f(r: R) -> R { r.copy(a = 1) }", "Order { ..order, total: 3 }"),
            ("shared a: Array[Int] = []", "List"),
            ("shared a: String = \"\"", "Text"),
            ("pure f(a: Int) -> Option[Int] { if a > 1 { null } else { some(a) } }", "none"),
            ("pure f(xs: List[Int]) -> Int { xs.len() }", "xs.length()"),
            ("record P { x: Int, y: Int }\npure f(p: P) -> P { p.copy(x: 3) }", "Order { ..order, total: 3 }"),
            ("record P { x: Int, y: Int }\npure f(p: P) -> P { p.with(\"x\", 3) }", "Order { ..order, total: 3 }"),
            ("record P { x: Int, y: Int }\npure f(p: P) -> P { { ...p, x: 3 } }", "Order { ..order, total: 3 }"),
            ("record P { x: Int, y: Int }\npure f() -> P { let p = { x: 3, y: 4 }\n p }", "Order { id: id"),
            (
                "record P { x: Int, y: Int }\npure f(p: P) -> P { var q = p\n q.x = 3\n q }",
                "q = Order { ..q, x: value }",
            ),
            ("pure f(a: Int, b: Int) -> Int { a.min(b) }", "min(a, b)"),
            ("struct Order { total: Int }", "record Order"),
            ("trait Priced { }", "interface Priced"),
            ("pure f(a: Option[Int]) -> Int { a.unwrap() }", "x.default(0)"),
            ("pure f(a: Int) -> Text { \"n \" + a }", "\"n {a}\""),
            ("pure f(a: Money[eur]) -> Money[eur] { a / 2 }", "split"),
            ("pure f(a: Text) -> Text { a.replaceAll(\"-\", \"\") }", "text.replace(\"a\", \"b\")"),
            ("pure f(a: Text) -> Text { a.substring(1, 4) }", "text.slice(1, 4)"),
            ("pure f(a: Text) -> Text { a[0] }", "text.slice(0, 1)"),
            ("pure f(a: List[Int]) -> Text { a.to_json() }", "Json.write(x)"),
            ("pure f(a: List[Int]) -> Text { JSON.stringify(a) }", "it is written Json"),
            ("pure f(a: Text) -> Text { json.loads(a) }", "it is written Json"),
            ("pure f(a: List[Int]) -> Text { Json.dumps(a) }", "Json.write(a)"),
            ("record P { x: Int }\npure f(a: Text) -> P { P.parse(a) }", "Json.read[P](text)"),
            ("pure f(a: Text) -> Bool { a.matches(/\\d+/) }", "r\"\\d+\""),
            ("pure f(a: Text) -> Bool { a.matches(\"\\\\d+\") }", "r\"\\d+\""),
            ("pure f(a: Text) -> Bool { a.starts_with(r\"a|b\") }", "a.contains(r\"^(?:a|b)\")"),
            ("pure f(a: Text) -> Text { a.replace(\"-\", |x| x) }", "a.replace_by(r\"-\", |x| x)"),
        ] {
            assert!(help(program).contains(says), "{program}: {}", help(program));
        }
    }
}
