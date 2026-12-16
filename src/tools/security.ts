// `skelpy security`: the technical documentation that the EU's Cyber Resilience Act asks of a product with digital
// elements (its Annex VII), as far as the program says it, and a software bill of materials in CycloneDX
// (docs/design/security.md). It is worked out from what the compiler and the server already know, through `skelpy
// map`, `surface`, `processing`, and `place`, so it holds no second copy of a rule; what only the manufacturer knows is
// read from the manifest, and what is missing is said, never made up. It is evidence for the manufacturer, not a
// declaration that the program conforms.
import { createHash } from "crypto";
import { existsSync, readFileSync } from "fs";
import { basename, dirname, join, resolve } from "path";
import manifestOfSkelpy from "../../package.json";
import type { Program } from "../check/program.ts";
import { showExpr } from "../syntax/show.ts";
import { World } from "../runtime/world.ts";
import { simulate } from "../runtime/simulate.ts";
import { checkLock, checkManifest } from "../package/package.ts";
import { placeText } from "../check/place.ts";
import type { Lock, Security } from "../package/package.ts";
import type { Simulated } from "../runtime/simulate.ts";
import { GATE_BYTES } from "../runtime/call/admit.ts";
import { MODEL_MS, SERVICE_MS } from "../outside/outside.ts";
import { ACCOUNT_BYTES, OPERATOR_BYTES, WINDOW_FRAME_BYTES } from "../serve/body.ts";
import { CLUSTER_BYTES } from "../serve/cluster.ts";
import { ROUTES } from "../wire/wire.ts";
import { programMap, systemText } from "./map.ts";
import { processingOf } from "./processing.ts";
import { surfacesOf, surfaceText } from "./surface.ts";
import { tenantGuarantees } from "./organisations.ts";

// Who answers for a requirement: the language, which keeps it for every program; this program, by what it says; the
// operator, who runs the server; or the manufacturer, who answers for the product.
export type Who = "Skelpy" | "the program" | "the operator" | "the manufacturer";
export type Requirement = { id: string; asks: string; who: Who[]; how: string[] };
// What the server's admission holds a caller to, as the world that serves the program has it.
export type Limits = { socketsPerAddress: number; socketsPerPerson: number; newPeoplePerHour: number; callsPerHour: number; bytesPerHour: number; jobsWaiting: number };
export type Evidence = { failures: string[]; tests: string[]; runs: number; simulated: Simulated[]; invariants: string[] };
export type Product = { name: string; version: string; skelpy: string; runtime: string; security: Security };

export type SecurityReport = {
  product: Product;
  description: string[];
  design: string[];
  surface: string[];
  screens: string[];
  requirements: Requirement[];
  handling: string[];
  tests: string[];
  standards: string[];
  missing: string[];
};

// What the manifest names that only the manufacturer knows, and how the report says each when it is missing.
const ASKED: [keyof Security, string][] = [
  ["manufacturer", "the manufacturer, its name and its address (security.manufacturer in sky.json)"],
  ["purpose", "the intended purpose of the program (security.purpose)"],
  ["contact", "where a vulnerability is reported (security.contact), Annex I, Part II, 6"],
  ["disclosure", "the policy for disclosing vulnerabilities (security.disclosure), Annex I, Part II, 5"],
  ["support", "the end of the support period, the last day security updates are given (security.support), Annex VII, 4"],
];

