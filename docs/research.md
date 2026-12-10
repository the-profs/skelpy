# Research: what would make Skelpy worth choosing

Status: research for a decision, 2026-12-06; part two, on AI writing the program, the same day. The [roadmap](roadmap.md) takes these proposals up, in its own order and by their letters, since the owner asked on 6 December 2026 that it be built on this research. Sources are at the end.

## In one paragraph

A new language costs a person everything they already have: their editor, their libraries, their habits. It is worth that only if it gives something no library can give. Skelpy can: because it is a language, its compiler knows who may see each piece of data, who may change it, and where every person's data is. No framework on top of TypeScript or Python can know that. The proposals below turn that knowledge into things a person can see, show to a client or an auditor, and rely on. The one sentence they add up to:

> **Skelpy builds multi-user applications that cannot leak data, cannot charge twice, are usable by everyone, and always know where a person's data is, whoever writes them, a person or an AI.**

## What exists, in short

| Kind | Examples | What it does well | What it leaves open |
| --- | --- | --- | --- |
| Research languages without tiers | Ur/Web, Links, Eliom, Hop | One language for screen and server; some security checked by the compiler | Stayed in universities; no real-time sharing, no personal data model |
| Full-stack DSLs | Wasp | Less boilerplate | Wasp gave up its language for TypeScript in May 2026: it saved typing but guaranteed nothing a library could not |
| Sync engines | Zero, ElectricSQL, PowerSync, InstantDB, Convex | Fast, live screens | Permissions written again in a second place, migrations, conflicts that break business rules |
| Privacy frameworks | Jacqueline, Storm, LWeb, Harpocrates | A policy travels with the data | Libraries or plugins, checked at run time, outside the database and the screen |
| Durable execution | Temporal, Restate, DBOS | A workflow survives a crash | An outside call (payment, email) still runs at least once |
| Authorization services | Zanzibar, OpenFGA, SpiceDB | Permissions as relationships, at scale | A separate service the application must remember to ask |

## What is still broken

- **Access control is the first risk of web applications** (OWASP Top 10, 2025, as in 2021). Every stack leaves it to the programmer, one check at a time.
- **Applications built by AI leak.** Wiz: one organisation in five building on "vibe coding" platforms was exposed. A scan of about a thousand such applications found 190 critical holes; 183 were database tables left open by their row rules.
- **One customer sees another's data.** In May 2025 an AI feature of Asana showed data across organisations to about 1,000 customers, from a logic flaw that did not scope data by tenant.
- **Nobody can say where a person's data is.** The European Data Protection Board's 2024 action (30 authorities, 1,185 organisations): searches of the main database only, no written procedures, vague or unlimited retention.
- **Personal data goes to AI models.** LayerX: 77% of employees who use generative AI paste data into it, and 22% of those pastes hold personal or payment data.
- **Most of the web is not accessible.** WebAIM 2026: 95.9% of the top million home pages fail WCAG, with 56 errors per page on average: low contrast (83.9%), images without text (53.1%), inputs without labels (51%), empty links and buttons. The European Accessibility Act has applied since 28 June 2025.
- **Security becomes a legal duty.** The Cyber Resilience Act requires manufacturers to report exploited vulnerabilities from 11 September 2026, and its main obligations apply from 11 December 2027.

## The proposals

Each one: the problem today, what Skelpy would do, an example, and why only a language can do it.

### Group A. Guarantees you can show

**A1. The access map.**
*Today:* who can see a field is spread over controllers, middleware, row rules, and the front end. Nobody can print it.
*Skelpy:* `skelpy access` prints, from the program alone, for every field: who sees it, through which view; who changes it, through which effect and `allow`; whose personal data it is. A change to the program shows its change to the map in review.
*Example:* "`Booking.note`: seen by its owner only; written by `book` (anyone) and `cancel` (owner, operator); personal of `owner`."
*Only Skelpy:* the compiler already computes this to check the program.

