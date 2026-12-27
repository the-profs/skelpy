# The grammar

Status: a specification, held by the tests and the conformance suite ([foundation roadmap](../foundation-roadmap.md),
step A4). This file is the one place the grammar of Skelpy is written. The grammars published for constrained decoding
are made from it: [`skelpy.gbnf`](grammar/skelpy.gbnf), [`view.gbnf`](grammar/view.gbnf), and
[`icon.gbnf`](grammar/icon.gbnf) for llama.cpp, one for each kind of file, and [`skelpy.lark`](grammar/skelpy.lark) for
Lark, whose start symbols are `module`, `view`, and `icon`. `cargo run -p skelpy-grammar` writes them, and its tests say when
they are not what this file makes: they read each one back and find in it, rule by rule, what this file makes. CI has
Lark, and llama.cpp's own reader of GBNF, `test-gbnf-validator`, built from a release named in the workflow, read the
files of the programs of the conformance suite with the published grammars, from the smallest, each with the GBNF of
its kind, and take what this grammar takes; the check fails when Lark has not read them all in five minutes, or
llama.cpp in ten, where each takes about half of that. In Lark, a rule of
characters that names no rule of the language is a terminal: one pattern of Python, made from the rule's automaton,
that takes what the rule takes and the longest it can, which the space the grammar puts around it makes the one meant. And as
Lark writes out every way through a rule, each choice and each part that may be left out in a row of a rule is a rule
of its own, named with `_`, which Lark leaves out of its trees.

The grammar says which texts are Skelpy, and nothing of what they mean: the [reference](../reference.md) says that. A
text the grammar takes parses, but for the few rules that no grammar of this kind can hold, which are listed at the
end; a text it does not take is not Skelpy, or is Skelpy written in a way the grammar leaves out on purpose, such as two
statements on one line. So a model that writes through a decoder held by it writes a program that parses. The tests
hold both sides: every file of the programs of the [conformance suite](../../conformance/README.md) that the parser
reads, the grammar takes, and every text the grammar is made to write at random, the parser reads, or refuses by one of
the rules at the end.

## How the rules are written

Each rule is in a block of `ebnf`. A rule starts at the beginning of a line with its name, and goes on over the lines
after it that start with a space.

| Written | Means |
| --- | --- |
| `name = ...` | A rule of the language: between two of its parts there may be blank space and comments |
| `name := ...` | A rule of characters: its parts follow each other with nothing between them |
| `"if"` | These characters. `\"`, `\\`, `\n`, `\r`, `\t`, and `\u{FEFF}` are written so |
| `[a-z_]`, `[^"\\]` | One character of the set, or one not in it |
| `a b` | `a`, then `b` |
| <code>a &#124; b</code> | `a`, or `b` |
| `a?`, `a*`, `a+` | `a` or nothing, as many as there are, at least one |
| `( ... )` | A group |
| `word - keyword` | What `word` takes and `keyword` does not, where both are rules of characters with no rule of the language in them; `"..."...` is every text that starts with `"..."` |
| `a ~ b` | `b` on the same line as `a`: only spaces and tabs between them |
| `a / b` | `b` on a later line than `a` |
| `rule(x, y)` | A rule that takes rules, its `(` right after its name: `expr(text, ...)` is `expr` where `x` is `text` |
| `inline(r)` | `r`, where the space between parts holds no comment, as in a hole of a text or a value of an attribute |
| `NOTHING` | Nothing at all: a part that names it, and the choice that holds it, are left out |
| `#` | A comment, to the end of the line |

Between two parts of a rule of the language, the space is `space`, or nothing. It is `space` and never nothing where the
two would be read as one: two words, a word and a number, or the characters of `<-`, `->`, `==`, `!=`, `<=`, `>=`, and
`//`. Where a part is a choice, or names a rule that is one, the space before it is said for each of its choices, and
after it, for each, as `else {` needs none and `else if` one. `~` puts `line_space` there, and `/` puts `new_line`. In
`inline(...)`, `space` is `inline_space` and `new_line` is `inline_new_line`. After a `/`, they are `space_after_slash`
and `new_line_after_slash`, which start with a blank, so that `/` and a comment are not read as one.

```ebnf
space := ([ \t\r\n] | comment)+
line_space := [ \t]+
new_line := [ \t]* ([\r\n] | comment) ([ \t\r\n] | comment)*
inline_space := [ \t\r\n]+
inline_new_line := [ \t]* [\r\n] [ \t\r\n]*
space_after_slash := [ \t\r\n] ([ \t\r\n] | comment)*
new_line_after_slash := ([ \t]+ comment | [ \t]* [\r\n]) ([ \t\r\n] | comment)*
comment := "//" [^\r\n]* [\r\n]
end_comment := "//" [^\r\n]*
bom := "\u{FEFF}"
```

## Words, numbers, and texts

A word is a name unless it is one of the language's. The words below are the language's everywhere: a value or a line of
an effect starts with them, or goes on from them. The others, such as `record`, `test`, `key`, or `limit`, are words of a
form only where the form has them, and names everywhere else. A field is read after a dot, so it has any word for a name.