export function securityReport(prog: Program, product: Product, limits: Limits, evidence: Evidence | null): SecurityReport {
  const map = programMap(prog);
  const processing = processingOf(prog);
  const security = product.security;
  const writesOpen = map.effects.filter((effect) => effect.allow === "anyone" && (effect.changes.length || effect.writes.length || effect.schedules.length || effect.forgets));
  const sendsPersonal = processing.purposes.flatMap((purpose) => purpose.sentTo.map((sent) => `${sent.system}, a ${sent.kind} at ${sent.address}, by ${sent.by}, for ${purpose.purpose}: it keeps ${sent.keeps}`));
  const widgets = [...prog.widgets.values()];
  const systems = prog.secrets.map((secret) => `${secret.name}: ${systemText(prog, secret.name)}`);
  const personal = map.records.flatMap((record) => record.personal.map((field) => `${record.name}.${field}`));

  const surface = [
    `\`${ROUTES.live}\`: the socket of a window, from a page of the same origin only; a frame of at most ${bytes(WINDOW_FRAME_BYTES)}; at most ${limits.socketsPerAddress} sockets from an address and ${limits.socketsPerPerson} of a person, and ${limits.newPeoplePerHour} new people from an address an hour. What a window may send, and what it receives, is the section on the screens.`,
    "The page of each screen, at its address, and what it loads: `/runtime.js`, `/app.css`, `/screens`, `/styles`, and `/assets`, the files the program imports, each at an address with the hash of its bytes, served with `nosniff` and a policy that runs nothing in them. A page and `/account` may not be drawn in another site's frame.",
    `\`${ROUTES.account}\`: a person links a device with a code made on another, lists their devices, and signs one out; from a page of the same origin only, at most ${bytes(ACCOUNT_BYTES)} a request, and a code works once, for five minutes.`,
    `\`${ROUTES.operator}\`: what \`skelpy call\`, \`forget\`, and \`copy\` send to a running server, from this machine with the token of the log's lock, which only its user can read, or from another signed with an operator's key of \`sky.operator.json\`, at most ${bytes(OPERATOR_BYTES)}.`,
    ...prog.gates.map((gate) => `\`${ROUTES.gates}/${gate.name}\`: a gate, a door for another system, which calls ${gate.calls.map((call) => call.name).join(", ")} as ${gate.name} once for each key, signed with the secret ${gate.secret}, at most ${bytes(GATE_BYTES)}.`),
    `\`/cluster/...\`, on a node of a cluster only: what the other nodes send, each request signed with the key of the cluster, its time, and a word used once, at most ${bytes(CLUSTER_BYTES)}.`,
    ...(systems.length ? ["What the program reaches, each by an address the operator gives, and never with a secret sent to a window:", ...systems.map((line) => `  - ${line}`)] : ["The program reaches no other system."]),
    ...widgets.map((widget) => `A widget, \`${widget.path}\`, code that is not Skelpy's, runs in a sandboxed frame whose origin is no one's and which may load nothing and reach no address.`),
  ];

  const requirements: Requirement[] = [
    {
      id: "2(a)",
      asks: "no known exploitable vulnerability",
      who: ["the manufacturer"],
      how: ["The components are in the software bill of materials, each with its version and, for a package, the hash it is locked at, for the manufacturer to check against what is known."],
    },
    {
      id: "2(b)",
      asks: "a secure configuration by default",
      who: ["Skelpy", "the operator"],
      how: [
        "`skelpy dev` answers this machine only; a built server answers every address and is meant to stand behind TLS. A cookie is `HttpOnly` and `SameSite=Lax`, and `Secure` over https; a server reached over plain http by a name says so in its log.",
        "Nothing is open that the program does not say: an effect has an `allow`, a screen an address the program declares, and a value a window receives a view that names it.",
      ],
    },
    {
      id: "2(c)",
      asks: "vulnerabilities fixed by security updates",
      who: ["Skelpy", "the manufacturer"],
      how: ["A new version is checked against the log before it runs (`skelpy check --log`) and takes the place of the running one without the program going down (`--take-over`); the windows are brought to it where they are."],
    },
    {
      id: "2(d)",
      asks: "protection from unauthorised access, and its attempts reported",
      who: ["Skelpy", "the program"],
      how: [
        "Every effect has an `allow`, checked before it reads anything; a screen is opened only when its `allow` holds; a value reaches a window only through a view whose `allow` holds for the row. A call its `allow` refused is said in the server's log, the first of each effect in a minute with who called.",
        ...(writesOpen.length ? [`Effects open to anyone that change something, which the manufacturer confirms are meant so: ${writesOpen.map((effect) => effect.name).join(", ")}.`] : ["No effect open to anyone changes anything."]),
        ...tenantGuarantees(prog),
      ],
    },
    {
      id: "2(e)",
      asks: "confidentiality of data stored, sent, and worked on",
      who: ["Skelpy", "the operator"],
      how: [
        "A window receives only what its screen reads, through views that name each field; a person's value reaches only those the program shows it to, for a purpose it states, and every other window receives it sealed.",
        "In the log, each person's values are sealed with a key of that person, kept apart from the log, so a copy or a backup of the log does not hold them open. Over the network, TLS is the operator's, in front of the server.",
      ],
    },
    {
      id: "2(f)",
      asks: "integrity of data, commands, and configuration, and corruption reported",
      who: ["Skelpy"],
      how: [
        "An effect commits whole or not at all; each argument is checked against its parameter's kind before anything reads it; a value only the server makes cannot come from outside.",
        "Each frame of the log is summed with a salt the log holds: a frame a crash cut short is trimmed and said, and a damaged one makes the server refuse the log, untouched, and say where. A request between nodes, a gate's message, and an operator's call from another machine are signed.",
      ],
    },
    {
      id: "2(g)",
      asks: "only the data the purpose needs",
      who: ["Skelpy", "the program"],
      how: [
        personal.length ? `The program keeps personal data in ${personal.join(", ")}; the record of processing (\`skelpy processing\`) says each purpose, who receives it, and how long it is kept.` : "The program keeps no personal data.",
        ...(processing.unstated.length ? [`Personal fields kept for no stated purpose, which the manufacturer justifies or gives one: ${processing.unstated.map((kept) => kept.field).join(", ")}.`] : []),
        ...(sendsPersonal.length ? ["A person's data sent to another system:", ...sendsPersonal.map((line) => `  - ${line}`)] : []),
      ],
    },
    {
      id: "2(h)",
      asks: "essential functions available, also under a denial of service",
      who: ["Skelpy", "the operator"],
      how: [
        `A caller is held to ${limits.callsPerHour} calls and ${bytes(limits.bytesPerHour)} of arguments an hour, and ${limits.jobsWaiting} jobs waiting; every route reads at most what it takes before it knows who sent it; a call that waits for the queue waits a second at most.`,
        "A server that stops opens its log again where it was, and a commit answered was on the disk. Many machines in front of it, and a node that stands in for a dead one, are the operator's.",
      ],
    },
    {
      id: "2(i)",
      asks: "no undue harm to the availability of other devices and networks",
      who: ["Skelpy"],
      how: [`A model is given ${MODEL_MS / 1000} s to answer and a service ${SERVICE_MS / 1000} s; a message that is not delivered is sent again, each time later; a write a database did not take waits, and is sent once it may be.`],
    },
    {
      id: "2(j)",
      asks: "a limited attack surface",
      who: ["Skelpy", "the program"],
      how: ["The routes and the systems of the attack surface above are all the server answers and reaches."],
    },
    {
      id: "2(k)",
      asks: "the impact of an incident reduced",
      who: ["Skelpy"],
      how: ["A call that fails or is refused appends nothing; code that is not Skelpy's runs in a sandbox that reaches nothing; a page may not be framed; a file the program serves runs nothing."],
    },
    {
      id: "2(l)",
      asks: "relevant activity recorded and monitored",
      who: ["Skelpy", "the operator"],
      how: ["Every change is an event of the log, with who called, what, and when, which `skelpy why` reads back; a refused call, a damaged log, and a system that does not answer are said in the server's log, which the operator keeps and watches."],
    },
    {
      id: "2(m)",
      asks: "data deleted for good, and moved, by its user",
      who: ["Skelpy", "the program"],
      how: ["`skelpy person` exports what the program holds of a person as JSON; `forget`, in the program or by `skelpy forget`, deletes their key and clears their values, also in the other systems that keep them, and `forgotten` says when it is done everywhere; a value kept for a time is cleared after it."],
    },
  ];

  const missing = ASKED.filter(([key]) => !security[key]).map(([, said]) => said);
  if (evidence?.failures.length) missing.push(`tests that pass: ${evidence.failures.length} failed`);
  return {
    product,
    description: [
      `${product.name}, version ${product.version}, a program written in Skelpy ${product.skelpy}, served by a server Skelpy builds for it, on the Bun runtime ${product.runtime}.`,
      security.purpose ? `Its purpose: ${security.purpose}` : "Its purpose is not said (security.purpose).",
      security.manufacturer ? `Made by ${security.manufacturer}.` : "Its manufacturer is not said (security.manufacturer).",
      `It has ${count(prog.screens.size, "screen")}, ${count(map.effects.length, "effect")}, and ${count(map.state.length, "piece")} of state kept in its log.`,
    ],
    design: [
      "The program runs as one server with one log, in which each change is an event committed whole; on many nodes, each with its own log, the domains of its state are placed as follows, by the program and the list of nodes alone:",
      ...placeText(prog).split("\n").map((line) => `  ${line}`),
      "What each effect may do and who may call it is `skelpy map`; what each window receives and why is the section on the screens below. Where each field of a record goes, as the compiler holds it:",
      ...map.guarantees.map((line) => `  - ${line}`),
    ],
    surface,
    screens: surfacesOf(prog).map(surfaceText),
    requirements,
    handling: [
      "The software bill of materials is `sbom.cdx.json`, in CycloneDX: the program, Skelpy, the runtime, each package at the hash it is locked at, each widget's file, and the systems the program reaches.",
      "A fix reaches the users as a new version of the program that takes the place of the running one, checked against the log first, without the program going down; the windows are brought to it.",
      security.contact ? `A vulnerability is reported to ${security.contact}.` : "Where a vulnerability is reported is not said (security.contact).",
      security.disclosure ? `The policy for disclosing vulnerabilities: ${security.disclosure}.` : "The policy for disclosing vulnerabilities is not said (security.disclosure).",
      security.support ? `Security updates are given until ${security.support}.` : "The end of the support period is not said (security.support).",
    ],
    tests: evidence
      ? [
          `${count(evidence.tests.length, "test")}, run once${evidence.failures.length ? `: ${evidence.failures.length} failed` : ", all passed"}.`,
          ...evidence.failures.map((line) => `  - ${line}`),
          `Each run ${evidence.runs} times under \`skelpy test --simulate\`, with messages delayed, repeated, and reordered, the clock moving, and the server stopping between commits, the invariants checked after each step:`,
          ...evidence.simulated.map((one) => `  - ${one.test}: ${one.broken ? `broken at seed ${one.broken.seed} after ${one.runs} runs: ${one.broken.reason}` : `held in ${one.runs} runs`}`),
          ...(evidence.invariants.length ? ["The invariants:", ...evidence.invariants.map((line) => `  - ${line}`)] : ["The program states no invariant."]),
        ]
      : ["The tests were not run for this report."],
    standards: security.standards?.length ? security.standards : [],
    missing,
  };
}