**A2. Personal data, provable.**
*Today:* a request "send me all my data" is a manual search, and backups and logs are forgotten.
*Skelpy:* `skelpy person <id>` exports everything held about one person (GDPR articles 15 and 20). A record of processing (article 30) is generated from the program. Retention and purpose are written on the field, `personal note of owner: Text keep 2.years for support`: the server clears it on time, and a use outside its purpose does not compile. One key per person, so `forget` makes every copy and backup unreadable at once.
*Only Skelpy:* the index of marks already knows every place a person is.

**A3. Organisations kept apart.**
*Today:* in a product sold to many companies, one missing `where company_id = ...` shows one company's data to another.
*Skelpy:* `tenant Company` declares the boundary. Every row belongs to one, an effect and a view run inside one, and a read across two does not compile. Moving to its own machine later is the domain work of the roadmap.
*Only Skelpy:* the one-row transaction and the views already draw boundaries; a tenant is one more, checked the same way.

**A4. Permissions as relationships.**
*Today:* "members of a project see its documents" is code repeated in every endpoint, or a separate service like OpenFGA that the code must remember to ask.
*Skelpy:* `relation members of Project in memberships by project`, and `allow caller in project.members as Owner` in an effect, a view, and a screen, with roles as data, checked by the compiler where `allow` is checked; a view's sends each window the rows of its person's projects ([design](design/relations.md)).
*Only Skelpy:* the rule is in the same place as the data and the screen, so it cannot be forgotten.

**A5. Screens accessible by construction.**
*Today:* 95.9% of home pages fail; a linter warns and is ignored.
*Skelpy:* a screen is built from the language's own pieces, so the compiler can refuse an input without a label, a button without text, an image without a description, and colors whose contrast is below WCAG AA. Keyboard use and focus are part of the runtime, as they already are for lists and dialogs.
*Only Skelpy:* the language owns the screen; HTML written by hand cannot be checked this way.

**A6. AI inside the application, safely.**
*Today:* a feature that sends text to a model can send anyone's personal data with it, and nothing notices.
*Skelpy:* calling a model is an effect that waits on the outside, as a database query is. A personal value goes to it only if the program says so, `send note to model for support`, which the access map and the record of processing show. What comes back is text that a screen shows as text, never as a command.
*Only Skelpy:* the compiler already knows which values are personal.

### Group B. For whoever writes the code

**B1. The safe language for AI to write in.**
*Today:* an agent writes code that works, and nothing refuses code that leaks.
*Skelpy:* a short specification and an `llms.txt`; every error with its place, reason, and fix, also as JSON (`skelpy check --json`); an MCP server so an agent can compile, test, and read the access map. The language stays small, explicit, and greppable, as Armin Ronacher's list of what agents need asks.
*Only Skelpy:* an agent cannot write a Skelpy program that shows a hidden field, skips an `allow`, or puts a key in the browser, because it does not compile.
*In depth:* Part two, below.

**B2. Tests that try every failure.**
*Today:* rare bugs, a message delivered twice or a crash between two writes, are found in production.
*Skelpy:* `skelpy test --simulate` runs the tests thousands of times with messages delayed, duplicated, and reordered, the server stopped and started again between commits, and the clock moving on, and gives back the one seed that breaks a rule, to replay. Rules are written in the program: `invariant stock >= 0`. A network that loses messages comes with many machines ([roadmap](roadmap.md) 5.3).
*Only Skelpy:* this needs control of time, network, and randomness, which the runtime has and a Node or Python application does not.

### Group C. Running in the real world

**C1. Offline windows with the same rules.** A window keeps what its views gave it and the effects called while offline, and sends them back. The server runs each behind the same `allow`; a refused one comes back as a refusal. Two people booking the same room offline are two effects on one row, and the second is refused by the program's own rule, not merged.

**C2. "Why is this value what it is."** `skelpy why orders[id].total` shows the events that made it, who called them, and when. With a record of what each window was sent, it also answers "who saw this field".

**C3. Updates without downtime.** A new version is checked against the log before it starts: every record that changes has a `migrate`, every stored name that moves has a `was`, and open windows are told what changed.

**C4. A security report from the program.** The surface is known: the effects a window can call, the gates, the secrets, what crosses to other systems. `skelpy surface` prints it, which is the start of the documentation the Cyber Resilience Act asks for.

