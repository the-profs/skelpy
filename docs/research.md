# Research: what would make Skelpy worth choosing

Status: research for a decision, 2026-12-06. Nothing here is in the roadmap until the maintainer picks it. The sources are listed at the end.

## The question

Why would someone write their next application in Skelpy and not in TypeScript with a framework? A new language costs everything a person already has: their editor, their libraries, their habits, and the answers on the web. It is worth that cost only if it gives something that no library on top of an existing language can give. This document looks at what exists, at the problems that are still open, and at what Skelpy could become so that the answer to that question is clear.

## What Skelpy is today

One language for the screen and the server of an application that many people use at once. A program declares its state, the effects that change it and who may call them, and its screens. The compiler refuses a program that would show a hidden field to a window, write two rows in one transaction, send a secret to a screen, or keep a person's value where `forget` cannot reach it. Every change is an event in a log, so the state can be read at any instant, and a call is answered once even when it is sent twice.

## What exists

**Research languages without tiers.** Ur/Web (MIT), Links (Edinburgh), Eliom (OCaml), and Hop wrote the client and the server in one language long before Skelpy. Ur/Web checks at compile time that a program cannot be injected, that its SQL is typed, and that its links are not broken. They proved the idea and stayed in universities: hard to learn, small ecosystems, and no story for real-time sharing or personal data.

**Full-stack languages and DSLs.** Wasp built a language for full-stack web applications, raised more than 5 million dollars in five years, and in May 2026 wrote that inventing a new language was a mistake. People liked it once they tried it, but did not try it; the editor support never got past about 80%; and the ecosystem expected TypeScript. They moved the language into a TypeScript SDK and kept the runtime. The lesson is not that a new language cannot win. It is that a language that only saves boilerplate loses to a library that saves the same boilerplate. Wasp's language guaranteed nothing a TypeScript file could not.

**Sync engines.** Zero (1.0 in June 2026), ElectricSQL, PowerSync, InstantDB, Convex, and Jazz make a screen fast by keeping a local copy of the data and syncing it. Their hard problems are the ones the application has to solve around them: who may see which rows (the client cannot be trusted, so rules are written again at the sync layer), schema changes while clients hold old data, and conflicts that merge cleanly but break a rule of the business, such as a room booked twice. Tools for testing them are described as immature.

**Information-flow frameworks.** Jacqueline, Storm, LWeb, and Harpocrates attach a policy to data so that it cannot leave the application to the wrong person. They work, and they are libraries or compiler plugins on top of Scala, Haskell, or Python: the policy is checked at run time, or it needs annotations that most programmers do not write, and the database, the screen, and the log are outside them.

**Durable execution.** Temporal, Restate, and DBOS make a workflow survive a crash. DBOS draws the line clearly: a step that writes to the same database as its record runs exactly once; a call to an outside service runs at least once, and the programmer must make it safe to repeat.

**Languages for AI agents.** Armin Ronacher's list of what a language for agents needs: explicit types and effects, code that can be read in small parts, names that can be found with a search, packages with no import cycles, deterministic tests, and one command that says pass or fail. Several small languages for agents appeared in 2026.

## What is still broken

- **Access control is the first risk of web applications.** It is first in the OWASP Top 10 of 2025, as it was in 2021. Every framework leaves it to the programmer, one check at a time.
- **Applications built by AI leak data.** Wiz found that one organisation in five that builds on "vibe coding" platforms is exposed: passwords checked in the browser, keys in client code, and row rules of Supabase written too open or not at all. A scan of about a thousand such applications found 190 critical holes, and 183 of them were tables left open by row rules. The tools write code that works; nothing in the stack refuses code that leaks.
- **Nobody can say where a person's data is.** In the European Data Protection Board's 2024 action on the right of access, 30 authorities questioned 1,185 organisations. Many searched only their main databases and missed backups, metadata, and messages; many had no written procedure; retention was vague or unlimited. The advice was to use the record of processing to find the data, which most systems do not have in a form a program can read.
- **A payment or an email sent twice** is still the programmer's problem whenever it leaves the database.
- **Sync engines** move the access rules, the migrations, and the business conflicts to a new layer, and do not solve them.

