// The kinds of mistakes, each with a name and a page in docs/errors.md that says what it means and shows it mended.
// A mistake is of the first kind whose pattern its reason matches; one of none has no page yet. The pages are
// tested: each wrong program there gives a mistake of its kind, and each mended one compiles.
export type Kind = { code: string; pattern: RegExp };

export const KINDS: Kind[] = [
  { code: "keyword", pattern: /is a word of the language, and not a name/ },
  { code: "screen-address", pattern: /a screen's address / },
  { code: "tenant", pattern: /organisation| tenant apart$|, so it has no tenant$/ },
  { code: "bounded-for", pattern: /^a for (in an effect says|writes the same row|inside a for|walks a list)|^a message sent in a for|cannot be in a for$|of a for is from 1 to / },
  { code: "replica-kind", pattern: / is a replica of \S+, and it is not (compared|combined) with it$|^a copy that may be old is not (compared|combined|written)|^a replica of \S+ is not written into |, a copy that may be old$|, and Replica\[\.\.\.\] is the kind of a parameter$/ },
  { code: "replica-read", pattern: /, a copy that may be old, and does not say it$| is not a replica: an effect reads it as it is now$|^reads \S+\[\.\.\.\] names its row by | says it reads \S+, and does not read it$/ },
  { code: "replica-field", pattern: / is not a replica: a view reads a row of |, and a row of \S+ is found by a field the view shows$| is read from a copy that may be old, and a flow does not |, and a field read from a replica takes another name$| would show it to whoever sees a row$| does not say what its rows are$|, and the row read by it would tell every window something of it$|^\S+ is read by the id of a row, an Id, and (?!this )\S+ is \S+$/ },
  { code: "owned-field", pattern: / reaches (only )?the window of / },
  { code: "screen-total", pattern: /^a (sum|count|mean) of \S+ (is worked out|reads the fields)|, and a (sum|count|mean) of \S+ reads what the view shows$|would tell the window something of rows that are not its own$/ },
  { code: "view-markup", pattern: /^a view does not hold <| runs code, and a view acts by |is an address of the web, mailto:, or a path|is not an attribute a view writes|^when is part of an event's value|^<\/\S+> closes <|^<[^>]+> is not closed|^a <template> holds one element|follows an element with s-if|is not an event of a view|^s-live says how long|^s-model is of an input|^a screen is given nothing to show, and has no <slot>|^a text between single quotes|is not a character|^a view holds |^the block of Skelpy in a view|is not the name of a screen or a component|^an animation does not set an address|^an icon is one <svg> element/ },
  { code: "view-import", pattern: /^\S+ is the view \S+, which this file does not import$|is a view, and a module does not import one|^\S+ is a view of \S+ too|is a view of no program|^a view is imported whole/ },
  { code: "view-texts", pattern: /^\S+ is in \S+ and not in \S+$|^\S+ has the hole \{\S+\} in |is not a key a view reads as t\.|has a brace that is not a hole|is not a map of keys to texts|^\S+\.json is not JSON|^\S+ has no text \S+$|^t\.\S+ has (no hole|the holes? )|is not named by its language|says texts once/ },
  { code: "purpose", pattern: /, which is kept for | is not a purpose$|^nothing is kept for |only a person's data is (kept for a purpose|cleared after a time)| sends a person's data to \S+, and says no purpose$| sends nothing of a person's, and needs no purpose$|^for says what a call to another system |^effect \S+ sends to \S+ for \S+, and / },
  { code: "kept-elsewhere", pattern: /, which may keep it where forget does not reach$/ },
  { code: "old-nodes", pattern: / is written with the nodes of Skelpy, and a / },
  { code: "screen-reader", pattern: /, which a screen reader says|says nothing to a screen reader/ },
  { code: "keyboard", pattern: /is not reached by the keyboard|changes the order the keyboard goes in/ },
  { code: "test-state", pattern: /^a test does not write |sets what the test starts from, and line / },
  { code: "unused-import", pattern: /^nothing in this file uses / },
  { code: "private", pattern: / is private to / },
  { code: "import-cycle", pattern: /^the modules import each other/ },
  { code: "module-state", pattern: /only its effects write it|is written only by its own effects/ },
  { code: "personal-leak", pattern: /a personal value needs a personal field|is written into the personal fields of two people|a refusal cannot show a personal value|a personal condition cannot|an allow cannot read a personal value|a personal value cannot be given to a window|a personal value is not written to a database|, and what a caller sends is the caller's| is sent on as personal, and the log keeps it|which is personal| is a person's only as a (field|parameter) that names whose it is$| is personal, and (the order of the rows|which rows a window gets)/ },
  { code: "no-allow", pattern: / must start with allow$| must allow$/ },
  { code: "two-rows", pattern: /^effect \S+ touches / },
  { code: "must-lock", pattern: /^effect \S+ must lock / },
  { code: "crossing", pattern: /^a crossing (key|names)|^then follows a message|names a key, so it is done once/ },
  { code: "screen-reads-collection", pattern: /a collection, and a screen reads its rows through a flow|is a field of a row, and a for in a screen walks a flow/ },
  { code: "not-in-view", pattern: / is not in view |is not in the views this screen sees/ },
  { code: "option-not-tested", pattern: / may be missing|^an Option is tested|^== is not defined on Option|, found Option\[/ },
  { code: "secret", pattern: /^a secret (cannot|is never|is not)|is a secret, and a screen cannot read it/ },
  { code: "effect-in-place", pattern: / is an effect, and | waits for (a database|\S+), and (an effect|a message with a key|a gate) does not | is a pure, and / },
  { code: "statement", pattern: /^a (query|write) is (a literal|one statement)|^exec writes, and a select is a query|^a query reads: it is a select/ },
  { code: "arguments", pattern: / takes \d+ arguments?, found |^missing \S+$| needs [a-z_, ]+$/ },
  { code: "unknown-name", pattern: /^unknown (name|effect|pure|record|type|screen|tag|view|flow|collection|component|shared) |^no screen has an input named |^\S+ has no (?!field )\S+$| has no method |^\S+ has no methods$/ },
  { code: "no-field", pattern: / has no field |^\S+ is not a field of / },
  { code: "syntax", pattern: /^expected .+, found |^unexpected |^a kind takes what it holds in brackets|^a let is a line of an effect or a test|, and takes no block$/ },
  { code: "wrong-kind", pattern: /, found |^cannot (add|subtract|compare|order|[a-z]+) .+ and | wants a Bool/ },
];

export function kindOf(reason: string): string | undefined {
  return KINDS.find((kind) => kind.pattern.test(reason))?.code;
}