```ebnf
word := [A-Za-z_] [A-Za-z0-9_]*
name := word - keyword
field_name := word
keyword := "if" | "else" | "match" | "for" | "in" | "while" | "break" | "continue" | "return" | "let" | "var" | "as"
  | "is" | "not" | "and" | "or" | "true" | "false" | "none" | "some" | "anyone" | "history" | "presence" | "preview"
  | "pending" | "forgotten" | "declassify" | "allow" | "reject" | "drop" | "forget" | "after" | "stop" | "tell"
  | "expect"
qname = name ("." name)*
capital_name := [A-Z] [A-Za-z0-9_]*
record_name = (name ".")* capital_name
sized := "i8" | "i16" | "i32" | "i128" | "u8" | "u16" | "u32" | "u64" | "u128"
lower_word := [a-z] [a-z0-9_]*
lower_name := lower_word - keyword
module_path := lower_name ("." lower_name)*
view_path := (lower_name ".")* [A-Z] [A-Za-z0-9]*
digits := [0-9] ("_"? [0-9])*
int := digits | "0" [xX] [0-9a-fA-F] ("_"? [0-9a-fA-F])* | "0" [bB] [01] ("_"? [01])*
fraction := digits "." digits exponent? | digits exponent
exponent := [eE] [+\-]? digits
duration := int "." unit
unit := "ms" | "min" | "s" | "hour" | "hours" | "day" | "days" | "year" | "years"
size := int "." ("kib" | "mib")
```

A number is whole, `1_000`, `0xff`, or `0b1010`, or has a point or an exponent, `1.5`, `2.5e-3`; a `_` may stand between
two of its digits. A whole number where the form of the language asks for one, in a duration, a size, or a bound, is at
most what an `Int` holds, and one of a program is at most what a `u128` holds. The two `>` of `>>` stand side by side.

Three small letters after a value, on its line, are a currency: `5 eur`, `price usd`. `was` and `key` are not, as they
follow a value in a form.

```ebnf
three_letters := [a-z] [a-z] [a-z]
currency := three_letters - ("was" | "key" | "for" | "not" | "and" | "let" | "use" | "var")
```

A text is between double quotes, on one line, and a backslash writes `\n`, `\r`, `\t`, `\\`, `\"`, `\{`, and `\}`, and a character by its
number in Unicode, `\u{e9}`. A text that is a value may have holes, `"{n} left"`: each is an expression, whose texts are
written as any other, `"{names.join(", ")}"`, with holes of their own. A text that names something, a file, a test, or a
variable of the environment, has none. A pattern, `r"\d+"`, stands where a text does, on one line, and all of it is as it
is written: a backslash keeps a quote after it in the pattern.

A text between `"""` is on one line, or on the lines between the one that opens it and the one that closes it, and all of
it is as it is written, a quote, a backslash, and a brace too: its holes have two braces, `{{n}} left`. Of more quotes
together the last three close it, and of more braces together the last two open a hole. In a text that a test expects a
call to be refused with, `awaited`, a hole may hold a `_`, which is any text.

```ebnf
text := text_with(hole, long_hole) | pattern
awaited := text_with(hole_or_any, long_hole_or_any)
text_with(h, l) := "\"" (text_char | escape | h)* "\""
  | "\"\"\"" long_line(l) "\""* "\"\"\"" | "\"\"\"" [ \t]* "\n" (long_line(l) "\n")* [ \t]* "\"\"\""
long_line(l) := (long_marks ([^"{\n] | l))* long_marks
long_marks := "\""? "\""? ("{" "\"" "\""?)* "{"?
long_hole := "{{" inline_space? inline(full(text)) inline_space? "}}"
pattern := "r\"" ([^"\\\r\n] | "\\" [^\r\n])* "\""
hole := "{" inline_space? inline(full(text)) inline_space? "}"
hole_or_any := hole | "{" inline_space? "_" inline_space? "}"
long_hole_or_any := long_hole | "{{" inline_space? "_" inline_space? "}}"
plain := "\"" (text_char | escape)* "\"" | long_plain
long_plain := "\"\"\"" long_plain_line "\""* "\"\"\"" | "\"\"\"" [ \t]* "\n" (long_plain_line "\n")* [ \t]* "\"\"\""
long_plain_line := (long_marks [^"{\n])* long_marks
text_char := [^"\\{}\n]
escape := "\\" ([nrt\\"{}] | by_number)
by_number := "u{" hex hex? hex? hex? hex? hex? "}"
hex := [0-9a-fA-F]
```

## A module

A `.sky` file is a module: its declarations, each on a line of its own.

```ebnf
module := bom? space? (items space?)? end_comment?
items = item (/ item)*
item = "export"? declaration | "export"? import | use | test | bench | migrate | every | tenant | retired | invariant
  | log_keep | implement
declaration = shared | replica | record_declaration | enum | interface | view_declaration | message | pure | effect
  | flow | secret | gate | purpose | relation
import = "import" module_path imported?
imported = "as" name | "{" import_names "}"
import_names = import_name ("," import_name)* ","?
import_name = name ("as" name)?
use = "use" qname ("as" name | "{" import_names? "}")?
was = "was" qname ("," qname)*
purposes = "for" qname ("," qname)*
```

State, records, and what a window reads:

