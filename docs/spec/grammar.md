# The grammar

Status: a specification, held by the tests and the conformance suite ([foundation roadmap](../foundation-roadmap.md),
step A4). This file is the one place the grammar of Skelpy is written. The grammars published for constrained decoding
are made from it: [`skelpy.gbnf`](grammar/skelpy.gbnf), [`view.gbnf`](grammar/view.gbnf), and
[`icon.gbnf`](grammar/icon.gbnf) for llama.cpp, one for each kind of file, and [`skelpy.lark`](grammar/skelpy.lark) for
Lark, whose start symbols are `module`, `view`, and `icon`. `cargo run -p skelpy-grammar` writes them, and its tests say when
they are not what this file makes: they read each one back and find in it, rule by rule, what this file makes. CI has
Lark, and llama.cpp's own reader of GBNF, `test-gbnf-validator`, built from a release named in the workflow, read the
files of the programs of the conformance suite with the published grammars, from the smallest, each with the GBNF of
its kind, and take what this grammar takes; the check fails when Lark has not read them all in five minutes, where it
takes about one, or llama.cpp in ten. In Lark, a rule of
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

A word is a name unless it is one of the language's. The words below are the language's everywhere; others, such as
`key`, `limit`, `where`, or `tenant`, are words of a form only where the form has them, and names everywhere else.

```ebnf
word := [A-Za-z_] [A-Za-z0-9_]*
name := word - keyword
keyword := "shared" | "local" | "presence" | "secret" | "pure" | "effect" | "view" | "message" | "screen" | "sees"
  | "flow" | "if" | "else" | "for" | "in" | "preview" | "tell" | "live" | "test" | "expect" | "history" | "session"
  | "close" | "as" | "not" | "and" | "or" | "true" | "false" | "allow" | "anyone" | "reject" | "record" | "let"
  | "drop" | "export" | "use" | "component" | "forgotten" | "failure" | "enum" | "migrate" | "personal" | "none"
  | "some" | "is" | "after" | "stop" | "every" | "gate" | "forget" | "declassify" | "replica" | "go" | "back"
  | "pending" | "match"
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
currency := three_letters - ("was" | "key" | "for" | "not" | "and" | "let" | "use")
```

A text is between double quotes, and a backslash writes `\n`, `\t`, `\\`, `\"`, `\{`, and `\}`. A text that is a value
may have holes, `"{n} left"`: each is an expression, and a text inside a hole has its quotes written `\"`. A text that
names something, a file, a test, or a variable of the environment, has none.

```ebnf
text := "\"" (text_char | escape | hole)* "\""
hole := "{" inline_space? inline(full(hole_text)) inline_space? "}"
hole_text := "\\\"" (text_char | "\\" [nt])* "\\\""
plain := "\"" (text_char | escape)* "\""
text_char := [^"\\{}]
escape := "\\" [nt\\"{}]
```

## A module

A `.sky` file is a module: its declarations, each on a line of its own.

```ebnf
module := bom? space? (items space?)? end_comment?
items = item (/ item)*
item = "export"? declaration | "export"? import | use | test | migrate | every | tenant | relation | retired
  | invariant | log_keep
declaration = shared | replica | record_declaration | enum | view_declaration | message | pure | effect | flow | secret
  | gate | purpose
import = "import" module_path imported?
imported = "as" name | "{" import_names "}"
import_names = import_name ("," import_name)*
import_name = name ("as" name)?
use = "use" qname ("as" name | "{" import_names? "}")?
was = "was" qname ("," qname)*
purposes = "for" qname ("," qname)*
```

State, records, and what a window reads:

```ebnf
shared = "shared" name (":" type)? "=" value was?
replica = "replica" name "of" qname "=" value was?
record_declaration = "record" name ("of" qname)? was? "{" fields? "}"
fields = field(name) (/ field(name) | "," field(name) | field(unkept))* ","?
field(n) = (n | "personal" name "of" name) ":" type (~ field_clause)*
unkept := name - "keep"
field_clause = "keep" duration | purposes
enum = "enum" name was? "{" (name (","? name)* ","?)? "}"
view_declaration = "view" name "(" qname ")" purposes? "{" view_body? "}"
view_body = allow_line (/ view_fields(name) | "," view_fields(name) | view_fields(after_value))? | view_fields(name)
allow_line = "allow" value
view_fields(n) = view_field(n) (/ view_field(name) | "," view_field(name) | view_field(not_to))* ","?
view_field(n) = n | n ~ "to" name ("." name)? | n "=" qname "[" name "]" "." name
not_to := name - "to"
after_value := not_to - (three_letters | "by")
message = "message" name "(" qname ")" purposes? "{" message_body? "}"
message_body = allow_line (/ message_fields(name) | "," message_fields(name) | message_fields(after_value))?
  | message_fields(name)
message_fields(n) = n (","? name)* ","?
flow = "flow" name "(" qname ("," name ":" type)* ")" "as" qname ("limit" int)? ("from" "end")? flow_clause*
flow_clause = "where" value | "sort" name ("desc" | "asc")?
migrate = "migrate" qname int "->" int parameters? "{" value "}"
tenant = "tenant" ~ capital_name ("." name)* "members" qname
relation = "relation" ~ name "of" qname "in" qname "by" name ("across" "tenants")?
retired = "retired" ~ qname ("," qname)*
purpose = "purpose" ~ name plain
invariant = "invariant" ~ value
log_keep = "log" ~ "keep" duration
```

What runs:

```ebnf
pure = "pure" name parameters "->" type purposes? "{" value "}"
effect = "effect" name parameters ("->" type)? effect_clause* was? statements
effect_clause = "locks" qname ("[" name "]")? | "reads" qname ("[" value "]")? | purposes | "outside" "tenant" | "across" "tenants"
  | "commits" size | "waits" duration
every = "every" duration ("at" time_of_day ("in" plain)?)? "{" qname arguments(text)? "}"
time_of_day := "\"" ([01] [0-9] | "2" [0-3]) ":" [0-5] [0-9] "\""
test = "test" plain statements
type = qname ("[" type ("," type)* "]")? | "(" type ("," type)+ ")"
parameters = "(" (parameter ("," parameter)*)? ")"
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
  | "model" "(" plain ("," plain "," environment | "," environment)? ")" (~ "keeps" "nothing")? (~ "waits" duration)?
  | "http" "(" plain ("," environment)? ")" (~ "keeps" "nothing" | ~ "forget" forget_path)? (~ "waits" duration)?
environment = "env" "(" plain ")"
memory_address := "\"memory://" (text_char | escape)* "\""
file_path := "\"" (text_char | escape)+ "\""
forget_path := "\"/" path_char* "{" inline_space? "id" inline_space? "}" path_char* "\""
path_char := [^"\\{}?#]
gate = "gate" name "secret" name "key" name ":" type ("keep" duration)? was? "{" (name parameters)* "}"
```

## Statements

The body of an effect or of a test is statements, each on a line of its own, or after another on its line when it
cannot be read as going on from it.

```ebnf
statements = "{" (statement (/ statement | ~ statement_on_line)*)? "}"
statement = keyword_statement | for_statement | named_statement(statement_name, line_start)
statement_on_line = keyword_statement | named_statement(name_on_line, NOTHING)
keyword_statement = "allow" value
  | "reject" text
  | "forget" value
  | after
  | "stop" qname arguments(text)
  | "drop" path(statement_name)
  | "at" duration statements
  | "gate" name "key" plain statements
  | "queue" name "full" statements
  | "let" item_name "=" (value | acting(name))
  | if_statement
  | match_statement
  | "session" name
  | "close" "session" name
  | "database" ~ qname ("from" plain | plain)
  | tell
  | "expect" ("failure" qname | "reject" plain | value)
item_name = name | "(" name ("," name)+ ")"
for_statement = "for" item_name "in" condition "limit" int statements
named_statement(n, s) = path(n) "<-" value | n "=" value | leading(text, record(text), bare_aggregate(text), n, s)
  | acting(n)
acting(n) = n ("." name)* ~ arguments(text) "as" name ("in" postfix(text, record(text), bare_aggregate(text)))?
after = "after" (duration | "(" value ")") qname arguments(text) ("in" postfix(text, record(text), bare_aggregate(text)))?
  ("key" leading(text, record(text), bare_aggregate(text), statement_name, text))? ("then" qname arguments(text))?
  ("else" qname arguments(text))?
if_statement = "if" condition statements ("else" (if_statement | statements))?
match_statement = "match" condition cases(text, statement_name, statement_case)
statement_case(t) = statements | statement
tell = "tell" "go" qname arguments(text)? ("in" postfix(text, record(text), bare_aggregate(text)))?
  | "tell" ("back" | name) (~ plain)? (~ arguments(text))?
path(n) = n path_step* | ("key" | "then") ("." name path_step*)?
path_step = "." name | ~ "[" value "]"
```

