# Research: what would make Skelpy worth choosing

Status: research for a decision, 2026-12-06. Nothing here is in the roadmap until the maintainer picks it. Sources are at the end.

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
*Skelpy:* `allow caller in project.members` and `view Doc to project.members`, with roles as data, checked by the compiler where today `allow` and views are checked.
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

**B2. Tests that try every failure.**
*Today:* rare bugs, a message delivered twice or a crash between two writes, are found in production.
*Skelpy:* `skelpy test --simulate` runs the tests thousands of times with messages delayed, duplicated, dropped, and reordered, crashes between commits, and clocks that jump, and gives back the one seed that breaks a rule, to replay. Rules are written in the program: `invariant stock >= 0`.
*Only Skelpy:* this needs control of time, network, and randomness, which the runtime has and a Node or Python application does not.

### Group C. Running in the real world

**C1. Offline windows with the same rules.** A window keeps what its views gave it and the effects called while offline, and sends them back. The server runs each behind the same `allow`; a refused one comes back as a refusal. Two people booking the same room offline are two effects on one row, and the second is refused by the program's own rule, not merged.

**C2. "Why is this value what it is."** `skelpy why orders[id].total` shows the events that made it, who called them, and when. With a record of what each window was sent, it also answers "who saw this field".

**C3. Updates without downtime.** A new version is checked against the log before it starts: every record that changes has a `migrate`, every stored name that moves has a `was`, and open windows are told what changed.

**C4. A security report from the program.** The surface is known: the effects a window can call, the gates, the secrets, what crosses to other systems. `skelpy surface` prints it, which is the start of the documentation the Cyber Resilience Act asks for.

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
- [TigerBeetle VOPR](https://docs.tigerbeetle.com/about/vopr); [Antithesis on deterministic simulation testing](https://antithesis.com/resources/deterministic_simulation_testing/)