```ebnf
shared = "shared" name (":" type)? "=" value was?
replica = "replica" name "of" qname "=" value was?
record_declaration = "record" name kinds? ("of" qname)? was? "{" fields? "}"
fields = field(field_name) (/ field(field_name) | "," field(field_name) | field(unkept))* ","?
field(n) = (n | "personal" field_name "of" field_name) ":" type (~ field_clause)*
unkept := word - ("keep" | "for")
field_clause = "keep" duration | purposes
kinds = "[" kind_taken ("," kind_taken)* ","? "]"
kind_taken = name (":" qname ("+" qname)*)?
enum = "enum" name kinds? was? "{" (tag (","? tag)* ","?)? "}"
tag = name (~ "(" type ("," type)* ","? ")")?
interface = "interface" ~ name "{" asked_pure asked_pure* "}"
asked_pure = "pure" name self_parameters "->" type
implement = "implement" ~ qname "for" qname kinds? "{" given_pure* "}"
given_pure = "pure" name self_parameters "->" type purposes? block(text)
self_parameters = "(" "self" ("," parameter)* ","? ")"
view_declaration = "view" name "(" type ")" purposes? "{" view_body? "}"
view_body = allow_line (/ view_fields(after_allow) | "," view_fields(field_name) | view_fields(after_value))?
  | view_fields(first_field)
allow_line = "allow" value
view_fields(n) = view_field(n) (/ view_field(field_name) | "," view_field(field_name) | view_field(not_to))* ","?
view_field(n) = n | n ~ "to" name ("." name)? | n "=" qname "[" name "]" "." field_name
first_field := word - "allow"
after_allow := word - ("and" | "or" | "is" | "in" | "as")
not_to := word - "to"
after_value := name - (three_letters | "by" | "to")
message = "message" name "(" type ")" purposes? "{" message_body? "}"
message_body = allow_line (/ message_fields(after_allow) | "," message_fields(field_name) | message_fields(after_value))?
  | message_fields(first_field)
message_fields(n) = n (","? field_name)* ","?
flow = "flow" name "(" qname ("," name ":" type)* ","? ")" "as" qname ("limit" int)? ("from" "end")? flow_clause*
flow_clause = "where" value | "sort" field_name ("desc" | "asc")?
migrate = "migrate" qname int "->" int parameters? "{" (value | changed_fields)? "}"
changed_fields = record_field(text) next_field(text)* ","?
tenant = "tenant" ~ capital_name ("." name)* "members" qname
relation = "relation" ~ name "of" qname "in" qname "by" name ("across" "tenants")?
retired = "retired" ~ qname ("," qname)*
purpose = "purpose" ~ name plain
invariant = "invariant" ~ value
log_keep = "log" ~ "keep" duration
```

What runs:

```ebnf
pure = "pure" name kinds? parameters "->" type purposes? block(text)
effect = "effect" name parameters ("->" type)? effect_clause* was? statements
effect_clause = "locks" qname ("[" name "]")? | "reads" qname ("[" value "]")? | purposes | "outside" ~ "tenant" | "across" ~ "tenants"
  | "commits" size | "waits" duration | "steps" int
every = "every" duration ("at" time_of_day ("in" plain)?)? "{" qname arguments(text)? "}"
time_of_day := "\"" ([01] [0-9] | "2" [0-3]) ":" [0-5] [0-9] "\""
test = "test" plain (for_all | for_each)? statements
bench = "bench" plain for_each? statements
for_all = "for" "all" "(" tried ("," tried)* ","? ")" ("where" condition)?
for_each = "for" "each" "(" from_list ("," from_list)* ","? ")" ("where" condition)?
tried = item_name (":" type | "in" value)
from_list = item_name "in" value
type = qname ("[" type ("," type)* ","? "]")? | "(" type ("," type)+ ","? ")" | "pure" "(" type ("," type)* ","? ")" "->" type
parameters = "(" (parameter ("," parameter)* ","?)? ")"
parameter = (name | "personal" name "of" name) ":" ("secret" | type)
```

What a program reaches outside itself: a secret of the environment, a database, a model, or a service over HTTP, and
a gate that is called from outside with a signature.

```ebnf
secret = "secret" name "=" secret_source was?
secret_source = "env" "(" plain ")"
  | "connect" "(" memory_address ")"
  | ("postgres" | "mysql") "(" environment ")"
  | "sqlite" "(" (file_path | environment) ")"
  | "model" "(" plain ("," plain "," environment | "," environment)? ","? ")" (~ "keeps" "nothing")? (~ "waits" duration)?
  | "http" "(" plain ("," environment)? ","? ")" (~ "keeps" "nothing" | ~ "forget" forget_path)? (~ "waits" duration)? (~ "once" "by" header)?
environment = "env" "(" plain ")"
memory_address := "\"memory://" (text_char | escape)* "\""
file_path := "\"" (text_char | escape)+ "\""
forget_path := "\"/" path_char* "{" inline_space? "id" inline_space? "}" path_char* "\""
header := "\"" [A-Za-z0-9_-]+ "\""
path_char := [^"\\{}?#]
gate = "gate" name "secret" name "key" name ":" type ("keep" duration)? was? "{" (name parameters)* "}"
```

## Statements

The body of an effect, a test, or a bench is statements, each on a line of its own, or after another on its line when it
cannot be read as going on from it. A `return` with no value is the last of its line, since what followed it would be its
value.