## Part two: when an AI writes the program

Added on 6 December 2026, at the owner's request: development will more and more be done by AI, and the person will work on the logic, not on the code. This part asks what that means for Skelpy, from what exists today.

### What exists

- **The protocol.** MCP is how an agent reaches a tool. Its revision of 28 July 2026 made it stateless: no `initialize` handshake, each request carries its version in `_meta`, and every server must answer `server/discover`, with its versions, capabilities, and `instructions`, natural-language guidance for the model. A server may serve the older revisions too, by answering `initialize`; on stdio a client probes with `server/discover` and falls back. Sampling, roots, and logging are deprecated: a server that needs the model calls its provider itself. A tool returns text and, if it says an `outputSchema`, `structuredContent`; a mistake the model can fix is a result with `isError: true`, not a protocol error, so the model reads it and tries again.
- **The conventions around it.** `AGENTS.md` (December 2025) and MCP were given to the Linux Foundation's Agentic AI Foundation; Agent Skills, a folder with a `SKILL.md` that an agent loads when the task needs it, followed in October 2026 and is read by more than 70 agent platforms. `llms.txt` is a Markdown index of a project's documentation for a model to read.
- **Frameworks that teach their own use.** Svelte's official MCP server has four tools: `list-sections` and `get-documentation`, which give the model the current documentation by section, `svelte-autofixer`, a static analysis of the code the model wrote that it calls in a loop until nothing is left, and a link to a playground. Laravel Boost gives an agent the documentation (a search over 17,000 entries), guidelines and skills matched to the installed versions, which it writes into `AGENTS.md` and `CLAUDE.md`, and tools that look inside the running application: its models, its schema, a query, the last error, the log.
- **What the evidence says about a new language.** A model writes a language it has seldom seen badly at first, and a compiler is the best teacher it can have. GPT-5 solved 39% of 56 exercises in Idris with no help, against 90% in Python. With the reference manual retrieved, 61%. With the compiler's errors and the tests' failures given back, up to 20 times, 96%: most failures were names, syntax, and elaboration, and once the code compiled few were left. Type-constrained decoding, where the type checker steers the model while it writes, halved the compilation errors of TypeScript and raised correctness across models. MoonBit built its toolchain for this: a sampler checks each token against the parser and the analyzer as the model writes.
- **What agents need of a language**, by Armin Ronacher: one command that says whether the code is right and fixes what it can; explicit effects, such as a function that says it needs the time or a database; names that can be found with a search, qualified by their package; no macros, no re-exports that hide where a name comes from, no aliasing at import; local reasoning; deterministic tests.
- **Spec-driven development.** The specification becomes the main artifact and the code follows it (GitHub's Spec Kit, Kiro). Its known failures: the spec drifts from the code unless a check holds them together, and a test that passes proves only that the code does what a possibly wrong spec says.

### What this means for Skelpy

Skelpy is new, so no model has read much of it. That is the first problem, and the evidence says how to solve it: not with more documentation in the model's context, but with a compiler whose every error says the place, the reason, and the fix, given back to the model until the program compiles, and tests that it runs on its own. Skelpy's compiler is unusually strict: it refuses a leak, a write without an `allow`, a personal value sent where it should not go. For an agent that is not a burden but the teacher, because the mistakes it would make in another language are errors here, with a fix.

The second problem is the person. If the person reads the logic and not the code, the logic must be something they can read. In another stack the rules of who may do what are spread over the code, so the person would have to read all of it. In Skelpy the compiler knows them: it can print, in plain words, who may call each effect, what it changes, what it sends outside, whose personal data a field is. That printout is the specification that cannot drift, because it is computed from the program each time.

Much of Ronacher's list is already Skelpy's design: `skelpy check` is one command; an effect names its database as a `secret` parameter, and the compiler knows what it writes and what it sends; names are qualified by their module, `orders.place`; there are no macros; a re-export is written `export import` and only that; tests are deterministic, with a clock the test moves.

### The proposals

**AI1. `skelpy mcp`: the language teaches itself.** An MCP server in the `skelpy` command, so an agent needs nothing else installed. Its `instructions` tell the model how to work: read the sections it needs, check after every change, write tests, never work around an error. Its tools: the documentation by section, as Svelte does, from the reference and the guide that ship with that version of `skelpy`, so they never disagree with the compiler; `check`, which returns every error with its place, reason, and fix, as text and as structured content; `test`; and `map`, the program's logic in plain words (AI3). It speaks the revision of July 2026 and answers `initialize` for older clients.

**AI2. Errors as the curriculum.** `skelpy check --json` gives every error as data. Each error that has a fix the compiler can be sure of says it as an edit, so an agent applies it without guessing. Over time each kind of error gets a name and a page that explains it with an example, which the MCP server gives on request.

**AI3. The logic, for the person: `skelpy map`.** The program's rules, computed from the program: for each effect, who may call it, what it reads and changes, what it schedules, what it writes to a database or sends to another system; for each piece of state, which effects change it and which screens show it; which fields are personal and whose. `skelpy map --diff` compares two versions, so a person reviewing an agent's change reads "anyone may now call `refund`", not 40 lines of code. This is A1, the access map, seen from the person who no longer writes the code.

**AI4. An agent set up in one command.** `skelpy agents` writes, into a program's folder, the `.mcp.json` that starts `skelpy mcp`, a section of `AGENTS.md` with the rules of the language, and an Agent Skill for writing Skelpy, each matched to the installed version and rewritten by the same command after an update, as Laravel Boost does.

**AI5. An agent on a running system, with a person in the loop.** Tools that read a running server (the state, the log, why a value is what it is, C2) are useful to an agent that debugs. Tools that change it, an operator's call or a `forget`, are signed by the operator's key as `skelpy call --remote` is, and ask the person to confirm through MCP's input requests, never on the model's word alone.

**AI6. Constrained writing.** The grammar published in a form that constrained decoding reads (GBNF, Lark), so a model that writes through such a decoder cannot write Skelpy that does not parse. Later: the types too, as the research on type-constrained decoding did for TypeScript.

**AI7. A measure of the claim.** A set of tasks written as a person would ask them ("a booking system where a guest sees only their own bookings"), given to an agent through `skelpy mcp`, scored on whether the program compiles, whether its tests pass, how many errors it took, and how many leaks the compiler refused on the way. The same tasks in TypeScript give the comparison. Without this number, "safe for AI to write" is a slogan.

### The order proposed

AI1 and AI2 first, since everything else is reached through them; AI3 with them, since it is what the person reads; then AI4, then AI7 to know whether it works; AI5 and AI6 after.

## What not to do

- Not a general web framework. A language that only saves boilerplate loses to a library (Wasp).
- Not a generator of TypeScript projects. The guarantees live in the compiler and the runtime and would be lost at the first edit.
- Not everything at once. The design limits are why the guarantees hold.

## A proposal for the order

1. **A1, the access map.** Small, and it shows the whole idea on one screen.
2. **A2, personal data provable**, and **A6, AI inside the application.** The European argument: GDPR, and AI without leaks.
3. **B1, the language for AI to write in.** The argument for everyone building with agents.
4. **A5, accessible screens.** A legal duty in Europe since 2025, enforced by the compiler.
5. **A3 and A4, organisations and relationships**, together with the domain work.
6. **B2, simulation testing**, then the group C.

The proof of all of it is one real application for a real organisation, shown its access map, its record of processing, and its simulation runs.

## Sources

- [Multitier programming (Wikipedia)](https://www.wikipedia.org/wiki/Multitier_programming); [Eliom](https://arxiv.org/pdf/1901.11411); [Ur/Web (CACM)](https://cacm.acm.org/magazines/2016/8/205041-ur-web/fulltext)
- [Wasp: a new language for web dev was a mistake (13 May 2026)](https://wasp.sh/blog/2026/05/13/new-language-for-web-dev-was-a-mistake)
- [Zero version 1 (InfoQ, June 2026)](https://infoq.com/news/2026/06/zero-version-1); [Testing Zero (Marmelab)](https://marmelab.com/blog/2025/02/28/zero-sync-engine); [The architecture of local-first web development (Smashing, May 2026)](https://smashingmagazine.com/2026/05/architecture-local-first-web-development/)
- [Storm](https://cseweb.ucsd.edu/%7Edstefan/pubs/lehmann:2021:storm.pdf); [Jacqueline](https://people.csail.mit.edu/jeanyang/temp/jacqueline_names.pdf); [Harpocrates](https://arxiv.org/html/2411.06317v4)
- [DBOS: durable vs transactional execution](https://dbos.dev/blog/durable-code-execution-vs-transactional-execution)
- [Google Zanzibar (Wikipedia)](https://en.wikipedia.org/wiki/Google_Zanzibar); [OpenFGA (Thoughtworks Radar)](https://www.thoughtworks.com/radar/languages-and-frameworks/openfga)
- [Armin Ronacher: a language for agents (February 2026)](https://lucumr.pocoo.org/2026/2/9/a-language-for-agents.md)
- [OWASP Top 10 2025: A01 Broken Access Control](https://owasp.org/Top10/2025/A01_2025-Broken_Access_Control/); [The Register on the 2025 list](https://www.theregister.com/2025/11/11/new_owasp_top_ten_broken/)
- [Wiz: security risks in vibe-coded apps](https://wiz.io/blog/common-security-risks-in-vibe-coded-apps); [A scan of vibe-coded apps (DEV)](https://dev.to/stefan_lederer_8b1bbcef01/we-scanned-1764-vibe-coded-apps-453-had-critical-vulnerabilities-heres-what-we-found-beyond-464e)
- [Asana AI cross-tenant exposure (PointGuard AI)](https://www.pointguardai.com/ai-security-incidents/asana-ai-feature-exposes-cross-tenant-data-via-logic-flaw)
- [EDPB coordinated enforcement 2024 on the right of access](https://www.edpb.europa.eu/system/files/2025-01/edpb_cef-report-2024_20250116_rightofaccess_en.pdf)
- [Employees pasting data into generative AI (The Register, October 2025)](https://theregister.com/2025/10/07/gen_ai_shadow_it_secrets)
- [The WebAIM Million 2026](https://webaim.org/projects/million/); [European Accessibility Act guide (iubenda)](https://www.iubenda.com/en/help/181586-european-accessibility-act-compliance/)
- [Cyber Resilience Act reporting from 11 September 2026 (European Commission)](https://commission.europa.eu/news-and-media/news/safer-and-more-secure-digital-products-2026-09-11_en)
- [MCP 2026-07-28: key changes](https://modelcontextprotocol.io/specification/2026-07-28/changelog); [Versioning and compatibility](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning.md); [server/discover](https://modelcontextprotocol.io/specification/2026-07-28/server/discover.md); [Tools](https://modelcontextprotocol.io/specification/2026-07-28/server/tools.md)
- [Agentic AI Foundation (Linux Foundation, December 2025)](https://linuxfoundation.org/press/linux-foundation-announces-the-formation-of-the-agentic-ai-foundation); [Agent Skills given to the foundation (October 2026)](https://www.anthropic.com/news/donating-agent-skills-to-the-agentic-ai-foundation); [llms.txt](https://llmstxt.org/)
- [Svelte's MCP tools](https://svelte.dev/docs/ai/tools); [Laravel Boost](https://laravel.com/docs/13.x/boost)
- [Compiler-guided inference-time adaptation: GPT-5 in Idris (2026)](https://arxiv.org/html/2602.11481); [Type-constrained code generation (2025)](https://arxiv.org/abs/2504.09246); [MoonBit: languages in the era of LLMs](https://www.moonbitlang.com/blog/ai-coding)
- [Spec-driven development, a practitioner guide (2026)](https://arxiv.org/html/2602.00180v1); [GitHub Spec Kit](https://github.github.com/spec-kit/)
- [TigerBeetle VOPR](https://docs.tigerbeetle.com/about/vopr); [Antithesis on deterministic simulation testing](https://antithesis.com/resources/deterministic_simulation_testing/)
