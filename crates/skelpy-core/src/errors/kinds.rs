//! The kinds of mistakes, each with a name and a page in docs/errors.md that says what it means and shows it mended.
//! A mistake is of the first kind whose pattern its reason matches; one of none has no page yet.

use crate::errors::Span;
use regex::Regex;
use std::sync::{LazyLock, OnceLock};

// Each kind's pattern, in order. A pattern that refuses what follows a word, as `(?!field )` would, is written as an
// entry of its own with what it refuses, since the patterns here look at no more than they match.
const KINDS: &[(&str, &str, Option<&str>)] = &[
    ("keyword", r"is a word of the language, and not a name|^\S+ is a kind of the language, and no ", None),
    (
        "kind-unknown",
        r"^nothing says what \S+ holds: |^\S+ says what it holds, \S+\[\.\.\.\]$|^a query of \S+ names the kind of its rows, |^a Map says the kind of its keys and of its values$|^a Result says the kind it holds |^nothing here says the kind of \S+$|^\S+ holds one kind, |^\S+ holds no other kind, and is written alone$|^\S+ takes (one kind|\d+ kinds), and is given \d+$|^nothing says which kind |^Money names its currency$",
        None,
    ),
    (
        "any-kind",
        r"^\S+ is the kind of a value, and here it would be |^a text shows a value, and \S+ may be a kind that is none|^a call does not say the kinds that |^only a record, an enum, and a pure take kinds$| comes back to itself with | would be for a kind made of more than | is one too many: a pure that asks ",
        None,
    ),
    (
        "interface",
        r"^unknown interface |, and not an interface$|, and no kind itself$| asks for \S+ twice$| asks for nothing$| asks for no pure |^\S+ asks \S+ for .+ too$| is implemented for |^\S+ is given twice in | is not as \S+ asks for it$| so x\.\S+\(\) would be one of two$| has no interface of its own$| says where a value came from, and is no kind of its own$|^\S+ takes no kind$| of the language, (which says the kinds that have it|and no other takes its name)$| declares neither |^an interface takes no kinds$|, and not how it is worked out$|^(interface \S+|an implementation) holds pures, |^a pure of an interface takes no kinds | is a pure of a value, which it is given first, |^self is the value that a pure of an interface is given",
        None,
    ),
    (
        "lacks-interface",
        r"(is a kind that has|is of a value that has) .+ has none(, for .+ in it)?$| by .+, and this says neither$",
        None,
    ),
    (
        "let-else",
        r"^the lines after this let read what it names, |, and an else is of a shape that may not be$|, and this else is never reached$|^no value is left for this else, |^a let with an else is for the lines after it, |, and an else of a let leaves them$",
        None,
    ),
    (
        "missing-case",
        r"^this match has no case for |^a match of .+ says what to do with any other value$|^no value (is left for|reaches) |^the cases of (a|this) match are |^a match has a case for each value$",
        None,
    ),
    (
        "pattern",
        r" (in|of) a pattern( |$)|^a pattern |^a (range of a set|set of a pattern) |^a character by its number is written | takes (a|no) pattern|^replace puts one Text in place |^is asks for a shape, and .+ is a pattern$",
        None,
    ),
    (
        "shape",
        r" is not a shape of | takes a tuple of \d+, and this is |^expected a shape, found |, and not a shape$|^a shape takes a text as it is, |^\S+ is named in a part of a shape | is written twice in a shape$| is named twice$| takes whatever is there, and asks nothing$|^is asks for a shape, and |^what is asks of a record is between parentheses, | may not be what is there, and a name is given to what always is$",
        None,
    ),
    (
        "text",
        r#"^a text is not closed on its line$| is not an escape: |^an empty hole$|^a (\{\{?|\}) in a text |^a text between """ |^the """ that closes |^a line starts before the """ |^a hole of a text holds (no comment$|one value, )|^a text is in the hole of another |^\\u\{.*\} is not a character$"#,
        None,
    ),
    (
        "tag-values",
        r"^\S+ holds (nothing|one value|\d+ values), and (is written alone$|this says )|^\S+ is a record, and is (made with its fields|not a value)$",
        None,
    ),
    ("question-mark", r"^\? (ends|asks) |^this \? may end |^or_err makes a Result of |^default is ", None),
    (
        "domain",
        r" are kept in the domains of | is the roots of domains, | works in the domain of \S+, and reads no other row | is kept in domains, each with its node| is a row of the domain of a row of | is the domain the effect works in, | names a row of \S+, and is an Id$| is not a collection of the roots of a domain$|, and a domain is one root with the rows of it$|^the roots of a domain are kept in one collection|, and the compiler adds it$|^\S+ is of itself$|^\S+ is of \S+, which is not a record$|^an organisation keeps its rows together already|^an effect works in one domain",
        None,
    ),
    (
        "migrate-reads",
        r"^the first step of a migration of \S+ says the fields it reads|, and says nothing of it$|^a step of a migration of \S+ before the last is a record literal, |^a step says only what changed, |^a step of \S+ that says only what changed is written in the file of the record$|^migrate \S+ \d+ -> \d+ leaves \S+ as it was, |^a step reads \S+ by its kind, ",
        None,
    ),
    (
        "row-key",
        r", and what is kept by an Id is a row, a record with an id$|^\S+ is shared, and a position in it moves when someone else writes it$|^(\S+|a list of rows) is read by the id of a row, an Id, and this is ",
        None,
    ),
    ("screen-address", r"a screen's address ", None),
    ("tenant", r"organisation| tenant apart$|, so it has no tenant$", None),
    (
        "bounded-for",
        r"^a for (in an effect says|writes the same row|inside a for|walks a list)|^a message sent in a for|cannot be in a for$|of a for is from 1 to ",
        None,
    ),
    (
        "bound",
        r"^limit -?\d+ of a flow is from 1 to |^effect \S+ commits from |^a call of effect \S+ (waits|takes) from |^secret \S+ waits for its (model|service) from |^a declassify counts \d+ rows at least|^gate \S+ keeps its keys (a day at least|a year at most)|it takes more than [\d_]+ steps(, in .+)?$|^a log keeps its events thirty days at least|^a program says once how long its log is kept|^an effect says once how (much it commits|long a call of it waits|many steps a call of it takes)",
        None,
    ),
    (
        "replica-kind",
        r" is a replica of \S+, and it is not (compared|combined) with it$|^a copy that may be old is not (compared|combined|written)|^a replica of \S+ is not written into |, a copy that may be old$|, and Replica\[\.\.\.\] is the kind of a parameter$",
        None,
    ),
    (
        "replica-read",
        r", a copy that may be old, and does not say it$| is not a replica: an effect reads it as it is now$|^reads \S+\[\.\.\.\] names its row by | says it reads \S+, and does not read it$",
        None,
    ),
    (
        "replica-field",
        r" is not a replica: a view reads a row of |, and a row of \S+ is found by a field the view shows$| is read from a copy that may be old, and a flow does not |, and a field read from a replica takes another name$| would show it to whoever sees a row$| does not say what its rows are$|, and the row read by it would tell every window something of it$",
        None,
    ),
    (
        "replica-field",
        r"^\S+ is read by the id of a row, an Id, and \S+ is \S+$",
        Some(r"^\S+ is read by the id of a row, an Id, and this "),
    ),
    ("owned-field", r" reaches (only )?the window of ", None),
    (
        "screen-total",
        r"^a (sum|count|mean) of \S+ (is worked out|reads the fields)|^what a (sum|count|mean) reads of each row |, and a (sum|count|mean) of \S+ reads what the view shows$|would tell the window something of rows that are not its own$",
        None,
    ),
    (
        "view-markup",
        r"^a view does not hold <| runs code, and a view acts by |is an address of the web, mailto:, or a path|is not an attribute a view writes|^when is part of an event's value|^</\S+> closes <|^<[^>]+> is not closed|^a <template> holds one element|follows an element with s-if|is not an event of a view|^s-live says how long|^s-model (is of an input|names a local)|^a screen is given nothing to show, and has no <slot>|is not a character|^a view holds |^the block of Skelpy in a view|is not the name of a screen or a component|^an animation does not set an address|^an icon is one <svg> element|^this radio of \S+ does not say which value |^a <select multiple> holds many values|^a file a person chooses is not a value",
        None,
    ),
    (
        "flow-rows",
        r" is given .+, (which is on the device|a name of the expression it is in), and the server that finds its rows|, a list with no bound, and the server would keep rows for each$|, and a window holds at most \d+ rows drawn inside others$|is drawn with other arguments too, and s-scroll |, and s-scroll is around all of them$",
        None,
    ),
    (
        "view-import",
        r"^\S+ is the view \S+, which this file does not import$|is a view, and a module does not import one|^\S+ is a view of \S+ too|is a view of no program|^a view is imported whole",
        None,
    ),
    (
        "view-texts",
        r"^\S+ is in \S+ and not in \S+$|^\S+ has the hole \{\S+\} in |is not a key a view reads as t\.|has a brace that is not a hole|is not a map of keys to texts|^\S+\.json is not JSON|^\S+ has no text \S+$|^t\.\S+ has (no hole|the holes? )|is not named by its language|says texts once| in \S+ is no form \S+ counts in$|, a form \S+ counts in$| does not say by which hole it is counted$|^t\.\S+ is counted by ",
        None,
    ),
    (
        "purpose",
        r", which is kept for | is not a purpose$|^nothing is kept for |only a person's data is (kept for a purpose|cleared after a time)| sends a person's data to \S+, and says no purpose$|, which tells \S+ a person's data, and says no purpose$| sends nothing of a person's, and needs no purpose$|^for says what a call to another system |^effect \S+ sends to \S+ for \S+, and ",
        None,
    ),
    ("kept-elsewhere", r", which may keep it where forget does not reach$", None),
    ("old-nodes", r" is written with the nodes of Skelpy, and a ", None),
    ("screen-reader", r", which a screen reader says|says nothing to a screen reader", None),
    ("keyboard", r"is not reached by the keyboard|changes the order the keyboard goes in", None),
    (
        "test-values",
        r"^a (test|bench) of more values than one says for |^a bench is measured with each of |^for each goes through a list, and |^expected (the values it is for in|what \S+ is one of)|, and what a (test|bench) is tried with is chosen before it starts$|^no value of .+ is made for a test$",
        None,
    ),
    (
        "test-state",
        r"^a (test|bench) does not write |sets what the (test|bench) starts from, and (line|each turn) ",
        None,
    ),
    ("bench", r"^a bench measures |^a measure (holds|is a line of) |^measure cannot be in ", None),
    (
        "test-line",
        r" cannot be in (an effect|a test|a bench)$|^a value on a line of its own does nothing in a (test|bench)$|is not a (model or a service|gate) of this program$|^a message of \S+ (makes one call, and this one makes |does not call |calls as )| is not shared state, and has no queue$| is not asked \S+\(|^history\.of takes an effect, |^a call made at once says |^at once (holds calls|is of two calls)| is what a call made at once gives|is no database of SQL, but |, and a test says what a secret of env holds$| is no status a system fails with|^a for of a test goes over |^at goes on a |, and a call is made as a person, |, and a window is closed by the name |^\S+ would be what each call of the for gives|^after this or stands another way |, and takes no block$|^unknown failure ",
        None,
    ),
    ("unused-import", r"^nothing in this file uses ", None),
    ("private", r" is private to ", None),
    ("missing-file", r" is not in the program's folder$", None),
    ("import-cycle", r"^the modules import each other|^this file is .+, and has its names without an import$", None),
    ("module-state", r"only its effects write it|is written only by its own effects", None),
    (
        "personal-leak",
        r"a personal value needs a personal field|, and written alone it would give another person what is |is written as personal data of .*, and is made from that of |is written as a person's, and |^\S+ writes \S+ as a person's, and takes it in a message|^a message runs as the clock, and |, and which row changes would tell others something of it$|, and rows of it were written whole since \S+ was made$|^the allow of \S+ reads \S+, which reaches only |^declassify (tests|reads) |^what declassify reads of each row | reaches only the window of .*, would tell the others something of it$|a refusal cannot show a personal value|a personal condition cannot|an allow cannot read a personal value|a personal value cannot be given to (a window|whoever sends to gate \S+)|a personal value is not written to a database|^when a message is due is kept in the log as it is, |, and what a caller sends is the caller's|which is personal| is a person's only as a (field|parameter) that names whose it is$| is personal, and (the order of the rows|which rows a window gets)",
        None,
    ),
    ("no-allow", r" must start with allow$| must allow$", None),
    (
        "name-taken",
        r" of that name would hide it$|, and an? .+ cannot take its name$| is already (declared|a name of this file)| is given twice as a | is a tag of .+ and of | here, and the tag of |^a (test|bench) named .+ is already on line ",
        None,
    ),
    ("two-rows", r"^effect \S+ touches ", None),
    ("must-lock", r"^effect \S+ must lock ", None),
    (
        "crossing",
        r"^a crossing (key|names)|^then follows a message|names a key, so it is done once|^after runs an effect or writes to a database, and |^a call writes to \S+ with exec once it commits, ",
        None,
    ),
    (
        "screen-reads-collection",
        r"a collection, and a screen reads its rows through a flow| reads the rows of \S+, which a window is not sent$|^for over \S+ needs a flow$",
        None,
    ),
    (
        "not-in-view",
        r" is not in (view|message) |, which view \S+ shows only to |, and is not read with a row of view ",
        None,
    ),
    ("view-rows", r" is a view, whose rows a window reads, |^\S+ keeps a row of view ", None),
    ("window-start", r", and a local or a presence starts before, on the server$", None),
    ("unsaid-refusal", r"^\S+ may give err, which holds .+, and nothing in \S+ says why$", None),
    ("unsaid-refusal", r"^refusal \S+ may be .+, and nothing in \S+ says it$", None),
    ("unread-err", r"^\S+ may give an err, and nothing reads it here$", None),
    ("option-not-tested", r" may be missing|^an Option is tested|, found Option\[", None),
    (
        "secret",
        r"^a secret (cannot|is never|is not)|is a secret, and a screen cannot read it|^\S+ uses the secret \S+ and does not ask for it$",
        None,
    ),
    (
        "effect-in-place",
        r" is an effect, and | waits for (a database|\S+), and (an effect|an else|the then of a write|a gate) does not | is a pure, and | after it writes, and the wait comes before the transaction$",
        None,
    ),
    (
        "statement",
        r"^a (query|write) is (a literal|one statement)|^exec writes, and a select is a query|^a query reads: it is a select| is not a parameter of a statement$| cannot be a column of a row$",
        None,
    ),
    (
        "arguments",
        r" takes \d+ arguments?, found |^count says which it counts, |^(length|first) (says|gives) .+, and (count|find) |^(sort|min|max|unique)(_by)? (puts|gives|keeps|goes) | needs [a-z_, ]+$|^\S+ is given twice$|^\S+ of \S+ is (not )?an action$|^\S+ is an action that \S+ is given, and it takes no value$",
        Some(r"^if expression needs else$"),
    ),
    (
        "unknown-name",
        r"^unknown (duration|name|effect|pure|record|type|screen|tag|view|flow|component|shared) |^no screen has an input named | has no method | has no methods$| has no tag | is not in scope for this flow$| is not a local or (a presence|an own value) of (any )?screen|^(Text|Time|Duration|Date|TimeOfDay|Zoned|Zone|Bytes|Map|Set) (has .+, and not |is a kind, and is not a value$)|^history is read in a test, |^presence is read on a screen, |^_ stands where a name is not wanted, | is not a module this file imports$|^component \S+ reads \S+, which it is not given$",
        None,
    ),
    (
        "unknown-name",
        r"^(\S+|the program's file) has no \S+$|^\S+ has no (prop|event) \S+$",
        Some(r"^\S+ has no field "),
    ),
    ("no-field", r" has no field |^\(.+\) has no \d+$|^\S+ is not a field of |^the query selects no column ", None),
    (
        "syntax",
        r"^expected .+, found |^unexpected |^a kind takes what it holds in brackets|^a let is a line of an effect or a test|^\S+ names a value of the lines it is in, and no item starts with it$|, and takes no block$|^in asks for a relation of a row$|^a var is one name$|^a reject says why with a text$|^an action does one thing, |^an as stands with the call, |^a tuple is of two (kinds|values) or more$|^one name is bound without parentheses$|^if expression needs else$|^a case is written with ->$|^a value follows a \? on its line$|^a range (ends before its last number|is between two numbers)$|^\S+ is no word of the language$|nested deeper than \d+ levels$|^U\+[0-9A-F]+ here changes the order| is said by its name, and what a call is given goes by its place$|^a record is written with its name$|^what a record is written from |, with no field changed$|^\.\.\S.* gives nothing, as each field of |^-- goes on with nothing on its line$|^the kind of a function starts with pure$|^a function is written with what it is given between bars$|^a condition names what it finds with is some$| after a value on its line is a currency, and |^a model or a service keeps nothing of what |^a model forgets nothing on request|^the path where a service deletes a person |^what a secret says after its address |^the address of a (model|service) is written in the program, |^asking a model again |^a service does once what is posted |is not a header of HTTP a key is sent in$",
        Some(r"^expected (a List|[A-Z].*|\(.+\)|pure\(.+), found "),
    ),
    (
        "number",
        r" is (larger|less) than (an? \S+|any whole number) holds, |^\S+ has more digits than a Decimal holds|^a \S+ has no sign|^cannot \S+ (Int|Decimal|Float|[iu]\d+) (and|with) (Int|Decimal|Float|[iu]\d+)$|is not exact, and (says|does not say) how it rounds$|^an amount times a Decimal says how it rounds$|^an amount is written in the smallest unit of its currency|^the start of \S+ stops: |^i64 is Int$|^f64 is Float$|^0\S* is not a number: | says how it rounds, as one of | is of the bits of whole numbers, |^~ (turns|wants) |^(Int|Decimal|Float|[iu]\d+) (has|is a kind, )|^(Int|Decimal|Float|[iu]\d+)\.\S+ takes ",
        None,
    ),
    (
        "time",
        r"^cannot \S+ (Time|Duration|Date|TimeOfDay|Zoned) (and|with) |^cannot \S+ .+ (and|with) (Time|Duration|Date|TimeOfDay|Zoned)$| (Int|Time|Duration|Date|TimeOfDay|Zoned), found (Time|Duration|Date|TimeOfDay|Zoned)$| (Time|Duration|Date|TimeOfDay|Zoned), found Int$|^a length of time is written here, |^after waits a Duration, |^a time that is worked out is written in parentheses$",
        None,
    ),
    (
        "calendar",
        r" is not a day of the calendar$| is not a time zone$| is not a time of day$| is longer than a Duration holds$|^Date\.of writes a day in numbers, ",
        None,
    ),
    (
        "pure-lines",
        r"^this line is never reached$|^\S+ takes nothing, and stops whenever it is called: |^nothing reads this (let|var), as these lines end with it$|^these lines give no value$|^a value on a line of its own does nothing here$|^a return (ends the pure, |says what it gives)|^(break|continue) is of a loop, |^the last line gives the value, and |^this while never ends$| is changed inside a value, and a value changes nothing$|, and only a var is changed$|^only an effect writes, and these lines give a value$|^a line changes a var, whole$|^a for says how many it walks at most in an effect, | is a line of an effect, and these lines give a value$|^(an effect|a test) has no \S+, and a pure( or an effect)? does$| starts a line, and a value goes here$",
        None,
    ),
    (
        "function-value",
        r"^a function (is not a value to keep|is not kept, |reads no secret$|publishes nothing$|makes no id$|is given one value or more$)",
        None,
    ),
    (
        "json",
        r"^Json(\.read|\.write| has read and write| is a kind, and is not a value$)|^JSON is read as |^a secret is never written$",
        None,
    ),
    (
        "signature",
        r"^verify (says how |takes the (Bytes of a message|Text to compare)|is only available )|^\S+ checks a signature with |^a signature of ",
        None,
    ),
    ("endless", r" cannot contain itself$|^\S+ contains itself: ", None),
    ("map-key", r" is not a key$| is a key twice$|^the keys of (this|a) map are ", None),
    (
        "wrong-kind",
        r", found |^a range from .+ ends with |^\S+ is written from another |^(\S+ starts as|a fold starts from) .+ and goes on with |^\S+ is .+ here, and it says | is asked for here, and this function takes \d+$|, and only a function is called$|^cannot ([a-z]+|[-+*/%&|^]|<<|>>) .+ and |^cannot compare .+ with | wants a Bool|^(sum adds|mean is of|a sum starts from) |^a text shows a value, and this is |, and a text shows a value$|, which has no order to sort by$|^bytes are read by a position, | is not indexed$| is one value, and is written whole$| is a set, whose values have none of their own$|, and a control (holds a Text, |is bound to )|, and a checkbox holds a Bool$|, which is not typed in an <|, and an input of type=\S+ gives |^the choice .* of \S+ is not an? |, and a widget gives a number, |^an answer is read as a record, |^the branches of an if are | gives no result$|, and its header says no result$",
        None,
    ),
];