```ebnf
statements = "{" (statements_on_line (/ statements_on_line)*)? "}"
statements_on_line = statement (~ statement_on_line)* (~ "return")? | "return"
statement = keyword_statement | for_statement | named_statement(statement_name, line_start(text))
statement_on_line = keyword_statement | named_statement(name_on_line, NOTHING)
keyword_statement = "allow" value
  | "reject" text
  | "forget" value
  | "return" ~ value
  | after
  | "stop" qname arguments(text)
  | "drop" path(statement_name)
  | "at" (duration | "once" | "(" value ")") statements
  | "measure" statements
  | "gate" ~ qname "key" plain statements
  | "queue" qname "full" statements
  | "let" let_name "=" (value | acting(name)) | "let" let_asked(text) "=" value "else" statements
  | if_statement
  | match_statement
  | "session" ~ name
  | "close" ~ "session" name
  | "database" ~ qname ("from" plain | plain)
  | answered
  | tell
  | "expect" (ends | value)
ends = ("done" "or")? ended ("or" ended)*
ended = "failure" ("forbidden" | "busy" | "quota" | "unavailable" | "too_few") | "reject" awaited
let_name = item_name | name ":" type
for_statement = "for" item_name "in" condition ("limit" int)? statements
named_statement(n, s) = path(n) "<-" value | n "=" value
  | starting(text, record(text), n, s) | acting(n)
acting(n) = n ("." name)* ~ arguments(text) "as" name ("in" postfix(text, record(text)))?
  (~ "?" step(text, record(text))*)?
answered = request ~ "->" ("nothing" | "status" ~ int | value)
request = name ("." name)+ ~ "(" (request_with ("," request_with)* ","?)? ")"
request_with = "_" | value
after = "after" (duration | "(" value ")") qname arguments(text) ("in" postfix(text, record(text)))?
  ("key" starting(text, record(text), statement_name, text))?
  ("then" qname arguments(text))?
  ("else" ("nothing" | qname arguments(text)))?
if_statement = "if" condition statements ("else" (if_statement | statements))?
match_statement = "match" condition cases(text, statement_name, statement_case)
statement_case(t) = statements | statement | "return"
tell = "tell" "go" qname arguments(text)? ("in" postfix(text, record(text)))?
  | "tell" ("back" | name) (~ plain)? (~ arguments(text))?
path(n) = n path_step* | ("key" | "then" | "session" | "close" | "gate") ("." field_name path_step*)?
path_step = "." field_name | ~ "[" value "]"
```

A line that is a value, the result of an effect or a call on a line of its own, does not start with `-` or `if`, which
would be read as going on from the line before (a `-` that touches what follows it is a mistake there, `spaced_minus`),
nor with a word that starts a line of its own: `at`, `queue`, `database`, `locks`, `session`, `close`, `gate`, and the
`key` and `then` of an `after`. `starting` is such a value, and `leading` its first operand; it is also what follows the
`key` of an `after` and a `when`, so that `key (...)` is not read as a call; in an `s-for`, nothing is a call there, and
any value follows `key`. What a call is given, and the `[` of what is read by a key, start on the line of what they
follow, so a `(` or a `[` that starts a line, `line_start`, starts a value of its own: a tuple, a list, or a map. One
after another on its line does not start with a text, which `tell` would take, nor with a `(` or a `[`, nor with three
small letters, which would be a currency, nor is it a `for`. A call made as someone, `place(x) as anna in acme`, is the
whole of its line, or of a `let`, with the `?` that reads what it gave, `place(x) as anna?`.

```ebnf
line_start(t) = t | bracketed(t)
statement_name := name - ("at" | "queue" | "database" | "locks" | "key" | "then" | "session" | "close" | "gate")
name_on_line := statement_name - three_letters
starting(t, r, n, s) = range(t, r, leading(t, r, n, s))
leading(t, r, n, s) = "not" unary(t, r) | "~" unary(t, r) | prefixed(t, r) | number(t, r)
  | leading_atom(t, r, n, s) step(t, r)*
leading_atom(t, r, n, s) = s | literal(t, r) | r | n | "history" | "presence" | call(t)
  | "history" "." "of" ~ "(" request ","? ")"
```

## Lines that give a value

The braces of a pure hold lines, and so do those of a function, of a branch of an `if`, and of a case. A line stands on
a line of its own, or after another on its line when it cannot be read as going on from it, `on_line`; nothing stands
after a value on its line. A line starts neither with a `-` nor with a `|` that a space follows, which go on from the
line before, nor with a word of a test, `session`, `close`, or `gate`; the first of a block may, `first_line`. An `if` that starts a line needs no `else`. One that has it goes on as any value does, and so
does a `match`: what goes on is the whole of it, though `else_line` writes the rest after its last block.

```ebnf
block(t) = "{" lines(t) "}"
maybe_block(t) = "{" lines(t)? "}"
lines(t) = first_line(t, on_line(t)) (/ next_line(t))*
first_line(t, m) = function(t, record(t))
  | range(t, record(t), operand(t, record(t)))
  | line(t, name, for_line(t), m)
next_line(t) = (bar_name | "|(" part_name ("," part_name)+ ","? ")" | bar_record part_fields) after_given(t, record(t))
  | starting(t, record(t), line_name, line_start(t))
  | line(t, line_name, for_line(t), on_line(t))
on_line(t) = starting(t, record(t), line_name_on_line, NOTHING)
  | line(t, line_name_on_line, NOTHING, on_line(t))
line(t, n, f, m) = range(t, record(t), match_expression(t)) | if_line(t, m) | "return"
  | (n "=" full(t) | "let" let_name "=" full(t) | "let" let_asked(t) "=" full(t) "else" maybe_block(t) | "var" name (":" type)? "=" full(t) | "return" ~ full(t)
  | "while" expr(t, NOTHING) maybe_block(t) | "break" | "continue" | f) (~ m)?
for_line(t) = "for" item_name "in" expr(t, NOTHING) maybe_block(t)
if_line(t, m) = "if" expr(t, NOTHING) maybe_block(t) ("else" else_line(t, m) | ~ m)?
else_line(t, m) = range(t, record(t), maybe_block(t)) | if_line(t, m)
line_name := name - ("session" | "close" | "gate")
line_name_on_line := line_name - three_letters
bar_name := "|" name
bar_record := "|" (name ".")* capital_name
```