// The report as Markdown, in the order of Annex VII.
export function securityText(report: SecurityReport): string {
  const { product } = report;
  const lines = (items: string[]) => items.map((line) => (line.startsWith("  ") ? line : `- ${line}`));
  const out = [
    `# Security of ${product.name} ${product.version}`,
    "",
    `Written by \`skelpy security\` from the program and its \`sky.json\`, as the technical documentation of the Cyber Resilience Act (Regulation (EU) 2024/2847, Annex VII) asks, as far as a program says it. It is evidence for the manufacturer, and not a declaration that the program conforms.`,
    "",
    "## 1. The product",
    "",
    ...lines(report.description),
    "",
    "## 2. Design, development, and vulnerability handling",
    "",
    "### Architecture",
    "",
    ...lines(report.design),
    "",
    "### Attack surface",
    "",
    ...lines(report.surface),
    "",
    "### The screens: what each window receives, and may call",
    "",
    ...report.screens.flatMap((text) => ["```", text, "```", ""]),
    "### Vulnerability handling",
    "",
    ...lines(report.handling),
    "",
    "## 3. Cybersecurity risk assessment",
    "",
    "Each requirement of Annex I, Part I, with how this program meets it and who answers for it.",
    "",
    ...report.requirements.flatMap((requirement) => [`### ${requirement.id}: ${requirement.asks}`, "", `Answered by ${requirement.who.join(", ")}.`, "", ...lines(requirement.how), ""]),
    "## 4. Support period",
    "",
    report.product.security.support ? `Security updates are given until ${report.product.security.support}.` : "Not said (security.support in sky.json).",
    "",
    "## 5. Standards and specifications",
    "",
    ...(report.standards.length ? lines(report.standards) : ["None named; the solutions adopted are the ones this report describes."]),
    "",
    "## 6. Tests",
    "",
    ...lines(report.tests),
    "",
    "## 7. Declaration of conformity",
    "",
    "The manufacturer's, and not written here.",
    "",
    "## 8. Software bill of materials",
    "",
    "`sbom.cdx.json`, beside this file.",
    "",
    "## What the manufacturer has still to give",
    "",
    ...(report.missing.length ? lines(report.missing) : ["Nothing the program asks for."]),
    "",
  ];
  return out.join("\n");
}