## Where Skelpy can be unique

Skelpy already answers most of these by construction: a screen reads only what a view lists, `allow` comes first in every effect, a secret never reaches a window, `personal` and `forget` know where a person is, and a crossing runs once by its key. What it does not yet do is turn those guarantees into things a person can see, show to someone else, and rely on without reading the compiler. The proposals below do that. Each says what it is, why no library can do it, and which rule of the language it rests on.

### 1. The access map

`skelpy access` prints, from the program alone, who can see each field and who can change it: for every record, which views show which fields to whom, which effects write them and under which `allow`, and which fields are personal and whose. The same map is a page in `skelpy dev`. A pull request that changes the map shows it in its diff.

*Why only Skelpy:* in any other stack the answer is spread over controllers, middleware, row rules, and the front end, and no tool can collect it. In Skelpy it is in the program, and the compiler already computes it. *Rests on:* rules 5 to 9 of the design limits.

### 2. Privacy by construction, provable

- `skelpy person <id>` exports everything the program and its log hold about one person, in a machine-readable file: the right of access (GDPR article 15) and of portability (article 20), complete by construction, because the index of marks already knows every place.
- A record of processing (article 30), generated from the program: what personal fields exist, what each effect does with them, where they go, and how long they are kept.
- Retention and purpose in the language: `personal note of owner: Text keep 2.years for support`. A field past its time is cleared by the server, and a use of a field outside its purpose does not compile.
- A key per person (crypto-shredding), already in the ideas of the roadmap, so `forget` reaches every copy and backup at once.

*Why only Skelpy:* the EDPB's finding is that organisations cannot find the data. A Skelpy program cannot lose track of it. This is a reason for a European company, a clinic, a school, or a public office to choose a language, and one that a compliance officer can check. *Rests on:* rules 13 and 14, and the log.

### 3. The safe target for code written by AI

Skelpy is small, explicit, and checked, which is what Ronacher's list asks for, and its compiler refuses exactly the mistakes that the studies of AI-built applications found. So: a published specification and an `llms.txt` that fits in a model's context; every compiler error with its place, its reason, and a fix, also as JSON (`skelpy check --json`); an MCP server that lets an agent compile, test, and read the access map; and examples written to be imitated.

*Why only Skelpy:* a TypeScript application written by an agent is as safe as the agent was careful. A Skelpy application written by an agent cannot leak a field, skip an `allow`, or put a key in the browser, because it does not compile. That changes who can build a multi-user application safely. *Rests on:* everything above, and on keeping the language small (the design limits).

### 4. Testing with simulated time and failure

The runtime already owns the clock, the network between rows, randomness, and every effect. So `skelpy test --simulate` can run a program's tests thousands of times with the deliveries of crossings delayed, duplicated, dropped, and reordered, crashes between commits, and clocks that jump, as FoundationDB, TigerBeetle, and Antithesis do for databases, and report the one seed that breaks an invariant, replayable. Invariants are written in the program: `invariant stock >= 0`.

*Why only Skelpy:* deterministic simulation needs control of every source of nondeterminism, which an application on Node or Python does not have. *Rests on:* rules 2 and 3, and the deterministic network the tests already use.

### 5. Offline windows with the same guarantees

A window keeps what its views gave it and the effects it called while offline, and sends them when it is back. The server runs each one as it would have, behind the same `allow`; a refused one comes back as a refusal, in place. A conflict is not merged by a CRDT: two people who book the same room are two effects on one row, and the second is refused by the rule that the program wrote.

*Why only Skelpy:* sync engines cannot check a business rule they do not know, and they put the permissions in a second place. Skelpy has one place for both. *Rests on:* rule 1 and the call ids.

### 6. Why is this value what it is

`skelpy why orders[id].total` shows the events that made the value, who called them, and when, from the log. A support person can answer "why was I charged this" without a developer, and an auditor can see "who saw this field" when the server keeps the record of what each window was sent.