## Expressions

An expression is written with what makes its texts, `t`, and with `r`, a record, or `NOTHING` where a brace that follows
opens a block, as in the condition of an `if`. In brackets and in the arguments of a call, a record is a record again. Its operators are written
with its first operand, `u`, which is `unary`, or less where a line starts with it. A function goes as far as an
expression does, so it is a whole expression, and an operand only in parentheses. What a `not` turns is all that is
compared after it, `not a == b` the opposite of `a == b`, which these rules, that say only what is written, do not show.

```ebnf
value = full(text)
condition = expr(text, NOTHING)
full(t) = expr(t, record(t))
expr(t, r) = function(t, r) | range(t, r, unary(t, r))
range(t, r, u) = or(t, r, u) (~ ".." or(t, r, unary(t, r)))?
or(t, r, u) = and(t, r, u) ("or" and(t, r, unary(t, r)))*
and(t, r, u) = compare(t, r, u) ("and" compare(t, r, unary(t, r)))*
compare(t, r, u) = bits_or(t, r, u) (("==" | "!=" | "<=" | ">=" | "<" | ">") bits_or(t, r, unary(t, r))
  | "is" asked(t)
  | "in" member(t, r) ("as" (qname | "(" qname ("," qname)* ","? ")"))?)*
bits_or(t, r, u) = bits_xor(t, r, u) (~ "|" bits_xor(t, r, unary(t, r))
  | / spaced_bar bits_xor(t, r, unary(t, r)))*
bits_xor(t, r, u) = bits_and(t, r, u) ("^" bits_and(t, r, unary(t, r)))*
bits_and(t, r, u) = shift(t, r, u) ("&" shift(t, r, unary(t, r)))*
shift(t, r, u) = sum(t, r, u) (("<<" | ">>") sum(t, r, unary(t, r)))*
sum(t, r, u) = product(t, r, u) ("+" product(t, r, unary(t, r)) | ~ "-" product(t, r, unary(t, r))
  | / spaced_minus product(t, r, unary(t, r)))*
product(t, r, u) = u (("*" | "/" | "%") unary(t, r))*
spaced_bar := "|" [ \t\r\n]
spaced_minus := "-" [ \t\r\n]
unary(t, r) = operand(t, r) | if_expression(t) | match_expression(t)
operand(t, r) = "not" unary(t, r) | "-" unary(t, r) | "~" unary(t, r) | prefixed(t, r) | postfix(t, r)
prefixed(t, r) = "forgotten" unary(t, r)
  | "preview" qname arguments(t)?
  | "refusal" ~ qname (~ given_first(t))?
  | "pending" qname (~ given_first(t))?
  | "declassify" "(" expr(t, r) ("," int)? ","? ")"
member(t, r) = (name | "history" | "presence") ("." name | ~ "[" expr(t, r) "]")* "." name
  | "(" member(t, record(t)) ")"
function(t, r) = "|" item_name after_given(t, r)
after_given(t, r) = (":" type)? ("," item_name (":" type)?)* "|" (block(t) | expr(t, r))
if_expression(t) = "if" expr(t, NOTHING) block(t) "else" (if_expression(t) | block(t))
match_expression(t) = "match" expr(t, NOTHING) cases(t, name, value_case)
value_case(t) = maybe_block(t) | first_line(t, NOTHING)
postfix(t, r) = number(t, r) | atom(t, r) step(t, r)*
step(t, r) = "." field_name
  | "." place
  | "." name ~ arguments(t) (~ "for" name)?
  | "." ("query" | "one" | "get" | "post" | "ask" | "read") "[" ((name ".")* capital_name ("[" type ("," type)* ","? "]")? | sized | "(" type ("," type)+ ","? ")") "]" ~ arguments(t)
    (~ "for" name)?
  | ~ "[" expr(t, r) "]"
  | ~ currency
  | ~ "?"
atom(t, r) = t | literal(t, r) | r | name | "history" | "presence" | call(t) | bracketed(t)
  | "history" "." "of" ~ "(" request ","? ")"
bracketed(t) = "[" (full(t) ("," full(t))* ","? | entry(t) ("," entry(t))* ","? | ":")? "]"
  | "(" full(t) (("," full(t))+ ","?)? ")"
entry(t) = full(t) ":" full(t)
place := digits ("." digits)?
number(t, r) = int (~ currency step(t, r)* | ~ "[" expr(t, r) "]" step(t, r)* | after_int(t, r) step(t, r)*)?
  | duration step(t, r)* | fraction (~ "[" expr(t, r) "]" step(t, r)* | after_int(t, r) step(t, r)*)?
after_int(t, r) = "." name | "." (name - unit) ~ arguments(t) (~ "for" name)?
literal(t, r) = "true" | "false" | "anyone" | "none" | "some" "(" expr(t, r) ")"
record(t) = record_name "{" (".." full(t) next_field(t)+ ","? | record_field(t) next_field(t)* ","?)? "}"
next_field(t) = / record_field(t) | "," record_field(t)
record_field(t) = field_name ":" full(t)
arguments(t) = "(" (full(t) ("," full(t))* ","?)? ")"
given_first(t) = "(" full(t) ("," full(t))* ","? ")"
call(t) = name ~ arguments(t)
```