A line that is a value, the result of an effect or a call on a line of its own, does not start with `-` or `if`, which
would be read as going on from the line before (a `-` that touches what
follows it is a mistake there, `spaced_minus`), nor with a word that starts a line of its own: `at`,
`queue`, `database`, `locks`, and the `key` and `then` of an `after`. `leading` is such a value; it is also what
follows `key` and `when`, so that `key (...)` is not read as a call. What a call is given, and the `[` of what is read
by a key, start on the line of what they follow, so a `(` or a `[` that starts a line, `line_start`, starts a value of
its own: a tuple, a list, or a map. One after another on its line does not start with
a text, which `tell` would take, nor with a `(` or a `[`, nor with three small letters, which would be a currency, nor with `by`, nor is it a
`for`. A call made as someone, `place(x) as anna in acme`, is the whole of its line, or of a `let`.

```ebnf
line_start = text | bracketed(text)
statement_name := name - ("at" | "queue" | "database" | "locks" | "key" | "then")
name_on_line := statement_name - (three_letters | "by")
leading(t, r, a, n, s) = leading_and(t, r, a, n, s) ("or" and(t, r, a))*
leading_and(t, r, a, n, s) = leading_compare(t, r, a, n, s) ("and" compare(t, r, a))*
leading_compare(t, r, a, n, s) = leading_bits(t, r, a, n, s) compare_tail(t, r, a)*
leading_bits(t, r, a, n, s) = leading_xor(t, r, a, n, s) ("|" bits_xor(t, r, a))*
leading_xor(t, r, a, n, s) = leading_both(t, r, a, n, s) ("^" bits_and(t, r, a))*
leading_both(t, r, a, n, s) = leading_shift(t, r, a, n, s) ("&" shift(t, r, a))*
leading_shift(t, r, a, n, s) = leading_sum(t, r, a, n, s) (("<<" | ">>") sum(t, r, a))*
leading_sum(t, r, a, n, s) = leading_product(t, r, a, n, s) ("+" product(t, r, a) | ~ "-" product(t, r, a)
  | / spaced_minus product(t, r, a))*
leading_product(t, r, a, n, s) = leading_unary(t, r, a, n, s) (("*" | "/" | "%") unary(t, r, a))*
leading_unary(t, r, a, n, s) = "not" unary(t, r, a) | "~" unary(t, r, a) | prefixed(t, r, a) | number(t, r, a)
  | leading_atom(t, r, a, n, s) step(t, r, a)*
leading_atom(t, r, a, n, s) = s | literal(t, r, a) | r | n | "history" | "presence" | call(t, r, a) | a
  | aggregate(t, r, a)
```

## Expressions

An expression is written with what makes its texts, `t`; with `r`, a record, or `NOTHING` where a brace that follows
opens a block, as in the condition of an `if`; and with `a`, a call of `sum` and its kin without its block, or
`NOTHING` there too. In brackets and in the arguments of a call, a record is a record again.