*Why only Skelpy:* the log is the state, so the history is complete. *Rests on:* rule 4.

### 7. Changing a running program

A new version of the program is checked against the log before it starts: every record that changes has a `migrate`, every stored name that moves has a `was`, and every window that still runs the old screens is told what changed. Deploys without downtime and without a migration forgotten. *Rests on:* the schema header and the modules design.

## What not to do

- Not a general web framework. Wasp shows that a language that saves boilerplate loses to a library. Skelpy is worth learning only for its guarantees, and each feature has to keep or extend one.
- Not a configuration language that generates code in another language. The guarantees live in the compiler and the runtime, and a generated TypeScript project would lose them at the first edit.
- Not everything at once. The design limits are the reason the guarantees hold, and they are kept.

## A proposal

The answer to "why Skelpy" can be one sentence: **a multi-user application that cannot leak data, cannot charge twice, and can always say where a person's data is, whoever writes it, including an AI.**

Proposals 1, 2, 3, and 4 make that sentence true and visible. They are proposed for the roadmap, in this order: the access map first, because it is small and shows the idea in one screen; then privacy by construction; then the kit for agents; then simulation testing. Proposals 5 to 7 come after, when the core is used by a real program.

The test of all of it is one real application for a real organisation, built in Skelpy and shown its access map, its record of processing, and its simulation runs.

## Sources

- [Multitier programming (Wikipedia)](https://www.wikipedia.org/wiki/Multitier_programming); [Eliom: A Language for Modular Tierless Web Programming](https://arxiv.org/pdf/1901.11411); [Ur/Web, Communications of the ACM](https://cacm.acm.org/magazines/2016/8/205041-ur-web/fulltext)
- [Wasp: a new language for web dev was a mistake (13 May 2026)](https://wasp.sh/blog/2026/05/13/new-language-for-web-dev-was-a-mistake)
- [Zero version 1 (InfoQ, June 2026)](https://infoq.com/news/2026/06/zero-version-1); [Testing Zero (Marmelab)](https://marmelab.com/blog/2025/02/28/zero-sync-engine); [The Architecture of Local-First Web Development (Smashing, May 2026)](https://smashingmagazine.com/2026/05/architecture-local-first-web-development/)
- [Storm (UCSD)](https://cseweb.ucsd.edu/%7Edstefan/pubs/lehmann:2021:storm.pdf); [Jacqueline: end-to-end policy-agnostic security](https://people.csail.mit.edu/jeanyang/temp/jacqueline_names.pdf); [Harpocrates](https://arxiv.org/html/2411.06317v4)
- [DBOS: durable vs transactional execution](https://dbos.dev/blog/durable-code-execution-vs-transactional-execution); [Durable execution with Temporal, Restate, and DBOS](https://devstarsj.github.io/2026/04/03/durable-execution-temporal-restate-dbos-distributed-workflows-2026)
- [Armin Ronacher: a language for agents (February 2026)](https://lucumr.pocoo.org/2026/2/9/a-language-for-agents.md)
- [OWASP Top 10 2025: A01 Broken Access Control](https://owasp.org/Top10/2025/A01_2025-Broken_Access_Control/); [The Register on the 2025 list](https://www.theregister.com/2025/11/11/new_owasp_top_ten_broken/)
- [Wiz: common security risks in vibe-coded apps](https://wiz.io/blog/common-security-risks-in-vibe-coded-apps); [A scan of vibe-coded apps (DEV)](https://dev.to/stefan_lederer_8b1bbcef01/we-scanned-1764-vibe-coded-apps-453-had-critical-vulnerabilities-heres-what-we-found-beyond-464e)
- [EDPB coordinated enforcement 2024 on the right of access](https://www.edpb.europa.eu/system/files/2025-01/edpb_cef-report-2024_20250116_rightofaccess_en.pdf)
- [TigerBeetle VOPR](https://docs.tigerbeetle.com/about/vopr); [Antithesis on deterministic simulation testing](https://antithesis.com/resources/deterministic_simulation_testing/)