// The software bill of materials, CycloneDX 1.6 in JSON. Made from the program alone, so the same program makes the
// same file: no time, and a serial number from what it holds.
export function sbomOf(prog: Program, product: Product, lock: Lock | null, fileBytes: (path: string) => Uint8Array | null): Record<string, unknown> {
  const sha = (bytes: Uint8Array) => createHash("sha256").update(bytes).digest("hex");
  const components: Record<string, unknown>[] = [
    { type: "framework", "bom-ref": "skelpy", name: "skelpy", version: product.skelpy, purl: `pkg:github/the-profs/skelpy@v${product.skelpy}` },
    { type: "platform", "bom-ref": "bun", name: "bun", version: product.runtime, purl: `pkg:github/oven-sh/bun@bun-v${product.runtime}` },
    ...Object.entries(lock?.packages ?? {}).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)).map(([name, pkg]) => ({ type: "library", "bom-ref": `package:${name}`, name, version: pkg.version, hashes: [{ alg: "SHA-256", content: pkg.hash }] })),
    ...[...prog.widgets.values()].flatMap((widget) => {
      const bytes = fileBytes(widget.path);
      return [{ type: "file", "bom-ref": `widget:${widget.path}`, name: widget.path, ...(bytes ? { hashes: [{ alg: "SHA-256", content: sha(bytes) }] } : {}) }];
    }),
  ];
  const services = prog.secrets.map((secret) => ({ "bom-ref": `service:${secret.name}`, name: secret.name, description: systemText(prog, secret.name) }));
  const body = {
    bomFormat: "CycloneDX",
    specVersion: "1.6",
    version: 1,
    metadata: {
      tools: { components: [{ type: "application", name: "skelpy", version: product.skelpy }] },
      component: { type: "application", "bom-ref": "program", name: product.name, version: product.version, ...(product.security.manufacturer ? { supplier: { name: product.security.manufacturer } } : {}) },
    },
    components,
    ...(services.length ? { services } : {}),
    dependencies: [{ ref: "program", dependsOn: components.map((one) => one["bom-ref"] as string) }],
  };
  const digest = sha(new TextEncoder().encode(JSON.stringify(body)));
  return { ...body, serialNumber: `urn:uuid:${digest.slice(0, 8)}-${digest.slice(8, 12)}-5${digest.slice(13, 16)}-${((parseInt(digest.slice(16, 18), 16) & 0x3f) | 0x80).toString(16)}${digest.slice(18, 20)}-${digest.slice(20, 32)}` };
}