```ebnf
value = full(text)
condition = expr(text, NOTHING, NOTHING)
full(t) = expr(t, record(t), bare_aggregate(t))
expr(t, r, a) = or(t, r, a)
or(t, r, a) = and(t, r, a) ("or" and(t, r, a))*
and(t, r, a) = compare(t, r, a) ("and" compare(t, r, a))*
compare(t, r, a) = bits_or(t, r, a) compare_tail(t, r, a)*
compare_tail(t, r, a) = ("==" | "!=" | "<=" | ">=" | "<" | ">") bits_or(t, r, a)
  | "is" pattern
  | "in" member(t, r, a) ("as" (name | "(" name ("," name)* ")"))?
bits_or(t, r, a) = bits_xor(t, r, a) ("|" bits_xor(t, r, a))*
bits_xor(t, r, a) = bits_and(t, r, a) ("^" bits_and(t, r, a))*
bits_and(t, r, a) = shift(t, r, a) ("&" shift(t, r, a))*
shift(t, r, a) = sum(t, r, a) (("<<" | ">>") sum(t, r, a))*
sum(t, r, a) = product(t, r, a) ("+" product(t, r, a) | ~ "-" product(t, r, a)
  | / spaced_minus product(t, r, a))*
spaced_minus := "-" [ \t\r\n]
product(t, r, a) = unary(t, r, a) (("*" | "/" | "%") unary(t, r, a))*
unary(t, r, a) = "not" unary(t, r, a) | "-" unary(t, r, a) | "~" unary(t, r, a) | prefixed(t, r, a)
  | if_expression(t, r, a) | match_expression(t) | postfix(t, r, a)
prefixed(t, r, a) = "forgotten" unary(t, r, a)
  | "preview" qname arguments(t)?
  | "refusal" ~ qname
  | "pending" qname
  | "declassify" "(" expr(t, r, a) ("," int)? ")"
pattern = "none" | "some" ("(" name ")")? | ("ok" | "err") ~ "(" name ")" | qname
member(t, r, a) = (name | "history" | "presence") ("." name | ~ "[" expr(t, r, a) "]")* "." name
  | "(" member(t, record(t), bare_aggregate(t)) ")"
if_expression(t, r, a) = "if" expr(t, NOTHING, NOTHING) "{" expr(t, r, a) "}" "else"
  (if_expression(t, r, a) | "{" expr(t, r, a) "}")
match_expression(t) = "match" expr(t, NOTHING, NOTHING) cases(t, name, value_case)
value_case(t) = "{" full(t) "}" | full(t)
postfix(t, r, a) = number(t, r, a) | atom(t, r, a) step(t, r, a)*
step(t, r, a) = "." name
  | "." place
  | "." name ~ arguments(t) (~ "for" name)?
  | "." ("query" | "one" | "get" | "post" | "ask") "[" ((name ".")* capital_name ("[" type "]")? | sized) "]" ~ arguments(t)
    (~ "for" name)?
  | ~ "[" expr(t, r, a) "]"
  | ~ currency
  | ~ "?"
atom(t, r, a) = t | literal(t, r, a) | r | name | "history" | "presence" | call(t, r, a) | a
  | aggregate(t, r, a) | bracketed(t)
bracketed(t) = "[" (full(t) ("," full(t))* | entry(t) ("," entry(t))* | ":")? "]" | "(" full(t) ("," full(t))* ")"
entry(t) = full(t) ":" full(t)
place := digits ("." digits)?
number(t, r, a) = int (~ currency step(t, r, a)* | ~ "[" expr(t, r, a) "]" step(t, r, a)* | after_int(t, r, a) step(t, r, a)*)?
  | duration step(t, r, a)* | fraction (~ "[" expr(t, r, a) "]" step(t, r, a)* | after_int(t, r, a) step(t, r, a)*)?
after_int(t, r, a) = "." name | "." (name - unit) ~ arguments(t) (~ "for" name)?
literal(t, r, a) = "true" | "false" | "anyone" | "none" | "some" "(" expr(t, r, a) ")"
record(t) = record_name "{" (record_field(t) (/ record_field(t) | "," record_field(t))* ","?)? "}"
record_field(t) = name ":" full(t)
arguments(t) = "(" (full(t) ("," full(t))*)? ")"
call(t, r, a) = (name - aggregate_name) ~ arguments(t)
aggregate_name := "fold" | "map" | "sum" | "count" | "mean" | "first" | "last"
bare_aggregate(t) = aggregate_name ~ arguments(t)
aggregate(t, r, a) = "fold" ~ "(" full(t) "," full(t) ")" "{" name "," item_name "in" expr(t, r, a) "}"
  | "sum" ~ "(" full(t) ("," full(t))? ")" "{" item_name "in" expr(t, r, a) ("where" expr(t, r, a))? "}"
  | ("map" | "count" | "mean") ~ "(" full(t) ")" "{" item_name "in" expr(t, r, a) ("where" expr(t, r, a))? "}"
  | ("first" | "last") ~ "(" full(t) ")" "{" item_name "in" expr(t, r, a) "}" (~ "by" name)?
```

A `match`, an expression or a statement, holds its cases between its braces, a line or a comma between two. A case is a
shape, a condition that it asks as well, and what it gives, or does. The name `n` of a shape is the one of what holds
the `match`: in a statement, a line does not start with the words that `statement_name` leaves out.

