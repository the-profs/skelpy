# A security report from the program

Status: built, on main and not released yet: the report, the manifest, the evidence, and the report through `skelpy mcp` and for each project in CI (the three steps below). For [roadmap](../roadmap.md) 6.2 (C4 in the [research](../research.md)). The choices below were made with the owner on 14 December 2026: the report is a document to read and a software bill of materials in CycloneDX, from one command; what the program cannot know is written in its `sky.json`, and the report names what is missing and never makes it up; and the report runs the program's tests and their simulation, and gives what they found as its evidence.

## Why

The EU's Cyber Resilience Act (Regulation (EU) 2024/2847) asks the manufacturer of a product with digital elements to keep technical documentation (its Annex VII) before the product is placed on the market, from 11 December 2027; its reporting of exploited vulnerabilities applies already, from 11 September 2026. A program written in Skelpy, sold or run for others, is such a product, or the remote data processing of one. Most of that documentation is a description of the program: what it is, what it exposes, how each essential requirement of Annex I is met, and of what it is made. In most languages a person writes it by hand, and it is wrong the day after the program changes. In Skelpy the compiler already knows it: who may call each effect, what each window receives, what crosses to other systems, what is personal and for what purpose, which routes the server answers, and how big a request may be. The report is that knowledge, written as the documentation, so it changes with the program.

The report is evidence a manufacturer uses; it is not a declaration of conformity, and Skelpy does not say that a program conforms. What depends on the manufacturer, a support period, a policy for disclosing vulnerabilities, a contact, the standards applied, the declaration itself, is theirs, and the report says where it is missing.

## The command

`skelpy security app.sky` writes, into `security/` beside the program, or the folder `--out` names:

- `security.md`, the documentation, in the order of Annex VII;
- `sbom.cdx.json`, the software bill of materials, in CycloneDX JSON.

`--json` prints the report as data instead, for another tool. `--check` writes nothing and exits 1 when something the manufacturer has to give is missing, or a test fails, so CI can hold a release to it.

## What the program says of itself

1. **The product.** Its name and version, from `sky.json`; its purpose, from the manifest; its screens, effects, collections, and the version of Skelpy it is built on.
2. **Design and architecture.** One process and one log, or the nodes of a cluster and how the domains are placed (`skelpy place`); what each screen receives and why (`skelpy surface`); what each effect may do and who may call it (`skelpy map`).
3. **The attack surface (Annex I, 2(j)).** Every route the server answers, the program's and its own (`/live`, `/account`, `/operator`, `/screens`, `/styles`, `/assets`, and `/cluster/*` on a node), each with who may use it and the limit of what it reads; each gate, with the secret that signs it; each database, model, and service the program reaches, with what it is sent and for what purpose; each widget, in its sandboxed frame; and the operator's keys.
4. **The risk assessment against Annex I, Part I.** Each requirement, with how this program meets it, and who answers for it: the language (a guarantee the compiler or the server keeps, with the check that holds it, as `allow` on every effect for 2(d), the surface for 2(e) and 2(g), the transaction and the log for 2(f), the limits and quotas for 2(h), `forget` and `skelpy person` for 2(m), the log of events for 2(l), an update that is checked against the log and takes over for 2(c)), the program (the `allow` of each effect, the purposes it keeps personal data for), or the operator (TLS in front of the server, backups of the log and of its keys, the machine). A requirement the program weakens, an effect allowed to `anyone` that writes, a service sent personal data, is named there.
5. **Vulnerability handling (Annex I, Part II).** The software bill of materials; how a fix reaches users, an update that takes over without the program going down; and what the manufacturer gives, from the manifest.
6. **Tests.** The program's tests and invariants, run, and run again under `--simulate`, with the number of runs, the seeds, and what each checked; a failure is shown with the seed that replays it.
7. **Standards and the declaration.** What the manifest names, or that none is named.

## What the manifest says

```json
{
  "name": "shop",
  "version": "1.4.0",
  "main": "shop.sky",
  "security": {
    "manufacturer": "Bottega Srl, Via Roma 1, Bologna",
    "purpose": "Orders and bookings of a shop, for its customers and its staff",
    "contact": "security@bottega.example",
    "disclosure": "https://bottega.example/security",
    "support": "2031-12-31",
    "standards": []
  }
}
```

Each is a text the report copies; none is checked against the world. A missing one is listed at the end of the report as what the manufacturer has still to give, and makes `--check` fail.

## The software bill of materials

CycloneDX 1.6, JSON: the program as the component it describes, with its version; Skelpy, with its version, and the platform its server runs on, the Bun runtime it carries in the first build and the Rust that compiled it in the Rust build; each package of `sky.lock.json`, with its version and the hash the lock holds; each widget's file, with its hash; and, as services, each database, model, and service the program reaches, by the address it is given in, never the secret. The version of Skelpy that a built server carries is the one its binary reports.

## What is built, in order

1. The report from the program: the product, the design, the attack surface, the risk assessment, and the bill of materials, written by `skelpy security`. Built.
2. The manifest's `security`, what is missing, the tests and their simulation as evidence, and `--check`. Built. Writing it found that a gate could not be reached over HTTP, and that a call `allow` refused was said nowhere; both are fixed.
3. The report through `skelpy mcp`, and the projects' own reports, kept in CI. Built: the tool `security`, and each project of `projects/` says its manufacturer's part in its `sky.json`, which CI holds complete with `skelpy security --check`.