A shape says what a value holds, and names it. Where a name is given to what is there whatever it is, in a `let`, a
`for`, an `s-for`, and a function, it is one that always holds, `item_name`: a tuple or a record of names,
`(id, Order { total, by: (name, _) })`. That of a `let` with an `else`, `let_asked`, may not hold. After `is`, it is one that may not hold, or more with a `|` between two on
the line, and a record is there between parentheses, as its braces would open a block.

```ebnf
item_name = name | "(" part_name ("," part_name)+ ","? ")" | record_name part_fields
part_name = lower_part | "(" part_name ("," part_name)+ ","? ")" | record_name part_fields
lower_part := ([a-z_] [A-Za-z0-9_]*) - (keyword | "ok" | "err")
part_fields = "{" (part_field ("," part_field)* ","?)? "}"
part_field = name | field_name ":" part_name
let_asked(t) = "none" | "some" | ("some" | "ok" | "err") ~ "(" shape(t, name) ")"
  | (name ".")* capital_name ~ "(" shape(t, name) ("," shape(t, name))* ","? ")"
  | "(" shape(t, name) ("," shape(t, name))+ ","? ")"
  | record_name "{" (shape_field(t) ("," shape_field(t))* ","?)? "}"
asked(t) = asking(t) (~ "|" (asking(t) | value_shape(t)))* | value_shape(t) (~ "|" (asking(t) | value_shape(t)))+
asking(t) = "none" | ("some" | "ok" | "err") (~ "(" shape(t, name) ")")?
  | (name ".")* capital_name (~ "(" shape(t, name) ("," shape(t, name))* ","? ")")?
  | "(" shape(t, name) (("," shape(t, name))+ ","?)? ")"
shape(t, n) = one_shape(t, n) ("|" one_shape(t, name))*
one_shape(t, n) = asking(t) | n | value_shape(t) | record_name "{" (shape_field(t) ("," shape_field(t))* ","?)? "}"
shape_field(t) = name | field_name ":" shape(t, name)
value_shape(t) = "true" | "false" | t | signed_int (~ currency)? | signed_duration | signed_fraction
signed_int := "-"? int
signed_duration := "-"? duration
signed_fraction := "-"? fraction
```

A `match`, an expression or a statement, holds its cases between its braces, a line or a comma between two. A case is a
shape, a condition that it asks as well, and what it gives, or does. The name `n` of a shape is the one of what holds
the `match`: in a statement, a line does not start with the words that `statement_name` leaves out.

```ebnf
cases(t, n, c) = "{" case(t, n, c) (/ case(t, n, c) | "," case(t, n, c))* ","? "}"
case(t, n, c) = shape(t, n) ("if" full(t))? "->" c(t)
```

How tightly each operator binds, from the loosest; the operators of a line are read from the left. The `..` of a range
binds less than all of them.

| Operators | Binds |
| --- | --- |
| `or` | 1 |
| `and` | 2 |
| `==` `!=` `<` `>` `<=` `>=` `is` `in` | 3 |
| `\|` | 4 |
| `^` | 5 |
| `&` | 6 |
| `<<` `>>` | 7 |
| `+` `-` | 8 |
| `*` `/` `%` | 9 |

## A view

A `.skyview` file is a screen or a component: its setup, the Skelpy it reads besides its markup, and its template, in
either order, each once. `<skelpy setup screen>` makes a screen, `home` the one that opens at `/`, and
`<skelpy setup>` a component.

```ebnf
view := bom? view_space? (setup view_space? template(slot) | screen_setup view_space? template(NOTHING)
  | template(slot) view_space? setup | template(NOTHING) view_space? screen_setup) view_space?
view_space := ([ \t\r\n] | html_comment)+
html_comment := "<!--" (([^->] | "-" [^->]) ([^-] | "-" [^-])*)? "-->"
setup := "<skelpy" markup_space "setup" markup_space? ">" space? (component_items space?)? "</skelpy>"
screen_setup := "<skelpy" markup_space "setup" markup_space "screen" (markup_space "home")? markup_space? ">" space?
  (screen_items space?)? "</skelpy>"
markup_space := [ \t\r\n]+
component_items = component_item (/ component_item)*
component_item = setup_item | "props" parameters
screen_items = screen_item (/ screen_item)*
screen_item = setup_item | "params" parameters | "outside" ~ "tenant" | "allow" value | was
  | "local" name (":" type)? "=" value | "presence" name (":" type)? "=" value "across"?
setup_item = "import" (module_path - ("widget" | "widget."...) | view_path) imported? | widget | use | pure
  | "own" name (":" type)? "=" value
  | "derived" name (":" type)? "=" value | "asset" name "=" plain | ("style" | "font") plain | "texts" plain ("," plain)*
widget = "import" "widget" capital_name "from" script_path ("{" (widget_part (","? widget_part)* ","?)? "}")?
widget_part = "on" name parameters? | (name - "on") ":" type
script_path := "\"" (text_char | escape)* ".js\""
```

