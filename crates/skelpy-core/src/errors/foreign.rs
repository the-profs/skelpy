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

/// What a program writes for a method that a `Map` has in another language.
#[must_use]
pub fn of_map(name: &str) -> Option<&'static str> {
    Some(match name {
        "insert" | "set" | "put" | "add" | "update" | "push" | "append" => {
            "m.with(key, value) is the map with it, and an effect writes prices[key] <- value"
        }
        "remove" | "delete" | "pop" | "drop" | "discard" => "m.without(key)",
        "get" | "get_or" | "getOrDefault" | "lookup" | "find" => {
            "m[key] is an Option of the value there, and m[key].default(0) says what stands for one that is not"
        }
        "contains" | "contains_key" | "containsKey" | "has_key" | "hasKey" | "includes" => "m.has(key)",
        "items" | "iter" | "list" | "to_list" | "toList" | "pairs" => {
            "m.entries() is a List of each key with its value, (key, value)"
        }
        "map" | "mapValues" => {
            "m.map_values(|value| value + 1) is a Map, and m.entries().map(|(key, value)| key) a List"
        }
        "filter" | "any" | "all" | "count" | "sort" | "sort_by" | "fold" | "min_by" | "max_by" | "each"
        | "for_each" | "forEach" => {
            "it is asked of m.entries(), a List of (key, value), or of m.values(), and Map.of(pairs) makes a Map again"
        }
        "sum" | "mean" | "max" | "min" => "it is asked of m.values(), a List: m.values().sum()",
        "merge" | "union" | "concat" | "extend" => "a + b is both maps, with the value of b where both have a key",
        "is_empty" | "isEmpty" | "empty" => "m.length() == 0",
        "len" | "size" => "m.length()",
        _ => return None,
    })
}

/// What a program writes for a method that a `Set` has in another language.
#[must_use]
pub fn of_set(name: &str) -> Option<&'static str> {
    Some(match name {
        "insert" | "add" | "push" | "append" => "s.with(x)",
        "remove" | "delete" | "pop" | "drop" | "discard" => "s.without(x)",
        "contains" | "includes" => "s.has(x)",
        "union" | "merge" | "extend" | "concat" => "a | b",
        "intersection" | "intersect" => "a & b",
        "difference" | "minus" | "subtract" => "a - b",
        "is_subset" | "isSubsetOf" | "isSubset" | "issubset" => "a.within(b)",
        "is_superset" | "isSupersetOf" | "issuperset" => "b.within(a)",
        "is_empty" | "isEmpty" | "empty" => "s.length() == 0",
        "len" | "size" => "s.length()",
        "iter" | "to_list" | "toList" | "values" | "items" => "s.list()",
        "map" | "filter" | "any" | "all" | "count" | "sum" | "mean" | "fold" | "min" | "max" | "sort" | "sort_by"
        | "each" | "for_each" | "forEach" | "find" => {
            "it is asked of s.list(), a List in order, and Set.of(list) makes a Set again"
        }
        _ => return None,
    })
}

/// What a program writes for a method, or a function, that a number has in another language.
#[must_use]
pub fn of_number(name: &str) -> Option<&'static str> {
    Some(match name {
        "log" => "x.ln() is the natural logarithm, x.log10() that of base 10, and x.log2() that of base 2",
        "log1p" => "(1.0 + x).ln()",
        "expm1" => "x.exp() - 1.0",
        "exp2" => "2.0.pow(x)",
        "exp10" => "10.0.pow(x)",
        "square" | "sqr" => "x * x",
        "sign" | "signum" => "if x > 0 { 1 } else if x < 0 { -1 } else { 0 }",
        "to_int" | "toInt" | "as_int" | "int" | "truncate" => {
            "Int.of(n) is a whole number as an Int, and Int.of(x.trunc()) one without what is after its point"
        }
        "to_float" | "toFloat" | "toDouble" | "float" => "Float.of(n)",
        "to_decimal" | "toDecimal" | "decimal" => "Decimal.of(n)",
        "toFixed" | "to_fixed" => "x.fixed(2) is a Text with 2 digits after the point",
        _ => return None,
    })
}