type Compiled = Vec<(&'static str, Regex, Option<Regex>)>;

fn compiled() -> &'static Compiled {
    static KINDS_COMPILED: OnceLock<Compiled> = OnceLock::new();
    KINDS_COMPILED.get_or_init(|| {
        KINDS
            .iter()
            .map(|(code, pattern, unless)| {
                let regex = |text: &str| Regex::new(text).expect("a pattern of a kind");
                (*code, regex(pattern), unless.map(regex))
            })
            .collect()
    })
}

/// A mistake in a pure for one of the kinds it is used with, said where it is used: the pure as it is called, the kinds,
/// and the line that is wrong for them.
#[must_use]
pub fn in_version(pure: &str, wrong: &Span, used: &Span, reason: &str) -> String {
    format!("in {pure}, {}: {reason}", wrong.said_from(used))
}

// The reason alone, of one said where a pure is used.
fn without_version(reason: &str) -> &str {
    static IN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^in \S+ of .+?, line \d+(?: of (?:the program's file|\S+))?: ").expect("a pattern")
    });
    IN.find(reason).map_or(reason, |found| &reason[found.end()..])
}

/// The kind of a mistake by its reason, or none when no page says it yet.
#[must_use]
pub fn kind_of(reason: &str) -> Option<&'static str> {
    let reason = without_version(reason);
    compiled()
        .iter()
        .find(|(_, pattern, unless)| {
            pattern.is_match(reason) && unless.as_ref().is_none_or(|unless| !unless.is_match(reason))
        })
        .map(|(code, _, _)| *code)
}