The template holds one element, the root, and blank space and comments around it. An element is of HTML or SVG, a
component a view imports, or, in a component, a slot. `s-if`, `s-else-if`, and `s-else` make one choice of the
elements that stand side by side, with only blank space and comments between them.

```ebnf
template(s) := "<template" markup_space? ">" view_space? element(s, attributes) view_space? "</template" markup_space?
  ">"
content(s) := piece(s)*
piece(s) := markup_char | entity | text_hole | html_comment | element(s, attributes) | s | choice(s)
choice(s) := element(s, with_if) (view_space? element(s, with_else_if))* (view_space? element(s, with_else))?
element(s, c) := html_element(s, c) | void_element(c) | component(s, c)
html_element(s, c) := "<" html_tag c(html_attribute) markup_space? ("/>"
  | ">" content(s) "</" html_tag markup_space? ">")
  | "<" field_tag c(field_attribute) markup_space? ("/>" | ">" content(s) "</" field_tag markup_space? ">")
void_element(c) := "<" void_tag c(html_attribute) markup_space? ("/>" | ">")
  | "<input" c(field_attribute) markup_space? ("/>" | ">")
component(s, c) := "<" component_tag c(component_attribute) markup_space? ("/>"
  | ">" (piece(s) | slot_given(s))* "</" component_tag markup_space? ">")
slot_given(s) := "<template" markup_space "#" word markup_space? ">" content(s) "</template" markup_space? ">"
slot := "<slot" (markup_space "name=" ("\"" [^"]* "\"" | "'" [^']* "'"))? markup_space?
  ("/>" | ">" content(slot) "</slot" markup_space? ">")
attributes(a) := (markup_space a)*
with_if(a) := (markup_space a)* markup_space if_attribute (markup_space a)*
with_else_if(a) := (markup_space a)* markup_space else_if_attribute (markup_space a)*
with_else(a) := (markup_space a)* markup_space "s-else" (markup_space a)*
html_tag := ([a-z] [A-Za-z0-9-]*) - ("script" | "style" | "iframe" | "object" | "embed" | "base" | "meta" | "link"
  | "frame" | "frameset" | "applet" | "portal" | "slot" | "template" | "area" | "br" | "col" | "hr" | "img" | "input"
  | "source" | "track" | "wbr" | "textarea" | "select")
void_tag := "area" | "br" | "col" | "hr" | "img" | "source" | "track" | "wbr"
field_tag := "textarea" | "select"
component_tag := [A-Z] [A-Za-z0-9]*
```

A text of the template is its characters, the characters HTML names, and holes, each an expression between braces;
a text in a hole, and a pattern, is between single quotes or double quotes, and its own holes are as that one.

```ebnf
markup_char := [^<{}&]
entity := "&" (("amp" | "lt" | "gt" | "quot" | "apos" | "nbsp" | "lbrace" | "rbrace") ";" | "#" [0-9]+ ";"
  | "#x" [0-9a-fA-F]+ ";" | [A-Za-z]* [^A-Za-z;#<{}&"'])
text_hole := "{" inline_space? inline(full(view_text)) inline_space? "}"
view_text := "'" ([^'\\{}\n] | escape | "\\'" | text_hole)* "'" | "\"" (text_char | escape | text_hole)* "\""
  | "r'" ([^'\\\r\n] | "\\" [^\r\n])* "'" | pattern
```

An attribute's value is between double quotes or single quotes. One that is Skelpy writes its texts between the other
quotes, those in their holes too: `@click="name = 'Ada'"`.

