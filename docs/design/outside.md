# Design: models and services a program sends to

Status: built, released in 0.4.0, as [roadmap](../roadmap.md) 4.5 says. The reference is in [Models and services](../reference.md#models-and-services).

## The problem

A program of today asks a model to summarize a ticket, or sends an order to a service over HTTP, and a person's data goes with it. 22% of what employees paste into generative AI holds personal or payment data ([research](../research.md)). Nothing in a program says that it happens, what it is for, or that the other system keeps nothing; the record of processing that article 30 of the GDPR asks for is written by hand, beside the code, and drifts from it.

Skelpy already knows whose each value is (`personal`), what each field is kept for (`purpose`, [personal](personal.md)), and how a call waits on something outside without holding a transaction (a query of a database, [databases](databases.md)). A model and a service are the same shape.

## The design

**A system is a secret.** `secret helper = model("https://api.anthropic.com/v1/messages", "claude-haiku-5-5", env("HELPER_KEY"))` and `secret crm = http("https://crm.example.com/api", env("CRM_TOKEN"))`. The address is a literal, so the program says who receives what it sends and the record of processing can name it; the key is read from the environment, as a database's password is. A model is asked through the Messages API, which Anthropic and DeepSeek both speak; another protocol is another source, later. `memory://name` is the stand-in of tests, as `connect("memory://...")` is for a database: it answers what it was sent, so a test reads what went out.

**A call waits as a query does.** `helper.ask(prompt)`, `crm.get(path)`, `crm.post(path, value)` each give a `Text`. The effect that makes one is run again with the answer when it comes, and may write shared state then: every call comes before its first write, since the wait comes before its transaction, and what came back is kept in its event, so a replay never asks again. Another effect does not call it, a message with a key does not run it, and a gate does not. The rules are the database's, and the errors say what the effect waits for. A bound for each wait: a minute for a model, up to 5.min, and ten seconds for a service, up to 1.min, as its secret says, `waits 30.s`; 64 KiB for an answer, and what the effect `commits` for all it keeps; 2048 tokens for a model's; a redirect is refused, since it could take the key elsewhere, and fails the call as its status, which asking again would answer the same.

**What comes back is text, or a record.** Shown as text and never run, as every value of a template is. `crm.get[Order](path)` reads it as JSON and checks it field by field, as a row of a query is checked, so what a service says enters the program only as a value of a kind it declares; an amount and an Id are read as the program sends them, so what a program posts it can read back. It is a person's when what was sent is: the marks of the type checker that make a value personal flow from the arguments of a call to its answer, as they flow through every other expression. So a model's summary of Anna's note is Anna's, and is filed only under Anna, by an effect whose parameter is `personal text of who`. To let that compile, a `let` made from the values of one person is that person's; a `let` made from two persons', or from a pure that reads the state, is no one's that the checker can name, and is refused where it would be filed.

**A person's data leaves only for a purpose.** `helper.ask(prompt) for support`. The purpose is one the effect says, and one of every field the value sent was made from: the checker follows the value back through every `let`, the item of a `for`, and the body of every pure it went through, and a record sent whole is all of its person's fields. A call that sends nothing of a person's says no purpose, so a purpose on a call is never noise. A query is a call to another system too, and is held to the same rule.

**Only to a system forget reaches.** `forget` is a promise about every copy (design-limits rule 14). So a model or a service is sent a person's data only when the program says what becomes of it there. `keeps nothing`: the system keeps nothing of what it is sent, as a model under an agreement that it keeps no request. `forget "/people/{id}"`, for a service that stores, as a CRM does: where it deletes a person. A forget sends that delete as a write to a database is sent, from the outbox, once the forget is on disk, by a key, again and longer each time until the service answers that it did or that the person is not there; until then the person is not forgotten, as rule 14 asks of a copy on another log. The language cannot check another company's servers; what it can do is make the program say it, in one place, where a review and the record of processing read it as the program's word. A query only reads what it is sent: the connections of PostgreSQL, MySQL, and SQLite are read-only, and so is a query of the stand-in.

**Who receives it is in the tools.** `skelpy map` lists for each effect what it sends to which system and what for, and its guarantees name the system among those a field reaches. `skelpy processing` lists, under each purpose, each system it sends to and by which effect.

## What was weighed

- *A statement, `send note to helper for support`*, as the roadmap first wrote it. A call that gives an answer is an expression, and its purpose belongs on it; a statement would need a second form for the answer.
- *A purpose taken from the effect alone.* An effect `for support, billing` would then send a field kept for billing to a model for support. The purpose of the call is checked against each field the value came from.
- *`keeps nothing` alone.* It left a service that stores, as a CRM does, with nothing of a person's, which is most of what a program sends one. A delete on request, confirmed before the person is forgotten, keeps rule 14 for it as for another log.
- *A call asked again by the caller only.* A model or a service that is busy for a moment is the common failure; a read is asked again, twice, since asking again changes nothing there. A post is not, since the service may have done it.
- *An answer that is not personal.* The answer of a model asked about a person holds what it was told, so it is that person's; a rule that made it no one's would let it reach any window.

## What it does not do

The program's word that a system keeps nothing, or that its delete deletes everything, is not checked. A model is asked one prompt, with no conversation and no tools. An answer is read from JSON only: XML, a form, or a stream of events is not.