/// Every kind, once, in the order of their pages.
#[must_use]
pub fn codes() -> Vec<&'static str> {
    let mut out: Vec<&str> = Vec::new();
    for (code, _, _) in KINDS {
        if !out.contains(code) {
            out.push(code);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_is_of_the_first_kind_its_reason_matches() {
        assert_eq!(kind_of("Item has no field lable"), Some("no-field"));
        assert_eq!(kind_of("Item has no lable"), Some("unknown-name"));
        assert_eq!(kind_of("let is a word of the language, and not a name"), Some("keyword"));
        assert_eq!(kind_of("x is read by the id of a row, an Id, and this is Text"), Some("row-key"));
        assert_eq!(
            kind_of("nothing says what out holds: no effect writes it, and it does not say its kind"),
            Some("kind-unknown")
        );
        assert_eq!(kind_of("x is read by the id of a row, an Id, and y is Text"), Some("replica-field"));
        assert_eq!(kind_of("Item has no field name, and the query selects it"), Some("no-field"));
        assert_eq!(kind_of("the query selects no column label, which Item asks for"), Some("no-field"));
        assert_eq!(
            kind_of("the first step of a migration of Box says the fields it reads, each once, and n is said twice"),
            Some("migrate-reads")
        );
        assert_eq!(kind_of("nothing like it"), None);
    }

    #[test]
    fn a_mistake_of_a_time_has_its_page() {
        for (reason, kind) in [
            ("cannot + Time and Int", "time"),
            ("cannot order Duration and Int", "time"),
            ("cannot compare Date with Zoned", "time"),
            ("cannot * Duration and Decimal", "time"),
            ("late returns Int, found Duration", "time"),
            ("at of Visit is Time, found Int", "time"),
            ("2026-02-30 is not a day of the calendar", "calendar"),
            ("Europe/Roma is not a time zone", "calendar"),
            ("9:30 is not a time of day", "calendar"),
            ("9999999999999999.days is longer than a Duration holds", "calendar"),
            ("a length of time is written here, and not worked out", "time"),
            ("after waits a Duration, or until a Time or a Zoned, found Int", "time"),
            ("a time that is worked out is written in parentheses", "time"),
            ("Date.of writes a day in numbers, and one of these is worked out", "calendar"),
        ] {
            assert_eq!(kind_of(reason), Some(kind), "{reason}");
        }
    }

    #[test]
    fn a_mistake_of_a_kind_of_data_has_its_page() {
        for (reason, kind) in [
            ("due is Date, found Text", "wrong-kind"),
            ("cannot * Decimal and Int", "number"),
            ("cannot compare Text with Int", "wrong-kind"),
            ("Option[Int] is not a key", "map-key"),
            ("\"tea\" is a key twice", "map-key"),
            ("the keys of this map are Text, and this is Int", "map-key"),
            ("the keys of a map are Text, found Int", "map-key"),
            ("a Map says the kind of its keys and of its values", "kind-unknown"),
            ("Text holds no other kind, and is written alone", "kind-unknown"),
            ("Pair takes 2 kinds, and is given 3", "kind-unknown"),
            ("Money names its currency", "kind-unknown"),
            ("nothing says which kind T of total is here, which is to have Shape", "kind-unknown"),
            ("Shape is an interface, what a kind can do, and no kind itself", "interface"),
            ("Shape asks Circle for scaled too", "interface"),
            ("T of total is a kind that has Shape, and Group[Int] has none, for Int in it", "lacks-interface"),
            ("Sheet has area by Shape and by Sided, and this says neither", "lacks-interface"),
            ("T is the kind of a value, and here it would be Secret", "any-kind"),
            ("Nest comes back to itself with List[T] as T, longer each time", "any-kind"),
            ("(Int, Text) has no 2", "no-field"),
            ("(Int, Text) has no methods", "unknown-name"),
            ("shp is not a module this file imports", "unknown-name"),
            ("after runs an effect or writes to a database, and bank is neither", "crossing"),
            ("a call writes to shop with exec once it commits, and not with shop.query", "crossing"),
            ("Time has parse, and not new", "unknown-name"),
            ("TimeOfDay has of_parts and parse, and not of", "unknown-name"),
            ("Date is a kind, and is not a value", "unknown-name"),
            ("unknown duration minutes", "unknown-name"),
            ("Date is a kind of the language, and no record takes its name", "keyword"),
            ("expected a List, found Set[Int]", "wrong-kind"),
            ("expected Int, found Text", "wrong-kind"),
            ("expected (Int, Text), found Int", "wrong-kind"),
            ("Set[Int] is not indexed", "wrong-kind"),
            ("(x, y) is not a shape of Int", "shape"),
            ("(x, y) takes a tuple of 2, and this is (Int, Int, Int)", "shape"),
            ("an entry of prices is one value, and is written whole", "wrong-kind"),
            (
                "q is Time, and a control holds a Text, a number, an amount, a Date, a TimeOfDay, a Duration, a Zone, a Bool, an Id, a tag that holds nothing, or an Option of one",
                "wrong-kind",
            ),
            ("the choice \"Opne\" of state is not a Status", "wrong-kind"),
            ("total starts as Int and goes on with Text", "wrong-kind"),
            ("a fold starts from Int and goes on with Text", "wrong-kind"),
            ("on_pick is an action that Pad is given, and it takes no value", "arguments"),
            ("component Pad reads step, which it is not given", "unknown-name"),
            ("count says which it counts, and length how many there are", "arguments"),
            ("first gives the first of all, and find the first that its function says yes of", "arguments"),
            ("sort puts values in their own order, and sort_by in that of what its function gives", "arguments"),
            ("min_by goes by what its function gives, and min by the values themselves", "arguments"),
            ("sort_by goes by what its function gives of one value, and this one is given two", "arguments"),
            ("what declassify reads of each row is written in it", "personal-leak"),
            ("what a sum reads of each row is written in it", "screen-total"),
            ("line is Item here, and it says Int", "wrong-kind"),
            ("pure(Int) -> Bool is asked for here, and this function takes 2", "wrong-kind"),
            ("n is Int, and only a function is called", "wrong-kind"),
            ("nothing here says the kind of line", "kind-unknown"),
            ("the start of seats stops: it takes more than 10_000_000 steps", "bound"),
            ("the start of seats stops: a division by zero", "number"),
            ("the start of seats stops: it takes more than 10_000_000 steps, in walk at maze.sky:12", "bound"),
            ("rate takes nothing, and stops whenever it is called: division by zero, in rate at line 1", "pure-lines"),
            ("total is not a var, and only a var is changed", "pure-lines"),
            ("an effect has no while, and a pure does", "pure-lines"),
            ("a function is not kept, and is not sent", "function-value"),
            ("Json.read says the kind that it reads a text as", "json"),
            ("verify says how the message is signed, as one of \"ed25519\"", "signature"),
            ("verify is only available inside an effect", "signature"),
            ("sealed checks a signature with verify, which is only available inside an effect", "signature"),
            ("a signature of ed25519 is checked with the public key, which is Bytes and no secret", "signature"),
            ("Json has read and write, and not parse", "json"),
            ("JSON is read as a kind that is known where it is written, and T is another in each call", "json"),
            ("Json is a kind, and is not a value", "json"),
            ("Tile is a record, and is not a value", "tag-values"),
            ("a function makes no id", "function-value"),
            ("a test has no var, and a pure does", "pure-lines"),
            ("nothing reads this let, as these lines end with it", "pure-lines"),
            ("place is an effect, and a value calls none", "effect-in-place"),
            ("_ stands where a name is not wanted, and names nothing", "unknown-name"),
            ("due is Date, and an input of type=\"time\" gives an hour of the day, 09:30", "wrong-kind"),
            ("effect light has no method default", "unknown-name"),
            ("fill waits for shop, and the then of a write does not run it", "effect-in-place"),
            ("status is a field of the rows, and a parameter of that name would hide it", "name-taken"),
            ("tax is already a pure, and a parameter of that name would hide it", "name-taken"),
            ("Order is already a name of this file", "name-taken"),
            ("caller is made by the language, and a let cannot take its name", "name-taken"),
        ] {
            assert_eq!(kind_of(reason), Some(kind), "{reason}");
        }
    }

    #[test]
    fn a_mistake_of_a_test_or_of_a_bench_has_its_page() {
        for (reason, kind) in [
            ("an answer of another system cannot be in an effect", "test-line"),
            ("a test of more values than one says for all, or for each, and names them", "test-values"),
            ("a bench is measured with each of the values it names", "test-values"),
            ("for each goes through a list, and n names a kind", "test-values"),
            ("expected the values it is for in parentheses, found n", "test-values"),
            ("expected what n is one of, found )", "test-values"),
            ("stock is read here, and what a test is tried with is chosen before it starts", "test-values"),
            ("no value of Replica[Int] is made for a test", "test-values"),
            ("bank is not asked get(\"/rate\", 1)", "test-line"),
            ("a message of stripe makes one call, and this one makes none", "test-line"),
            ("a message of stripe does not call refund", "test-line"),
            ("a message of stripe calls as stripe, and not as anna", "test-line"),
            ("strip is not a gate of this program", "test-line"),
            ("stok is not shared state, and has no queue", "test-line"),
            ("history.of takes an effect, and is how many times it was called", "test-line"),
            ("a bench measures a block of its lines, and this one measures none", "bench"),
            ("a measure holds what the program does, and no other line of a bench", "bench"),
            ("a measure is a line of its bench, and in no other block", "bench"),
            ("measure cannot be in a test", "bench"),
            ("allow cannot be in a bench", "test-line"),
            ("at once holds calls, and nothing else", "test-line"),
            ("at once is of two calls or more", "test-line"),
            ("a for of a test goes over the whole list, and takes no limit", "test-line"),
            ("n is Int, and a call is made as a person, by their Id", "test-line"),
            ("who is a value of the test, and a window is closed by the name it was opened with", "test-line"),
            ("who would be what each call of the for gives, and holds one value", "test-line"),
            ("after this or stands another way that the call may end", "test-line"),
            ("expect failure busy says how the call on the line before it ended, and takes no block", "test-line"),
            ("unknown failure sold_out", "test-line"),
            ("price = sets what the test starts from, and each turn of a for would set it again", "test-state"),
            ("a range from Money[eur] ends with Money[usd]", "wrong-kind"),
            ("a call made at once says whose window makes it", "test-line"),
            ("go is what a call made at once gives, and is known once each has ended", "test-line"),
        ] {
            assert_eq!(kind_of(reason), Some(kind), "{reason}");
        }
    }

    #[test]
    fn a_mistake_of_how_a_line_is_written_has_its_page() {
        for (reason, kind) in [
            ("a tuple is of two kinds or more", "syntax"),
            ("a tuple is of two values or more", "syntax"),
            ("the address of a service is written in the program, and its key is read from the environment", "syntax"),
            ("expected a name, found 0", "syntax"),
            ("expected (, found )", "syntax"),
            ("if expression needs else", "syntax"),
            ("expected else if, found elif", "syntax"),
            ("-- goes on with nothing on its line", "syntax"),
            ("the kind of a function starts with pure", "syntax"),
            ("a function is written with what it is given between bars", "syntax"),
            ("a condition names what it finds with is some", "syntax"),
            ("cut after a value on its line is a currency, and 2 cut an amount of it", "syntax"),
            ("a range ends before its last number", "syntax"),
            ("an action does one thing, and nothing follows it but a when", "syntax"),
            ("an as stands with the call, before the ?", "syntax"),
            ("\"Host\" is not a header of HTTP a key is sent in", "syntax"),
        ] {
            assert_eq!(kind_of(reason), Some(kind), "{reason}");
        }
    }

    #[test]
    fn a_mistake_of_a_text_or_a_pattern_has_its_page() {
        for (reason, kind) in [
            ("a ( in a pattern is not closed", "pattern"),
            ("is asks for a shape, and 3 is a value", "shape"),
            ("r\"a\" is not a shape of Int", "shape"),
            ("split takes Text or a pattern, found 2 arguments", "wrong-kind"),
            ("&#0; is not a character", "view-markup"),
            ("a range of a set goes from one character to another", "pattern"),
            ("z-a in a set of a pattern goes backward", "pattern"),
            ("\\q is not an escape of a pattern", "pattern"),
            ("a pattern is no value: a method of a text is given one, or a case asks it", "pattern"),
            ("matches takes a pattern, found Text", "pattern"),
            ("trim takes no pattern", "pattern"),
            ("is asks for a shape, and r\"a\" is a pattern", "pattern"),
            ("\\q is not an escape: a text knows \\n", "text"),
            ("an empty hole", "text"),
            ("a } in a text closes nothing", "text"),
            ("a {{ in a text is not closed", "text"),
            ("a text between \"\"\" is not closed on its line", "text"),
            ("the \"\"\" that closes a text of several lines is not at the end of one", "text"),
            ("a line starts before the \"\"\" that closes its text", "text"),
            ("\\u{d800} is not a character", "text"),
        ] {
            assert_eq!(kind_of(reason), Some(kind), "{reason}");
        }
    }

    #[test]
    fn a_mistake_of_what_a_page_reads_has_its_page() {
        for (reason, kind) in [
            ("for over notes needs a flow", "screen-reads-collection"),
            (
                "caller in project.members reads the rows of memberships, which a window is not sent",
                "screen-reads-collection",
            ),
            ("note is not in view Short", "not-in-view"),
            ("line reads note, which is not in view Short", "not-in-view"),
            ("n reads note, which view Mine shows only to owner", "not-in-view"),
            ("up takes Order, and is not read with a row of view Short", "not-in-view"),
            ("Short is a view, whose rows a window reads, and is not kept or sent", "view-rows"),
            ("picked keeps a row of view Short, which changes on the server", "view-rows"),
            (
                "recent is a flow, whose rows a window has once it is there, and a local or a presence starts before, on the server",
                "window-start",
            ),
            ("offline is on the device, and a local or a presence starts before, on the server", "window-start"),
            ("store may give err, which holds Reason, and nothing in Home says why", "unsaid-refusal"),
            ("refusal store may be some(Closed), and nothing in Home says it", "unsaid-refusal"),
            ("store may give an err, and nothing reads it here", "unread-err"),
            ("a personal value cannot be given to a window by err", "personal-leak"),
            ("total is not a local or a presence of screen Home", "unknown-name"),
            ("total is not a local or an own value of screen Home", "unknown-name"),
        ] {
            assert_eq!(kind_of(reason), Some(kind), "{reason}");
        }
    }
}