```ebnf
cases(t, n, c) = "{" case(t, n, c) (/ case(t, n, c) | "," case(t, n, c))* ","? "}"
case(t, n, c) = shape(t, n) ("if" full(t))? "->" c(t)
shape(t, n) = one_shape(t, n) ("|" one_shape(t, name))*
one_shape(t, n) = "none" | "some" "(" shape(t, name) ")" | ("ok" | "err") "(" shape(t, name) ")"
  | n | (name ".")* capital_name | record_name "{" (shape_field(t) ("," shape_field(t))* ","?)? "}"
  | "(" shape(t, name) ("," shape(t, name))* ")"
  | "true" | "false" | t | "-"? (int (~ currency)? | duration | fraction)
shape_field(t) = name (":" shape(t, name))?
```

How tightly each operator binds, from the loosest; the operators of a line are read from the left.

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
screen_item = setup_item | "params" parameters | "outside" "tenant" | "allow" value | was
  | "local" name "=" value | "presence" name "=" value "across"?
setup_item = "import" (module_path - ("widget" | "widget."...) | view_path) imported? | widget | use | pure
  | "own" name "=" value
  | "derived" name "=" value | "asset" name "=" plain | ("style" | "font") plain | "texts" plain ("," plain)*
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
a text in a hole is between single quotes or double quotes.

```ebnf
markup_char := [^<{}&]
entity := "&" (("amp" | "lt" | "gt" | "quot" | "apos" | "nbsp" | "lbrace" | "rbrace") ";" | "#" [0-9]+ ";"
  | "#x" [0-9a-fA-F]+ ";" | [A-Za-z]* [^A-Za-z;#<{}&"'])
text_hole := "{" inline_space? inline(full(view_text)) inline_space? "}"
view_text := single_quoted | "\"" ([^"\\{}] | escape)* "\""
single_quoted := "'" ([^'"\\{}] | "\\" [nt\\{}] | "{" inline_space? inline(full(NOTHING)) inline_space? "}")* "'"
double_quoted := "\"" ([^"'\\{}] | escape | "{" inline_space? inline(full(quoted_in_hole)) inline_space? "}")* "\""
quoted_in_hole := "\\\"" ([^"'\\{}] | "\\" [nt])* "\\\""
```

An attribute's value is between double quotes or single quotes. One that is Skelpy writes its texts between the other
quotes: `@click="name = 'Ada'"`.

```ebnf
dq_value(v) := "\"" v(single_quoted) "\""
sq_value(v) := "'" v(double_quoted) "'"
code(t) := inline_space? inline(full(t)) inline_space?
code_condition(t) := inline_space? inline(expr(t, NOTHING, NOTHING)) inline_space?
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
model_name := [ \t\r\n]* [a-z_] [A-Za-z0-9_]* [ \t\r\n]*
live := [ \t\r\n]* [0-9]+ "." ("ms" | "s") [ \t\r\n]*
for_head(t) = name "in" postfix(t, NOTHING, NOTHING)
  ("key" leading(t, record(t), bare_aggregate(t), statement_name, t))?
event(t) = action(t) ("when" leading(t, NOTHING, NOTHING, statement_name, t))?
action(t) = "back" ("(" ")")?
  | "go" qname arguments(t)? ("in" postfix(t, record(t), bare_aggregate(t)))?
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
| `once` | A part said once of what holds it is said once: an attribute of an element, a slot given to a component, and `allow`, `was`, `params`, `props`, `outside tenant`, and `texts` of a view, `where` and `sort` of a flow, `keep` and `for` of a field, `for` and where an effect runs among the organisations |
| `int` | A whole number is at most 340282366920938463463374607431768211455, the largest a `u128` holds, and where the form of the language asks for one at most 9223372036854775807, the largest an `Int` holds |
| `order` | No character changes the order a line is shown in, U+202A to U+202E and U+2066 to U+2069 |
| `tuple-name` | A name between the parentheses of what a tuple holds is said once there, and no `is some(name)` inside names another so |
| `case` | A name is said once in the shape of a case, and not in one of the shapes that `\|` parts; so is a field of a record in it, and a text there has no hole |
| `after-question` | What follows a `?` on its line is not the start of a value, `a ? b`: a statement after it starts a line of its own |
| `depth` | An expression, or a block, is nested at most 200 deep |
| `address` | The address of a model or a service is one of HTTPS, or of HTTP on this machine, with no password, no `?`, and no `#`, and a model is named; or it is `memory://` and the secret's name, and a model is not named |
| `character` | A character HTML writes by its number, `&#...;`, is a character |
| `link` | An address of an attribute, `href` or `src`, is of the web, `mailto:`, or a path, and an animation of SVG does not set one |
| `setup-end` | The setup of a view holds no `</skelpy>` before its end |