/// What a program writes for a method, or a function, that a text has in another language, besides those of `method`.
#[must_use]
pub fn of_text(name: &str) -> Option<&'static str> {
    Some(match name {
        "to_int" | "toInt" | "parse_int" | "parseInt" | "int" | "atoi" | "parse" => {
            "Int.parse(text) is an Option of the number that a text writes"
        }
        "to_float" | "toFloat" | "toDouble" | "parse_float" | "parseFloat" | "float" => {
            "Float.parse(text) is an Option of the number that a text writes"
        }
        "to_decimal" | "toDecimal" | "decimal" => "Decimal.parse(text) is an Option of the number that a text writes",
        "characters" | "graphemes" | "iter" => "text.chars() is a List of its characters",
        "len" | "size" | "count" => "text.length() is how many characters it has",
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
        "push" | "append" | "add" | "concat" => "xs + [x], and xs + ys of two lists",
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
        "random" | "rand" | "randint" | "shuffle" | "shuffled" | "sample" | "choice" => {
            "nothing gives a number by chance yet: who calls an effect gives it one, effect throw(first: Int, second: Int)"
        }
        _ => return None,
    })
}

/// What a program does where another language prints a value as it runs, or stops when something does not hold, by the
/// name that language calls. None when the name is of no other language.
#[must_use]
pub fn shown(name: &str) -> Option<&'static str> {
    Some(match name {
        "print" | "println" | "printf" | "puts" | "echo" | "eprintln" | "dbg" | "debug" | "trace" | "log"
        | "console.log" | "console.error" | "console.info" | "console.debug" | "console.warn"
        | "System.out.println" | "fmt.Println" | "fmt.Printf" | "logger.info" | "log.info" | "log.debug" => {
            "nothing is printed as a program runs: a test says what a value is, expect double(2) == 4, and shows each value of its line when it does not hold"
        }
        "assert" | "assert_eq" | "assertEquals" | "assertTrue" | "require" | "ensure" => {
            "what holds is said in a test, expect total(items) == 4, and an effect refuses what does not: if total < 0 { reject \"why\" }"
        }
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
        // A map of another language, where a value is read: `{}`, `{"tea": 3}`.
        ("=" | "<-" | "(" | "," | ":" | "{" | "->" | "return", "{", "}" | "\"") => {
            "a map is written between brackets, [\"tea\": 3], and one with nothing in it [:]"
        }
        // What a page or a word processor writes in place of a sign of the keyboard.
        (_, "–" | "—" | "−", _) => "a minus is written with the sign of the keyboard, -",
        (_, "“" | "”" | "„" | "«" | "»" | "‘" | "’", _) => {
            "a text is between two of the straight quotes, \"tea\""
        }
        (_, "×", _) => "a product is written a * b",
        (_, "÷", _) => "a division is written a / b",
        (_, "≤" | "≥" | "≠", _) => "what compares is written a <= b, a >= b, and a != b",
        (_, "\u{a0}" | "\u{2007}" | "\u{202f}" | "\u{3000}" | "\u{200b}" | "\u{feff}", _) => {
            "it looks like a space or like nothing, and is no space of a program: write it again"
        }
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
            ("pure why() -> Text { \"no\" }\neffect f() {\n  allow anyone\n  reject why()\n}", "reject \"{why()}\""),
            ("pure f(a: Int) -> Int { a – 1 }", "the sign of the keyboard, -"),
            ("pure f() -> Text { “tea” }", "straight quotes"),
            ("pure f(a: Int) -> Int { a\u{a0}+ 1 }", "no space of a program"),
            ("pure f(a: Text) -> Text { -a }", "xs.sort_by(|x| x.name).reverse()"),
            ("pure f(a: Date) -> Date { -a }", "-(day - Date.of(2000, 1, 1))"),
            ("pure f(a: Option[Int]) -> Result[Int, Text] { a }", "found.or_err(\"why\")"),
            ("pure f(a: Option[Int]) -> Result[Int, Text] { ok(a) }", "ok(total)"),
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
            ("pure f(a: List[Int]) -> Bool { 3 in a }", "a.has(3)"),
            ("record R { tags: List[Text] }\npure f(r: R) -> Bool { \"a\" in r.tags }", "r.tags.has(\"a\")"),
            ("pure f(a: List[List[Int]]) -> Int { a[0][1] }", "a[0].default([])[1]"),
            ("pure f(m: Map[Text, Int]) -> Map[Text, Int] { m.insert(\"a\", 1) }", "m.with(key, value)"),
            ("pure f(m: Map[Text, Int]) -> Map[Text, Int] { m.filter(|n| n > 1) }", "m.entries()"),
            ("pure f(s: Set[Int]) -> Set[Int] { s.add(1) }", "s.with(x)"),
            ("pure f(s: Set[Int]) -> Set[Int] { s.map(|n| n + 1) }", "s.list()"),
            ("pure f(a: Set[Int], b: Set[Int]) -> Set[Int] { a + b }", "a | b"),
            ("pure f(a: List[Int], b: List[Int]) -> List[Int] { a - b }", "a.filter(|x| not b.has(x))"),
            ("pure f(a: List[Text], b: Text) -> List[Text] { a + b }", "a + [b]"),
            ("pure f(a: Float) -> Float { log(a) }", "x.ln()"),
            ("pure f(a: Float) -> Float { a.expm1() }", "x.exp() - 1.0"),
            ("pure f(a: Float) -> Decimal { 3 / 2.0 }", "3.0.divide(2.0, 4, \"half_even\")"),
            ("pure f(a: Text) -> Int { a.to_int() }", "Int.parse(text)"),
            ("pure f(a: Text) -> Int { parseInt(a) }", "Int.parse(text)"),
            ("pure f(a: Text) -> Int { Int(a) }", "Int.parse(text)"),
            ("pure f(a: Text) -> Int { Int.of(a) }", "Int.parse(a)"),
            ("pure f(a: Text) -> Int { a }", "Int.parse(text)"),
            ("pure f(a: Int) -> Decimal { a }", "Decimal.of(n)"),
            ("pure f(a: Int) -> Money[eur] { a }", "n eur"),
            ("pure f(a: Int) -> Result[Int, Text] { a }", "ok(total)"),
            ("pure f(a: Text) -> Int { a.length }", ".length()"),
            ("pure f(a: Text) -> Int { var n = 0\n for c in a { n = n + 1 }\n n }", "chars()"),
            ("pure f(a: Int) -> Text { \"{a:02}\" }", "pad_start(2, \"0\")"),
            ("enum S { A, B }\npure f(a: S) -> Bool { a is not A }", "not a is A"),
            ("pure f() -> Int { var (a, b) = (1, 2)\n a }", "let (a, b) = pair"),
        ] {
            assert!(help(program).contains(says), "{program}: {}", help(program));
        }
    }

    #[test]
    fn what_the_language_has_no_word_for_is_said_with_what_a_program_writes() {
        for (program, says) in [
            ("shared n = 0\neffect f() locks n {\n  allow anyone\n  n <- Int.random(1, 6)\n}", "by chance yet"),
            ("pure f(xs: List[Int]) -> List[Int] { xs.shuffled() }", "by chance yet"),
            ("record P { x: Int }\nshared seen: Map[P, Int] = [:]", "(spot.x, spot.y)"),
            ("enum S { A, B }\npure f(a: S, b: S) -> Bool { a < b }", "match shade { Light -> 0, Dark -> 1 }"),
            ("enum S { A, B }\npure f(xs: List[S]) -> List[S] { xs.sort() }", "match shade { Light -> 0, Dark -> 1 }"),
            ("pure f(xs: List[Int]) -> Int { match xs { [] -> 0, _ -> 1 } }", "xs.skip(1) is the rest"),
            ("shared stock: Map[Text, Int] = {}", "one with nothing in it [:]"),
            ("shared prices: Map[Text, Int] = {\"tea\": 3}", "[\"tea\": 3]"),
            ("pure f() -> Map[Text, Int] { {} }", "one with nothing in it [:]"),
            ("pure f(n: Int) -> Int {\n  print(n)\n  n * 2\n}", "nothing is printed as a program runs"),
            ("pure f(n: Int) -> Int {\n  let seen = dbg(n)\n  n * 2\n}", "nothing is printed as a program runs"),
            ("shared n = 0\neffect f() {\n  allow anyone\n  console.log(n)\n  n <- 1\n}", "nothing is printed"),
            ("shared n = 0\neffect f() {\n  allow anyone\n  println(n)\n  n <- 1\n}", "nothing is printed"),
            ("shared n = 0\neffect f(a: Int) {\n  allow anyone\n  assert(a > 0)\n  n <- a\n}", "reject \"why\""),
        ] {
            assert!(help(program).contains(says), "{program}: {}", help(program));
        }
    }
}