// A size as it is set: in MiB or KiB when it is a whole number of them, in MB when it is one of those, in bytes else.
function bytes(n: number): string {
  if (n >= 1 << 20 && n % (1 << 20) === 0) return `${n / (1 << 20)} MiB`;
  if (n >= 1_000_000 && n % 1_000_000 === 0) return `${n / 1_000_000} MB`;
  if (n >= 1 << 10 && n % (1 << 10) === 0) return `${n / (1 << 10)} KiB`;
  return `${n} bytes`;
}

function count(n: number, word: string): string {
  return `${n} ${word}${n === 1 ? "" : "s"}`;
}

// The report and the bill of materials of a program, at the path of its entry: what its manifest and its lock say
// beside it, the server's limits as its world has them, and its tests run once and `runs` times under the
// simulation as the evidence. What `skelpy security` writes and `skelpy mcp` answers.
export function programReport(file: string, prog: Program, runs: number): { report: SecurityReport; sbom: Record<string, unknown>; broken: Simulated[] } {
  const dir = dirname(resolve(file));
  const manifestPath = join(dir, "sky.json");
  const manifest = existsSync(manifestPath) ? checkManifest(JSON.parse(readFileSync(manifestPath, "utf8")), true) : null;
  const lockPath = join(dir, "sky.lock.json");
  const lock = existsSync(lockPath) ? checkLock(JSON.parse(readFileSync(lockPath, "utf8"))) : null;
  const product: Product = {
    name: manifest?.name ?? basename(file).replace(/\.sky$/, ""),
    version: manifest?.version ?? "0.0.0",
    skelpy: manifestOfSkelpy.version,
    runtime: Bun.version,
    security: manifest?.security ?? {},
  };
  const simulated = simulate(prog, runs);
  const evidence: Evidence = { tests: prog.tests.map((test) => test.name), failures: new World(prog).runTests(), runs, simulated, invariants: prog.invariants.map((rule) => showExpr(rule.expr)) };
  const world = new World(prog);
  const limits: Limits = { socketsPerAddress: world.socketsPerAddress, socketsPerPerson: world.socketsPerPerson, newPeoplePerHour: world.addressQuota, callsPerHour: world.callQuota, bytesPerHour: world.byteQuota, jobsWaiting: world.afterQuota };
  const report = securityReport(prog, product, limits, evidence);
  const sbom = sbomOf(prog, product, lock && lock.format === 2 ? lock : null, (path) => (existsSync(join(dir, path)) ? new Uint8Array(readFileSync(join(dir, path))) : null));
  return { report, sbom, broken: simulated.filter((one) => one.broken) };
}