```ebnf
single_quoted := "'" ([^'"\\{}] | "\\" ([nrt'\\{}] | by_number)
  | "{" inline_space? inline(full(single_quoted)) inline_space? "}")* "'" | "r'" ([^'"\\\r\n] | "\\" [^"\r\n])* "'"
double_quoted := "\"" ([^"'\\{}] | escape | "{" inline_space? inline(full(double_quoted)) inline_space? "}")* "\""
  | "r\"" ([^"'\\\r\n] | "\\" [^'\r\n])* "\""
dq_value(v) := "\"" v(single_quoted) "\""
sq_value(v) := "'" v(double_quoted) "'"
code(t) := inline_space? inline(full(t)) inline_space?
code_condition(t) := inline_space? inline(expr(t, NOTHING)) inline_space?
code_for(t) := inline_space? inline(for_head(t)) inline_space?
code_event(t) := inline_space? inline(event(t)) inline_space?
code_action(t) := inline_space? inline(action(t)) inline_space?
if_attribute := "s-if=" (dq_value(code_condition) | sq_value(code_condition))
else_if_attribute := "s-else-if=" (dq_value(code_condition) | sq_value(code_condition))
html_attribute := "s-for=" (dq_value(code_for) | sq_value(code_for))
  | "@" event_name "=" (dq_value(code_event) | sq_value(code_event))
  | "s-scroll=" ("\"" [ \t\r\n]* [^" \t\r\n] [^"]* "\"" | "'" [ \t\r\n]* [^' \t\r\n] [^']* "'")
  | "s-form"
  | bound_attribute
  | plain_attribute
component_attribute := "s-for=" (dq_value(code_for) | sq_value(code_for))
  | ":" word "=" (dq_value(code) | sq_value(code))
  | "@" word "=" (dq_value(code_action) | sq_value(code_action))
  | plain_attribute
bound_attribute := ":" attribute_name "=" (dq_value(code) | sq_value(code))
plain_attribute := attribute_name "=" ("\"" attribute_text_dq "\"" | "'" attribute_text_sq "'")
  | attribute_name - "when"
attribute_word := [A-Za-z] [A-Za-z0-9-]* (":" [A-Za-z] [A-Za-z0-9-]*)?
attribute_name := attribute_word - ("on"... | "On"... | "oN"... | "ON"... | "v-"... | "s-"... | "srcdoc")
attribute_text_dq := ([^"{}&] | entity | "{" inline_space? inline(full(single_quoted)) inline_space? "}")*
attribute_text_sq := ([^'{}&] | entity | "{" inline_space? inline(full(double_quoted)) inline_space? "}")*
field_attribute := html_attribute
  | "s-model=" ("\"" model_name "\"" | "'" model_name "'")
  | "@input=" (dq_value(code_event) | sq_value(code_event)) markup_space live_attribute
  | live_attribute markup_space "@input=" (dq_value(code_event) | sq_value(code_event))
live_attribute := "s-live=" ("\"" live "\"" | "'" live "'")
event_name := "click" | "submit" | "input" | "change" | "enter" | "cancel"
model_name := [ \t\r\n]* [a-z_] [A-Za-z0-9_]* ("." [a-z_] [A-Za-z0-9_]*)* [ \t\r\n]*
live := [ \t\r\n]* [0-9]+ "." ("ms" | "s") [ \t\r\n]*
for_head(t) = item_name "in" full(t) ("key" full(t))?
event(t) = action(t) ("when" starting(t, NOTHING, statement_name, t))?
action(t) = "back" ("(" ")")?
  | "go" qname arguments(t)? ("in" postfix(t, record(t)))?
  | name "=" full(t)
  | qname arguments(t)
  | lower_name
```

## An icon

An `.svg` file of a program's `icons` folder is a component with no props, whose root is its `<svg>`.

```ebnf
icon := bom? (view_space | "<?" [^>]* ">" | "<!" ("DOCTYPE" | "doctype") [^>]* ">")* "<svg"
  attributes(html_attribute) markup_space? ("/>" | ">" content(NOTHING) "</svg" markup_space? ">") view_space?
```

## What the grammar does not hold

Each of these rules is held by the compiler, and no grammar of this kind holds it: it asks for a name to be the same as
another, a part to be said at most once in any order, or a count. A text the grammar takes that breaks one of them is
refused, with the mistake that says which.

| Rule | Says |
| --- | --- |
| `end-tag` | An end tag names the element it closes: `<div>` ... `</div>` |
| `once` | A part said once of what holds it is said once: an attribute of an element, a slot given to a component, and `allow`, `was`, `params`, `props`, `outside tenant`, and `texts` of a view, `where` and `sort` of a flow, `keep` and `for` of a field, `for`, `steps`, and where an effect runs among the organisations |
| `int` | A whole number is at most 340282366920938463463374607431768211455, the largest a `u128` holds, and where the form of the language asks for one at most 9223372036854775807, the largest an `Int` holds |
| `order` | No character changes the order a line is shown in, U+202A to U+202E and U+2066 to U+2069 |
| `name` | A name is said once in a shape, between the bars of a function, but for `_`, which names nothing, and not in one of the shapes that `\|` parts; where a shape names the parts of what is there, no `is some(name)` inside names another as a part is named, and no line there changes the part |
| `shape` | A field is said once in the shape of a record, a text there has no hole, and what `is` asks is not a value alone nor what always holds: `is (3)` is `== 3`, and `is (a, _)` asks nothing |
| `let-else` | The lines of the `else` of a `let` end by leaving those around them, its shape is not one that always holds, it is no line of a test or a bench, and no case of a `match` that is one line |
| `return` | A `return` is a line of an effect or of a pure, and not of a test or a bench, which goes through all of its lines |
| `limit` | A `for` of an effect says its `limit`, and one of a test or a bench, which goes over the whole list, has none |
| `after-question` | What follows a `?` on its line is not the start of a value, `a ? b`, but the `[` that touches it, `rows[0]?[1]`, nor the `as` of the call before it: a statement after it starts a line of its own |
| `two-minuses` | A line does not end with `--`: what the second turns the sign of is on its line |
| `depth` | An expression, or a block, is nested at most 200 deep, and a text in the holes of others at most 50 |
| `address` | The address of a model or a service is one of HTTPS, or of HTTP on this machine, with no password, no `?`, and no `#`, and a model is named; or it is `memory://` and the secret's name, and a model is not named |
| `header` | The header a service knows a post by, `once by "Idempotency-Key"`, is a name of HTTP, and none that Skelpy writes itself |
| `character` | A character HTML writes by its number, `&#...;`, is a character, and so is one of a text, `\u{...}` |
| `on-its-line` | A hole of a text between `"` is on the line of that text |
| `margin` | What is before the `"""` that closes a text of several lines is before each line of it too, but for one of spaces alone |
| `pattern` | A name `r` right before a text, with nothing between them, is the start of a pattern, and not a name |
| `link` | An address of an attribute, `href` or `src`, is of the web, `mailto:`, or a path, and an animation of SVG does not set one |
| `setup-end` | The setup of a view holds no `</skelpy>` before its end |
