import { isAbsolute, join } from "path";
import { createHash, createHmac, timingSafeEqual } from "crypto";
import { compile } from "../check/compile.ts";
import { FLOW_CAP, type Program, type QueueNeed } from "../check/program.ts";
import { schemaHeader, schemaProblems, type SchemaHeader } from "../check/schema.ts";
import { runQuery, type Database } from "./query.ts";
import { QUERY_ROWS, RowError, rowValue, Suspend, WriteError, type CellMode, type Driver, type Row, type Waited, type Written } from "../db/driver.ts";
import { clientOf, ServiceError, type Client, type OutsideSecret } from "../outside/outside.ts";

// The name of the write a forget sends to a service that deletes a person: `crm.forget`.
const ERASE = ".forget";
import { jsonOf } from "../value/json.ts";
import { answerValue } from "../outside/answer.ts";
import { Outbox } from "../log/outbox.ts";
import { allowOf, readsGuests } from "../check/relation.ts";
import { clearClosed, closedBy, isMember, made, mergeInto, orphaned, viewOf, type Place } from "./tenant.ts";
import { rowAt } from "../value/rows.ts";
import { postgresDriver } from "../db/postgres.ts";
import { sqliteDriver, testDatabase } from "../db/sqlite.ts";
import { mysqlDriver } from "../db/mysql.ts";
import { isDatabase } from "../check/expr.ts";

// How many queries one call may wait for, one after another, before it is refused.
const QUERY_WAITS = 32;
// The rows of an organisation taken away that one event of the clock clears, so the event stays under the bound of a
// commit (rule 18).
const CLOSE_ROWS = 500;

// Whether a value holds what a forget cleared.
function holdsForgotten(value: Value): boolean {
  return anyValue(value, (item) => item.t === "forgotten");
}

// The rows of the memory stand-in, as a driver gives them.
function memoryRows(list: Value): Row[] {
  if (list.t !== "list") return [];
  return list.xs.map((row) => (row.t === "rec" ? Object.fromEntries(row.f) : {}));
}
import { argumentError, windowValueError } from "../value/kind.ts";
import { encode } from "../value/codec.ts";
import { evalBound, evalExpr, type Env, type EvalHooks } from "../eval/eval.ts";
import type { SExpr, SType } from "../syntax/expr.ts";
import { parse, type Item, type Stmt } from "../syntax/parser.ts";
import { CROSS, applySchedule, argsHash, callKey, conflictMark, foldCrossings, foreignDeliveries, rowPatch, textOf, touches, type Crossing, type Delivery, type Event, type PendingJob } from "../log/log.ts";
import { clearEnded, DAY, indexMarks, personalSubjects, redactValue, sealAgainst, unindexMarks } from "../value/personal.ts";
import { anyValue, equal, field, idKey, shortId, isTruthy, randomId, rec, reveal, vbool, vid, vint, vtext, NONE, listOf, type Value } from "../value/value.ts";
import { accountId, CODE_LIFE_MS, CODES_PER_PERSON, codeKey, JOIN_FAILURES, JOIN_WINDOW_MS, newCode, newToken, hasRoom, openGate, take, tokenKey, verifyOperator, type Bucket } from "./call/admit.ts";
import { deliverReady, headCrossing, readyHeads } from "./journal/crossing.ts";
import { domainOf, groupDomain, nodeOf, type Placed } from "./cluster.ts";
import { placeOf } from "../check/place.ts";
import { freeNames } from "../check/walk.ts";
import { createFlowCache } from "./session/flow.ts";
import { renameAnswered, renameCrossKey, renameEvent, renameGateKey, renameHeader, renameValue } from "../log/rename.ts";
import { checkpointValue, type CheckpointData } from "./journal/checkpoint.ts";
import { lockPersonal, memoryKeys, type KeyStore } from "../log/keys.ts";
import { exportJournal, foldShared, gateId, type RowChange, everyMark, lastEveryRun, nextEvery, ingestLog, patchesAfter, persistAccount, persistJournal, revertForgets, type EveryJob, type Journal } from "./journal/journal.ts";
import { type CallMode, type LiveCall, type Outcome, type Stamp } from "./call/outcome.ts";
import { createPatchCache, fanout as runFanout } from "./session/patch.ts";
import { homeOf, pathAt, placeOfPath } from "./session/address.ts";
import { TRAIL_MAX } from "../wire/wire.ts";
import { lastWindow, layerLocal, openSession, resetSurface as fillSurface, screenAllowed as allowScreen, type SessionState } from "./session/presence.ts";
import { acquireSlots, pinSlot, releaseSlots, resolveQueueNeeds, touchSlots, unpinSlot, waitExpired, type Slot } from "./call/queue.ts";
import { Halt, Reject, runStmts, type StmtHost } from "./call/stmt.ts";
import { noteSession, projectSnapshot, publishSession, reconnectView, screenDocument, type SurfaceHost } from "./session/surface.ts";

// A call id is a few characters that a window makes up. The answers kept for them are bounded.
const CALL_ID_MAX = 64;
const MEMO_MAX = 10_000;
const NO_SCREEN: Item & { k: "screen" } = { k: "screen", name: "", params: [], sees: [], allow: null, locals: [], presence: [], ui: [], span: { line: 1, col: 1 } };

// The most a window may keep in one `local` or `presence`, encoded. A draft of a long text fits.
const WINDOW_VALUE_MAX = 64 * 1024;

const memoKeyFor = callKey;

// How long a node's word on its windows holds, three times how often it says it (serve/cluster.ts).
const PRESENCE_SAID_MS = 30_000;

type Waiter = {
  effect: string;
  as: string;
  args: Value[];
  callerId?: Value;
  callId?: string;
  stamp?: { key: string; nonce: string; time: bigint; signature: string };
  live?: LiveCall;
  // The organisation the call was made in, when it named one, which it runs in when its turn comes.
  tenant?: Value | null;
  at: bigint;
  wall: number;
  resolve?: (outcome: Outcome) => void;
};

type Flight = { gen: bigint; finish: () => Outcome; abort: () => void };

export type Patch = { seq: bigint; changed: Record<string, Value>; bytes: number };

// A call a test's line makes at one node of a simulated cluster, run at the node of its domain.
export type Routed = {
  effect: string;
  caller: Value;
  args: Value[];
  tenant: Value | null;
  // A gate's message, with the key it came with, which the node that runs it takes once.
  gate: { name: string; token: string } | null;
  // The queues the line holds full, `queue stock full { ... }`.
  full: ReadonlySet<string>;
};

// A gate's message that reached a node that does not hold its effect's domain: the node that does, and what it takes
// there once for the key.
export type GateAway = { node: string; gate: string; effect: string; args: Value[]; key: string };

export class World {
  shared = new Map<string, Value>();
  sessions = new Map<string, SessionState>();
  log: Event[] = [];
  seq = 0n;
  time = 1_700_000_000_000n;
  // Where the time of an event comes from. A server reads the wall clock; a world with none, as in tests, moves
  // its time by each commit and by `at`. Either way an event's time is later than the one before it.
  clock: (() => bigint) | null = null;
  // The time of the event being made, fixed when its call starts, so `now`, an `after`, and the event agree.
  private turnTime: bigint | null = null;
  present = new Set<string>();
  screen = "Page";
  queueCap = 64;
  accounts = new Map<string, Value>();
  tokens = new Map<string, string>();
  private slots = new Map<string, Slot>();
  private waiters: Waiter[] = [];
  private depth = 0;
  private flights = new Map<string, Flight>();
  private databases = new Map<string, Database>();
  private forcedFull = new Set<string>();
  lastPatchBytes = 0;
  lastChanged: Record<string, Value> = {};
  slow = false;
  at: bigint | null = null;
  tells: { op: string; arg: string; args: Value[]; who?: string; tenant?: Value }[] = [];
  lastOutcome: Outcome = { ok: true, result: NONE };
  readonly clockId = vid(0);
  // Who called, as a window is told under `skelpy dev`: itself, the clock, the operator, a gate by name, or another
  // person, whom it does not name.
  callerName(caller: Value, session: string): string {
    if (equal(caller, this.sessions.get(session)?.id ?? NONE)) return "you";
    for (const [name, id] of this.named) if (equal(caller, id)) return `the ${name}`;
    return "another person";
  }

  // The callers the program names: the clock, the operator, and each gate, by name.
  get named(): Map<string, Value> {
    return this.flow.identities;
  }
  readonly operatorId: Value = operatorId();
  declassifyMin = 5;
  declassifyEvery = 60_000;
  gateIds = new Map<string, Value>();
  pending: PendingJob[] = [];
  outbox = new Outbox();
  private personalIndex = new Map<string, Set<string>>();
  private personalDeclared: boolean | null = null;
  private forgetDone = new Set<string>();
  // The name this world's messages are sent from: random, or one given, as a record that is the same each time asks.
  private readonly worldId: string;
  doneCross = new Set<string>();
  autoDeliver = true;
  dropped = 0;
  private delivering = false;
  private forcedGateKey = "";
  // The `then` of the message being run: the event that takes the message sends it, so it is sent once, and only
  // when the message was taken.
  private forcedThen: Value | null = null;
  private lastCrossing: Crossing | null = null;
  everyNext: EveryJob[] = [];
  // The job of `every` at a time of day that the clock is running now, so its event says which job it is.
  private runningEvery: string | null = null;
  gateKeys = new Set<string>();
  gateSeen = new Map<string, bigint>();
  gateKeyTtl = 0;
  memo = new Map<string, Outcome>();
  // Calls and bytes a caller may use in an hour, new people an address may bring in an hour, jobs of `after` a
  // caller may have waiting, and sockets an address and a person may hold open at once.
  usage = new Map<string, Bucket>();
  callQuota = 10_000;
  byteQuota = 1_000_000;
  afterQuota = 100;
  addressQuota = 100;
  socketsPerAddress = 200;
  socketsPerPerson = 16;
  private sockets = new Map<string, number>();
  addresses = new Map<string, Bucket>();
  secrets = new Map<string, Value>();
  operatorKeys: { id: string; secret: string; active: boolean }[] = [];
  nonces = new Map<string, bigint>();
  // When this server's clock started: an operator stamp made before it is refused, since its words are not known.
  private startedAt = 0n;
  operatorWindow = 300_000n;
  screenArgs: Value[] = [];
  textMax = 4096;
  patchMax = 65_536;
  flowCap = FLOW_CAP;
  logs: string[] = [];
  private readonly flow = createFlowCache();
  private readonly patches = createPatchCache();
  private liveGen = new Map<string, bigint>();
  private secretMaterial = new Map<string, string>();
  private down = new Set<string>();
  private readsOn = false;
  private turnReads = new Map<string, bigint>();
  lastFields: string[] = [];
  lastFlows: string[] = [];
  lastEffect = "";
  // Under `skelpy dev`, a patch says its cause (roadmap 4.3): who called the effect that made it, and what each value
  // it changed was before. A built server sends none of it.
  causes = false;
  // Where the call being run is among the organisations, in a program with a tenant (runtime/tenant.ts); and the one a
  // message, a job, or a test gives the calls it makes, over a window's.
  private place: Place | null = null;
  private givenTenant: Value | null | undefined = undefined;
  // Under `skelpy dev`, a window checks what a person reads and reaches on its page and says what fails, which the
  // server log says once each (client/access.ts). A built server asks no window for it.
  audits = false;
  private audited = new Set<string>();

  // What a window found on its page: each line once, without anything the page showed, which may be a person's.
  audit(screen: string, lines: string[]) {
    if (!this.audits) return;
    for (const line of lines.slice(0, 50)) {
      const said = `${screen}: ${line.slice(0, 300)}`;
      if (this.audited.has(said)) continue;
      this.audited.add(said);
      this.serverLog(`access: ${said}`);
    }
  }
  lastCause: { caller: Value | null; before: Record<string, Value> } = { caller: null, before: {} };
  private forcedCaller: Value | undefined;
  private forcedAs: string | undefined;
  private effectResult: Value = NONE;
  private turnSchedule: Value[] = [];
  private turnGateKey = "";
  private turnDeclassify: Value = NONE;
  private turnForgets: Value[] = [];
  // What a test said its state starts from, before its first call: the state the log is read over, after a restart too.
  private starts = new Map<string, Value>();
  // The parameters of the call that a write put in a personal field, each with the person whose field it is: the log
  // keeps them as that person's.
  private turnFiled = new Map<string, Value>();
  private turnWrites: [string, Value][] | null = null;
  private draft: Map<string, Value> | null = null;
  private crossHash = new Map<string, string>();
  // The key of each person, kept apart from the log; attaching a log keeps them in a file beside it (log/keys.ts).
  keys: KeyStore = memoryKeys();
  private unsealed = false;
  private logSalt: Uint8Array | null = null;
  private rewrite = false;
  private declassifyAt = new Map<string, bigint>();
  store: ((bytes: Uint8Array) => void) | null = null;
  // `seq` is the number of the event a frame holds, for a store that finds events by it.
  append: ((bytes: Uint8Array, seq?: number) => void) | null = null;
  // A store that keeps events by number writes again only the events a forget cleared.
  rows: ((change: RowChange) => void) | null = null;
  private redacted: Event[] | null = null;
  count: ((events: number) => void) | null = null;
  afterCommit: (() => Promise<void>) | null = null;
  flush: (() => void) | null = null;
  // Lets go of the file, as a process that ends does. A world that is replaced by another on the same file closes first.
  closeLog: (() => void) | null = null;
  private durable = 0;
  private headed = false;

  fanout(body: () => void) {
    runFanout(this.flow, this.patches, body);
  }
  // How many identities were handed out, which says whether a call handed one out; each one is random.
  private nextId = 1;
  // Where the identities stood when the call now running began.
  private idsFrom = 1;
  // Where new identities come from: the system's randomness, or a seed's for a simulation.
  private idSource: (n: number) => Value = randomId;

  // On a node of a cluster, a new Id is drawn until it falls on this node, so a row made with it is made where it
  // stays (runtime/cluster.ts); about as many draws as there are nodes.
  newId(): Value {
    for (;;) {
      const id = this.idSource(this.nextId++);
      if (!this.placed || this.placed.holds(id)) return id;
    }
  }

  readonly header: SchemaHeader;
  // The node this world is, in a cluster: null for a server alone.
  readonly placed: Placed | null;

  constructor(readonly prog: Program, prior?: SchemaHeader, options: { ids?: (n: number) => Value; node?: Placed; origin?: string } = {}) {
    this.worldId = options.origin ?? Math.random().toString(36).slice(2);
    // A world given its name is the same on every machine, its people's keys too.
    if (options.origin !== undefined) this.keys = memoryKeys(options.origin);
    if (options.ids) this.idSource = options.ids;
    this.placed = options.node ?? null;
    const unread = prior ? schemaProblems(prog, renameHeader(prog.renames, prior)) : [];
    if (unread.length) throw new Error(unread.join("\n"));
    this.header = schemaHeader(prog);
    this.nameCallers();
    for (const secret of prog.secrets) {
      this.secrets.set(secret.name, { t: "tag", name: `secret:${secret.name}` });
      const material = secret.source === "connect" ? secret.env : secret.file !== undefined ? secret.file : (process.env[secret.env] ?? "");
      this.secretMaterial.set(secret.name, material);
    }
    const keys = new Map<string, number>();
    for (const job of prog.everies) {
      const next: EveryJob = { name: job.name, args: job.args, ms: job.ms, at: 0n };
      if (job.daily) {
        // A job at a time of day is known by its effect, its time, and its zone, and by its place among the jobs
        // that share all three.
        const base = `${job.name} at ${job.daily.minute} in ${job.daily.zone}`;
        const count = keys.get(base) ?? 0;
        keys.set(base, count + 1);
        next.daily = { minute: job.daily.minute, zone: job.daily.zone, key: count === 0 ? base : `${base} #${count + 1}` };
      }
      next.at = nextEvery(next, this.time);
      this.everyNext.push(next);
    }
    // A start is worked out as any value of the program is, with its pures and the versions of its records; the
    // checker has seen to it that the pures it calls read no state.
    for (const shared of prog.shared.values()) {
      this.shared.set(shared.name, this.ev(shared.init, new Map()));
    }
    const screen = [...prog.screens.values()][0];
    if (screen) this.screen = screen.name;
  }

  session(name: string, id?: Value): Value {
    const known = id ?? this.people?.get(name);
    const made = openSession(this.sessions, this.present, name, known, this.homeScreen(), this.visibleShared(), () => this.newId(), !this.callerOnly(name));
    this.people?.set(name, made);
    return made;
  }

  // A name a call is made as that is no window: the clock, the operator, a gate, or a call another node sent.
  private callerOnly(name: string): boolean {
    return name === "clock" || name === "operator" || name.startsWith("@") || this.prog.gates.some((gate) => gate.name === name);
  }

  // The people of a test run on many nodes, each the same person on every node.
  people: Map<string, Value> | null = null;
  // On a node of a test run on many nodes: how a test's call of a domain another node holds reaches it.
  router: ((node: string, call: Routed) => Outcome) | null = null;
  // On a node of a test run on many nodes: where the state a test starts from is put, each part on the node that
  // holds it.
  startRouter: ((name: string, value: Value) => void) | null = null;

  // A test's start, `stock = 5`, on this world.
  startAt(name: string, value: Value) {
    this.starts.set(name, value);
    this.shared.set(name, value);
  }

  // The call a test's line routes to another node: as whom, and, for a gate's message, the gate and the key it came
  // with, and the queues the line holds full.
  routed(effect: string, as: string, caller: Value, args: Value[], tenant: Value | null): Routed {
    const gate = this.forcedAs === as && this.prog.gates.some((item) => item.name === as) ? { name: as, token: this.turnGateKey } : null;
    return { effect, caller, args, tenant, gate, full: new Set(this.forcedFull) };
  }

  // A call a test's line routed here from another node: a gate's message is taken once for its key, as here.
  takeRouted(call: Routed): Outcome {
    const outer = this.forcedFull;
    this.forcedFull = new Set([...outer, ...call.full]);
    try {
      if (call.gate) return this.inTenant(call.tenant, () => this.takeFromGate(call.gate!.name, call.effect, call.args, call.gate!.token));
      return this.callFrom(call.effect, call.caller, call.args, undefined, call.tenant).outcome;
    } finally {
      this.forcedFull = outer;
    }
  }

  // The person of a device. On a node of a cluster, a device's account is on the node its token's hash falls on
  // (docs/design/domains.md): one this node does not hold is the one the server asked that node for when the window
  // came (`knowAccount`).
  account(token: string): Value {
    const key = tokenKey(token);
    if (this.accountHome(key) !== null) {
      const known = this.remoteAccounts.get(key);
      if (!known) throw new Error("the account of this device is on another node, which was not asked");
      return known;
    }
    return this.accountOfKey(key);
  }

  // On the node a device's account is on: its person, made when the device is new.
  accountOfKey(key: string): Value {
    return accountId(this.accounts, key, () => this.newId(), (made, id) => {
      if (this.rewrite || !this.headed) this.materialize();
      persistAccount(this.journal(), made, id, { append: this.append, store: this.store });
    });
  }

  // ---- accounts on many nodes

  // The people of devices whose accounts are on other nodes, as those nodes said when the windows came.
  private remoteAccounts = new Map<string, Value>();

  private idOfKey(key: string): Value | undefined {
    return this.accounts.get(key) ?? this.remoteAccounts.get(key);
  }

  // The node a device's account, or a code of /account, is on, by the hash of its token or code: null when this one.
  accountHome(key: string): string | null {
    if (!this.placed) return null;
    const node = nodeOf(this.placed.names, `account:${key}`);
    return node === this.placed.self ? null : node;
  }

  knowAccount(token: string, id: Value) {
    this.remoteAccounts.set(tokenKey(token), id);
  }

  // A token for a new device, whose account is on this node.
  freshToken(): string {
    for (;;) {
      const token = newToken();
      if (this.accountHome(tokenKey(token)) === null) return token;
    }
  }

  private freshCode(): string {
    for (;;) {
      const code = newCode();
      if (this.accountHome(codeKey(code)) === null) return code;
    }
  }

  // ---- one person on more than one device

  private links = new Map<string, { id: Value; expires: number }>();
  private joinFailures = new Map<string, { count: number; since: number }>();
  // The wall clock, which a test sets. The world's own time is the log's, and a code lives in real minutes.
  now = () => Date.now();

  // A code that a second device gives to `join` to be the same person as the one who holds `token`. Null when
  // that token is not a person yet: a window that has not been opened has nobody to link.
  linkCode(token: string): string | null {
    const id = this.idOfKey(tokenKey(token));
    if (!id) return null;
    const now = this.now();
    for (const [key, link] of this.links) if (link.expires <= now) this.links.delete(key);
    const mine = [...this.links].filter(([, link]) => equal(link.id, id));
    while (mine.length >= CODES_PER_PERSON) this.links.delete(mine.shift()![0]);
    const code = this.freshCode();
    this.links.set(codeKey(code), { id, expires: now + CODE_LIFE_MS });
    return code;
  }

  // A code that makes a window the operator, for `skelpy operator link`. It is a code of the same kind as the one that
  // links a device, given once, for five minutes; the window that gives it at /account is the operator from then on,
  // until `skelpy operator unlink`.
  operatorCode(): string {
    const now = this.now();
    for (const [key, link] of this.links) if (link.expires <= now) this.links.delete(key);
    const mine = [...this.links].filter(([, link]) => equal(link.id, this.operatorId));
    while (mine.length >= CODES_PER_PERSON) this.links.delete(mine.shift()![0]);
    const code = this.freshCode();
    this.links.set(codeKey(code), { id: this.operatorId, expires: now + CODE_LIFE_MS });
    return code;
  }

  // Every window that is the operator stops being it, and the codes not yet given are void. The count is how many were.
  unlinkOperator(): number {
    return this.signOut(this.operatorId).length;
  }

  // Every device of a person stops being them, but the one `keep` names, or only the one `only` names; the codes not
  // yet given go too when every other device does. The answer is the hashes of the tokens of the devices that went,
  // of this node's accounts and of those it knew from other nodes, whose windows are closed. On a node of a cluster,
  // each node is asked.
  signOut(id: Value, keep?: string, only?: string): string[] {
    const gone: string[] = [];
    let own = 0;
    for (const map of [this.accounts, this.remoteAccounts]) {
      for (const [key, other] of [...map]) {
        if (key === keep || !equal(other, id) || (only !== undefined && key !== only)) continue;
        map.delete(key);
        this.seenAt.delete(key);
        gone.push(key);
        if (map === this.accounts) own++;
      }
    }
    if (only === undefined) for (const [key, link] of [...this.links]) if (equal(link.id, id)) this.links.delete(key);
    if (own > 0) {
      // A person who left is not something that an appended frame can say, so the log is written whole.
      this.rewrite = true;
      this.saved();
    }
    return gone;
  }

  // Whether the window that holds `token` is the operator.
  isOperator(token: string): boolean {
    const id = this.idOfKey(tokenKey(token));
    return !!id && equal(id, this.operatorId);
  }

  // The token of a new device that is the person the code was made for. A code is used once. An address that
  // keeps giving codes that are not there is told to wait: the code is 50 bits and lives five minutes, and this
  // keeps a guess from being worth the time.
  join(code: string, address: string): { token: string } | "busy" | null {
    const id = this.takeCode(code, address);
    return id === null || id === "busy" ? id : this.newDevice(id);
  }

  // On the node a code is on: the person it was made for, once; null when it is not there, and busy when the address
  // has given too many that were not.
  takeCode(code: string, address: string): Value | "busy" | null {
    const now = this.now();
    const failed = this.joinFailures.get(address);
    if (failed && now - failed.since >= JOIN_WINDOW_MS) this.joinFailures.delete(address);
    const seen = this.joinFailures.get(address);
    if (seen && seen.count >= JOIN_FAILURES) return "busy";
    const key = codeKey(code);
    const link = this.links.get(key);
    if (!link || link.expires <= now) {
      this.joinFailures.set(address, { count: (seen?.count ?? 0) + 1, since: seen?.since ?? now });
      return null;
    }
    this.links.delete(key);
    return link.id;
  }

  // A new device of a person, whose account is on this node.
  newDevice(id: Value): { token: string } {
    const token = this.freshToken();
    const hashed = tokenKey(token);
    this.accounts.set(hashed, id);
    if (this.rewrite || !this.headed) this.materialize();
    persistAccount(this.journal(), hashed, id, { append: this.append, store: this.store });
    return { token };
  }

  // The person of a device, as this node knows it: null when none.
  personOf(token: string): Value | null {
    return this.idOfKey(tokenKey(token)) ?? null;
  }

  // The token of a window that was a person and is not now.
  signedOut(token: string): boolean {
    return !this.idOfKey(tokenKey(token));
  }

  // When each device was last seen by this server, by the hash of its token, in the wall clock: not in the log, so a
  // device not seen since the server started says so.
  private seenAt = new Map<string, number>();

  seen(token: string) {
    const key = tokenKey(token);
    if (this.idOfKey(key)) this.seenAt.set(key, this.now());
  }

  // The devices of the person who holds `token`: each by the hash of its token, which names it and lets no one in,
  // whether it is this one, and when this server last saw it.
  // On a node of a cluster, `others` are what the other nodes said of the person's devices (`devicesOf`).
  devices(token: string, others: { device: string; seen: number | null }[] = []): { device: string; current: boolean; seen: number | null }[] {
    const mine = tokenKey(token);
    const id = this.idOfKey(mine);
    if (!id) return [];
    const seen = new Map<string, number | null>();
    for (const { device, seen: at } of [...this.devicesOf(id), ...others]) {
      const before = seen.get(device) ?? null;
      seen.set(device, at === null ? before : before === null ? at : Math.max(before, at));
    }
    return [...seen]
      .map(([device, at]) => ({ device, current: device === mine, seen: at }))
      .sort((a, b) => Number(b.current) - Number(a.current) || (b.seen ?? 0) - (a.seen ?? 0));
  }

  // The devices of a person this node holds or has seen, each with when this node last saw it.
  devicesOf(id: Value): { device: string; seen: number | null }[] {
    const keys = new Set<string>();
    for (const [key, other] of this.accounts) if (equal(other, id)) keys.add(key);
    for (const [key, other] of this.remoteAccounts) if (equal(other, id) && this.seenAt.has(key)) keys.add(key);
    return [...keys].map((device) => ({ device, seen: this.seenAt.get(device) ?? null }));
  }

  // Every other device of the person who holds `token` stops being them, or the one `device` names. The count is how
  // many were.
  signOutOthers(token: string, device?: string): number {
    const mine = tokenKey(token);
    const id = this.idOfKey(mine);
    return id ? this.signOut(id, mine, device).length : 0;
  }

  bind(name: string, token: string): Value {
    const id = this.account(token);
    this.tokens.set(name, token);
    return this.session(name, id);
  }

  // A window that closes is gone: what the server kept for it goes too. A window that comes back is a new one
  // and gets a snapshot. A window that is only hidden is suspended, and keeps its place.
  // A window that closes ends what it was typing: a call it held back for a newer key commits, as it would have a
  // moment later, and lets go of the queue it held. Whether one did, so the other windows are told.
  close(name: string): boolean {
    const before = this.log.length;
    for (const [key, flight] of [...this.flights]) {
      if (!key.startsWith(`${name}\0`)) continue;
      this.flights.delete(key);
      flight.finish();
    }
    this.present.delete(name);
    this.sessions.delete(name);
    this.tokens.delete(name);
    const prefix = `${name}\0`;
    for (const map of [this.liveGen, this.flow.seen] as Map<string, unknown>[]) {
      for (const key of map.keys()) if (key.startsWith(prefix)) map.delete(key);
    }
    return this.log.length !== before;
  }

  suspend(name: string) {
    const state = this.sessions.get(name);
    if (!state) return;
    state.mode = "suspended";
    this.present.delete(name);
    this.presenceMoved(name, state.screen);
  }

  // Who is on these screens changed, so what the windows on them show of `presence` is sent again. The values
  // here only name what changed: each window is sent its own, seen from where it is.
  presenceMoved(session: string, ...screens: string[]) {
    const changed: Record<string, Value> = {};
    for (const name of screens) {
      const screen = this.prog.screens.get(name);
      if (!screen) continue;
      for (const item of screen.presence) if (item.k === "presence") changed[item.name] = { t: "bool", v: false };
      changed.presence = rec({ count: vint(0) });
    }
    this.lastChanged = changed;
    noteSession(this.surface(), session, "");
  }

  // Where a window is, its screen and its arguments, as one key.
  placeOf(session: string): string {
    const state = this.sessions.get(session);
    return state ? `${state.screen}\0${Buffer.from(encode({ t: "list", xs: state.args })).toString("hex")}` : "";
  }

  resume(name: string): Value {
    const state = this.sessions.get(name) ?? (this.session(name), this.sessions.get(name)!);
    const behind = state.cursor > 0n && state.cursor < this.seq;
    state.mode = behind ? "late" : "caught_up";
    this.present.add(name);
    const msg = behind ? this.reconnect(name, state.cursor) : this.snapshot(name, true);
    state.mode = "caught_up";
    return msg;
  }

  isAwake(name: string): boolean {
    return this.sessions.get(name)?.mode !== "suspended";
  }

  screenName(name: string): string {
    return this.sessions.get(name)?.screen ?? this.screen;
  }

  hasPresence(session: string, name: string): boolean {
    const state = this.sessions.get(session);
    const screen = state ? this.prog.screens.get(state.screen) : undefined;
    if (!screen) return false;
    return screen.presence.some((item) => item.k === "presence" && item.name === name);
  }

  // `tenant`, in a program with a tenant: the organisation a screen of one is in, which a window going from one of its
  // screens to another keeps; a screen outside any is in none.
  go(session: string, screen: string, args = this.screenArgs, push = true, tenant?: Value): boolean {
    const next = this.prog.screens.get(screen);
    if (!next) return false;
    this.session(session);
    const state = this.sessions.get(session)!;
    const into = this.tenantOf(next, tenant ?? state.tenant);
    if (into === false || !this.screenAllowed(session, next, args, into)) return false;
    // The same screen with other arguments is another place, which `back` comes back to.
    const same = state.screen === screen && state.args.length === args.length && state.args.every((arg, i) => equal(arg, args[i]!)) && equal(state.tenant ?? NONE, into ?? NONE);
    if (push && !same) state.stack.push({ screen: state.screen, args: state.args, ...(state.tenant ? { tenant: state.tenant } : {}) });
    state.screen = screen;
    state.args = args;
    if (into) state.tenant = into;
    else delete state.tenant;
    this.screen = screen;
    this.screenArgs = args;
    this.resetSurface(state, next);
    return true;
  }

  back(session: string): boolean {
    this.session(session);
    const state = this.sessions.get(session)!;
    const screen = this.screenFor(session);
    const flag = layerLocal(screen.ui);
    if (flag && isTruthy(state.locals.get(flag) ?? { t: "bool", v: false })) {
      const closed = { t: "bool" as const, v: false };
      state.locals.set(flag, closed);
      // Only this window is told its layer closed.
      (this.patches.extra[session] ??= {})[flag] = closed;
      return true;
    }
    const prev = state.stack.at(-1);
    if (!prev) return false;
    const dest = this.prog.screens.get(prev.screen);
    if (!dest || !this.screenAllowed(session, dest, prev.args, prev.tenant)) return false;
    state.stack.pop();
    return this.go(session, prev.screen, prev.args, false, prev.tenant);
  }

  // A window that opens an address, as a link, a reload, or the browser's back and forward do: the screen it names,
  // if its allow holds, with the screens the browser keeps behind it, which `back` goes to and checks again then. A
  // back from the browser closes a layer that is open first, as `back` does. False when the window stays where it
  // is: the address names no screen of the program, or the screen does not allow this caller.
  visit(session: string, path: string, trail: string[], back = false): boolean {
    this.session(session);
    const state = this.sessions.get(session)!;
    if (back) {
      const flag = layerLocal(this.screenFor(session).ui);
      if (flag && isTruthy(state.locals.get(flag) ?? { t: "bool", v: false })) {
        this.back(session);
        return false;
      }
    }
    const place = placeOfPath(this.prog, path);
    if (!place || !this.screenAllowed(session, place.screen, place.args, place.tenant)) return false;
    const behind = trail.slice(-TRAIL_MAX).flatMap((step) => {
      const found = placeOfPath(this.prog, step);
      return found ? [{ screen: found.screen.name, args: found.args, ...(found.tenant ? { tenant: found.tenant } : {}) }] : [];
    });
    if (!this.go(session, place.screen.name, place.args, false, place.tenant)) return false;
    state.stack = behind;
    return true;
  }

  // The address of the screen a window is on.
  pathOf(session: string): string {
    const state = this.sessions.get(session);
    return state ? pathAt(this.prog, state.screen, state.args, state.tenant) : "/";
  }

  pin(key: string) {
    pinSlot(this.slots, key, this.time);
  }

  unpin(key: string) {
    if (unpinSlot(this.slots, key)) this.pump();
  }

  noteLive(session: string, field: string, gen: bigint) {
    const key = `${session}\0${field}`;
    const cur = this.liveGen.get(key) ?? 0n;
    if (gen >= cur) this.liveGen.set(key, gen);
    const flight = this.flights.get(key);
    if (flight && flight.gen < gen) {
      this.flights.delete(key);
      flight.abort();
    }
  }

  finishFlight(session: string, field: string): Outcome {
    const key = `${session}\0${field}`;
    const flight = this.flights.get(key);
    if (!flight) return { ok: true, result: NONE };
    this.flights.delete(key);
    return flight.finish();
  }

  // What one call kept, given back by that call. Two calls that keep at once each give back their own.
  unlock(kept?: QueueNeed[]) {
    if (kept) this.release(kept);
    if (this.autoDeliver) this.deliverCrossings();
  }

  takeWait(): Promise<Outcome> {
    const job = this.waiters.at(-1);
    if (!job) return Promise.resolve(this.lastOutcome);
    return new Promise((resolve) => {
      job.resolve = resolve;
      setTimeout(() => this.expireWaits(), 1000);
    });
  }

  expireWaits() {
    const pending: Waiter[] = [];
    for (const job of this.waiters) {
      if (waitExpired(job.at, job.wall, this.time)) {
        const outcome: Outcome = { ok: false, failure: "busy" };
        this.lastOutcome = outcome;
        job.resolve?.(outcome);
      } else pending.push(job);
    }
    this.waiters = pending;
  }

  breakSecret(name: string) {
    this.down.add(name);
  }

  setScroll(session: string, flow: string, offset: number) {
    this.session(session);
    const state = this.sessions.get(session)!;
    state.scroll.set(flow, Math.max(0, Math.floor(offset)));
    publishSession(this.surface(), session);
    const applied = this.flow.applied.get(flow);
    if (applied !== undefined) state.scroll.set(flow, applied);
  }

  // A message of another system through a gate (admit.ts `openGate`): it runs as the gate, once for each key, which
  // the event that commits it keeps, so a message sent again, as a sender does when it heard no answer, changes
  // nothing. A key whose call was refused, or did not run, may be sent again.
  // On a node of a cluster, a message whose effect's domain another node holds is not run here: it says the node, for
  // the server to send it on with its key, and that node takes it once for that key.
  deliver(gate: string, body: string, signature: string): Outcome & { duplicate?: boolean; why?: string; away?: GateAway } {
    const found = this.prog.gates.find((item) => item.name === gate);
    const opened = openGate(found, found ? (this.secretMaterial.get(found.secret) ?? "") : "", body, signature);
    if (!opened.ok) {
      if (opened.log) this.serverLog(opened.log);
      return { ok: false, failure: opened.failure, ...(opened.why ? { why: opened.why } : {}) };
    }
    const key = `${gate}\0${opened.key}`;
    const node = this.placed?.nodeOfCall(opened.effect, opened.args, this.gateIds.get(gate) ?? this.clockId, null);
    if (node && node !== this.placed!.self) return { ok: false, failure: "elsewhere", away: { node, gate, effect: opened.effect, args: opened.args, key } };
    return this.takeFromGate(gate, opened.effect, opened.args, key);
  }

  // A gate's message, opened: run as the gate once for its key, here or sent on from the node it reached.
  takeFromGate(gate: string, effect: string, args: Value[], token: string): Outcome & { duplicate?: boolean } {
    if (this.gateKeys.has(token)) return { ok: true, result: NONE, duplicate: true };
    const before = this.seq;
    const outer = this.turnGateKey;
    this.turnGateKey = token;
    let outcome: Outcome;
    try {
      outcome = this.call(effect, gate, args, this.gateIds.get(gate) ?? this.clockId);
    } finally {
      this.turnGateKey = outer;
    }
    if (this.seq > before) {
      this.gateKeys.add(token);
      this.gateSeen.set(token, this.time);
    }
    return outcome;
  }

  call(
    effect: string,
    as: string,
    args: Value[] = [],
    callerId?: Value,
    callId?: string,
    stamp?: { key: string; nonce: string; time: bigint; signature: string },
    live?: LiveCall,
    mode?: CallMode,
  ): Outcome {
    if (this.turnWrites) return this.nestedCall(effect, as, args, callerId);
    // The identities handed out from here on, the caller's own included, are kept by the event of this call.
    this.idsFrom = this.nextId;
    if (callId !== undefined && callId.length > CALL_ID_MAX) return { ok: false, failure: "unavailable" };
    if (stamp && !this.verifyStamp(effect, args, stamp)) return { ok: false, failure: "forbidden" };
    const fn = this.prog.effects.get(effect);
    if (!fn) return { ok: false, failure: "unavailable" };
    if (callerId) this.session(as, callerId);
    const caller = callerId ?? this.session(as);
    // A call that was answered is answered again with what it gave, and never run again. The answer is
    // kept for the person who made the call, so another person cannot ask for it with the same id.
    const memoKey = callId ? memoKeyFor(caller, callId) : undefined;
    if (memoKey) {
      const saved = this.memo.get(memoKey) ?? this.answeredBefore(memoKey);
      if (saved) return saved;
    }
    // What a window sends is checked against what the effect asks for before anything reads it.
    const wrong = argumentError(this.prog, effect, fn.params, args, !equal(caller, this.clockId));
    if (wrong) {
      this.serverLog(wrong);
      return { ok: false, failure: "unavailable" };
    }
    const given = args;
    args = this.withSecrets(fn.params, args);
    if (live && this.liveStale(as, live)) return { ok: true, result: NONE };
    if (live) this.noteLive(as, live.field, live.gen);
    const outer = this.turnTime === null;
    const place = this.placeAmong(fn, as, caller);
    if (typeof place === "string") {
      if (place) this.serverLog(place);
      return { ok: false, failure: "forbidden" };
    }
    // On a node of a cluster, a call runs where its domain is; this node does not write another's rows.
    const node = this.placed?.nodeOfCall(effect, given, caller, place?.k === "inside" ? place.id : null);
    if (node && node !== this.placed!.self) {
      this.serverLog(`${effect} runs on node ${node}, where its domain is`);
      return { ok: false, failure: "elsewhere" };
    }
    if (outer) this.turnTime = this.nextStamp();
    const placed = this.place;
    this.place = place;
    let outcome: Outcome;
    try {
      outcome = this.run(effect, as, args, caller, callerId, fn, memoKey, callId, stamp, live, mode);
    } finally {
      if (outer) this.turnTime = null;
      this.place = placed;
    }
    if (outcome.suspend) {
      // The call is run again as it was made, the run of a daily job and the organisation included.
      const every = this.runningEvery;
      const tenant = place?.k === "inside" ? place.id : this.givenTenant;
      const again = () => {
        const previous = this.runningEvery;
        this.runningEvery = every;
        try {
          return this.inTenant(tenant, () => this.call(effect, as, given, callerId, callId, stamp, live, mode));
        } finally {
          this.runningEvery = previous;
        }
      };
      return this.resumeLater(outcome.suspend, again, this.queryCache ?? new Map());
    }
    return outcome;
  }

  // Where a call runs among the organisations: inside the one a message, a job, or a test gives it, or the caller's
  // window works in, for an effect of one, of which a person must be a member; outside any, or across them, for an
  // effect that says so. A reason, for the server log, when it cannot run; none for a person who is not a member, who
  // is refused as an `allow` refuses, which the log does not note.
  private placeAmong(fn: Item & { k: "effect" }, as: string, caller: Value): Place | null | string {
    if (!this.prog.tenant || fn.name === "forget") return null;
    if (fn.place === "outside") return { k: "outside" };
    if (fn.place === "across") return { k: "across" };
    const id = this.givenTenant !== undefined ? this.givenTenant : this.place?.k === "inside" ? this.place.id : (this.sessions.get(as)?.tenant ?? null);
    if (!id) return `${fn.name} runs inside an organisation, and the call names none`;
    if (rowAt(listOf(this.shared.get(this.prog.tenant.collection)), id) < 0) return `${fn.name} runs inside an organisation, and the call names one there is not`;
    const person = this.isPerson(caller);
    // A person who is not a member calls only an effect whose allow reads a relation across organisations, a guest's,
    // which then decides as it does for anyone.
    if (person && !isMember(this.prog, this.shared, id, caller) && !readsGuests(this.prog, allowOf(fn))) return "";
    return { k: "inside", id };
  }

  // A call made in an organisation, as a message, a job, or a test makes it: `id` is null for none.
  inTenant<T>(id: Value | null | undefined, run: () => T): T {
    const before = this.givenTenant;
    this.givenTenant = id;
    try {
      return run();
    } finally {
      this.givenTenant = before;
    }
  }

  // The time the next event gets: the clock's, or just after the last event when the clock is behind it.
  private nextStamp(): bigint {
    const now = this.clock ? this.clock() : (this.dueNow ?? undefined);
    if (now !== undefined) return now > this.time ? now : this.time + 1n;
    return this.time + (this.slow ? 250n : 1000n);
  }

  private run(effect: string, as: string, args: Value[], caller: Value, callerId: Value | undefined, fn: Item & { k: "effect" }, memoKey: string | undefined, callId: string | undefined, stamp: Stamp | undefined, live: LiveCall | undefined, mode: CallMode | undefined): Outcome {
    // A call that does not commit tells no window anything, and one that does moves the window as it says.
    const tellsAt = this.tells.length;
    const outcome = this.runBody(effect, as, args, caller, callerId, fn, memoKey, callId, stamp, live, mode);
    if (this.depth > 0) return outcome;
    if (!outcome.ok) this.tells.length = Math.min(this.tells.length, tellsAt);
    else for (const told of this.tells.slice(tellsAt)) {
      if (!told.who) continue;
      if (told.op === "go") this.go(told.who, told.arg, told.args, true, told.tenant);
      if (told.op === "back") this.back(told.who);
      if (told.op === "scroll") this.scrollWord(told.who, told.arg);
    }
    return outcome;
  }

  private runBody(effect: string, as: string, args: Value[], caller: Value, callerId: Value | undefined, fn: Item & { k: "effect" }, memoKey: string | undefined, callId: string | undefined, stamp: Stamp | undefined, live: LiveCall | undefined, mode: CallMode | undefined): Outcome {
    const idsFrom = this.idsFrom;
    const env = this.env(caller);
    fn.params.forEach((p, i) => env.set(p.name, args[i] ?? NONE));
    const allow = fn.body.find((s) => s.k === "allow");
    if (!allow || allow.k !== "allow" || !isTruthy(this.ev(allow.expr, env))) {
      this.refusedCall(effect, caller);
      return this.remember(memoKey, { ok: false, failure: "forbidden" });
    }
    const needs = resolveQueueNeeds(this.prog, effect, fn.params.map((p) => p.name), args, caller);
    const argBytes = encode({ t: "list", xs: args.filter((_, i) => !fn.params[i]?.secret) }).length;
    this.depth++;
    let held: QueueNeed[] | null = null;
    let parked = false;
    let hold = false;
    let committed = false;
    let restoreTurn: (() => void) | null = null;
    try {
      const slot = acquireSlots(this.slots, needs, { cap: this.queueCap, depth: this.depth, time: this.time, forced: this.forcedFull });
      // The clock does not queue behind a window: what it runs is tried again by the clock, as it was scheduled.
      // Nor a gate: its sender sends again, and the key it gave would not be kept with a call run later.
      if (slot === "wait" && (equal(caller, this.clockId) || this.prog.gates.some((gate) => equal(caller, this.gateIds.get(gate.name) ?? NONE)))) return { ok: false, failure: "busy" };
      if (slot === "wait") {
        // It is called again later as the caller sent it, so without the secrets the server gives.
        this.waiters.push({ effect, as, args: args.filter((_, i) => !fn.params[i]?.secret), callerId, callId, stamp, live, tenant: this.givenTenant, at: this.time, wall: Date.now() });
        return { ok: false, waiting: true };
      }
      if (!slot) return { ok: false, failure: "busy" };
      held = slot;
      if (!this.charge(caller, argBytes)) return { ok: false, failure: "quota" };
      const turn = this.pushTurn();
      restoreTurn = turn.restore;
      const tellsBefore = this.tells.length;
      if (!isTruthy(this.ev(allow.expr, env))) {
        this.refusedCall(effect, caller);
        return this.remember(memoKey, { ok: false, failure: "forbidden" });
      }
      const writes: [string, Value][] = [];
      this.turnWrites = writes;
      this.draft = new Map();
      let result = NONE;
      try {
        runStmts(this.stmtHost(), fn.body.filter((s) => s.k !== "allow"), env, writes, as);
        result = this.effectResult;
        this.putBack(writes);
      } catch (err) {
        if (err instanceof Suspend) return { ok: false, waiting: true, suspend: err };
        if (err instanceof Reject) return this.remember(memoKey, { ok: false, reject: err.text });
        if (err instanceof Halt) {
          if (err.detail) this.serverLog(err.detail);
          return { ok: false, failure: err.failure };
        }
        this.serverLog(err instanceof Error ? err.message : String(err));
        return { ok: false, reject: "unavailable" };
      }
      const schedule = this.stamped([...this.turnSchedule], writes);
      // The `then` of the message this call takes goes first in its intention.
      if (turn.then) schedule.unshift(...this.stamped([turn.then], writes));
      if (this.runningEvery !== null && idKey(caller) === idKey(this.clockId)) schedule.push(everyMark(this.runningEvery));
      const forgets = [...this.turnForgets];
      const readList: Value = {
        t: "list",
        xs: [...this.turnReads].map(([name, seq]) => rec({ name: vtext(name), seq: vint(seq) })),
      };
      const gateKey = turn.gateKey;
      const declassify = this.turnDeclassify;
      const commit = (): Outcome => {
        if (live && this.liveStale(as, live)) {
          this.tells.length = tellsBefore;
          return { ok: true, result: NONE };
        }
        const keyed = schedule.flatMap((op) => {
          if (textOf(op, "op") !== "after") return [];
          const key = textOf(op, "key");
          if (!key) return [];
          const args = listOf(field(op, "args"));
          const hash = textOf(op, "hash") || this.hashArgs(args);
          const known = this.crossHash.get(key);
          return [{ op, duplicate: known !== undefined && known === hash }];
        });
        if (keyed.length > 0 && keyed.every((item) => item.duplicate)) {
          this.tells.length = tellsBefore;
          return this.remember(memoKey, { ok: true, result });
        }
        if (keyed.some((item) => item.duplicate)) {
          const drop = new Set(keyed.filter((item) => item.duplicate).map((item) => item.op));
          for (let i = schedule.length - 1; i >= 0; i--) if (drop.has(schedule[i]!)) schedule.splice(i, 1);
        }
        const owner = idKey(caller);
        const added = schedule.filter((op) => textOf(op, "op") === "after").length;
        if (this.pending.filter((job) => job.owner === owner).length + added > this.afterQuota) return { ok: false, failure: "quota" };
        if (forgets.length) {
          // On a node of a cluster, every other node may hold something of the person, and is asked to delete it; a
          // server alone asks each log it handed a copy to.
          for (const id of forgets) {
            const asked = this.placed ? this.placed.names.filter((node) => node !== this.placed!.self).map((node) => forgetOp(id, `f:${idKey(id)}:node:${node}`, this.worldId, this.time, node)) : deletionOps(id, this.deliveries, this.worldId, this.time);
            for (const op of [...asked, ...this.erasureOps(id)]) schedule.push(op);
          }
        }
        const final = new Map<string, Value>();
        for (const [name, value] of writes) final.set(name, value);
        const planned: { name: string; before: Value; existed: boolean; sealed: Value }[] = [];
        for (const [name, value] of final) {
          planned.push({ name, before: this.shared.get(name) ?? NONE, existed: this.shared.has(name), sealed: sealAgainst(this.shared.get(name), value, this.prog, this.turnTime ?? this.time) });
        }
        const changed: Record<string, Value> = {};
        const logged: Record<string, Value> = {};
        const written: Record<string, Value> = {};
        const rewritten: { name: string; before: Value; after: Value; rows: Value | null }[] = [];
        for (const item of planned) {
          changed[item.name] = item.sealed;
          const collection = this.prog.shared.get(item.name)?.init.k === "list";
          const patch = collection ? rowPatch(item.before, item.sealed) : null;
          const rows = patch ? field(patch, "rows") : undefined;
          if (patch && rows?.t === "list" && rows.xs.length === 0) continue;
          // A value written as it was is no change, and the log holds changes.
          if (!patch && item.existed && equal(item.before, item.sealed)) continue;
          logged[item.name] = patch ?? rec({ before: item.before, after: item.sealed });
          written[item.name] = patch ?? item.sealed;
          rewritten.push({ name: item.name, before: item.before, after: item.sealed, rows: patch });
        }
        // The cap is on what one commit writes: the changed rows of a collection, not the collection.
        const bytes = encode(rec(written)).length;
        if (bytes > this.patchMax) {
          this.tells.length = tellsBefore;
          this.serverLog(`patch is ${bytes} bytes, above ${this.patchMax}`);
          return { ok: false, reject: "unavailable" };
        }
        for (const item of planned) this.shared.set(item.name, item.sealed);
        // A call that changed nothing has no event (I-72): the log holds what changed, and a read run again
        // changes nothing, so its answer is kept in memory only. What still needs an event is anything done once:
        // a job of the clock, which must not run again after a restart, a call through a gate, and a call that
        // handed out an identity, which must not be handed out twice.
        if (
          rewritten.length === 0 && schedule.length === 0 && !forgets.length && declassify.t === "none" && !gateKey &&
          this.nextId === idsFrom && !equal(caller, this.clockId)
        ) {
          this.lastChanged = this.carrying ? this.lastChanged : {};
          if (!this.carrying) this.lastCause = { caller, before: {} };
          this.lastPatchBytes = 0;
          this.lastEffect = effect;
          noteSession(this.surface(), as, effect);
          return this.remember(memoKey, { ok: true, result });
        }
        const seen = this.seq;
        this.seq++;
        const before = this.time;
        this.time = this.turnTime !== null && this.turnTime > this.time ? this.turnTime : this.nextStamp();
        this.log.push({
          seq: this.seq,
          time: this.time,
          caller,
          name: effect,
          args: { t: "list", xs: this.markArgs(fn.params, args, caller) },
          result,
          reads: readList,
          writes: rec(logged),
          schema: Object.fromEntries(this.prog.version),
          schedule: { t: "list", xs: schedule },
          gateKey,
          declassify,
          next: this.nextId,
          call: callId ?? "",
        });
        if (memoKey) this.answered.set(memoKey, this.seq);
        let undoForget: (() => void) | null = null;
        if (forgets.length) {
          // What this commit wrote is in the index before the marks of the people are looked up in it.
          this.reindexLive(this.log.at(-1)!, rewritten);
          const marked = this.markedNames(forgets);
          undoForget = this.applyForgets(forgets);
          this.rewrite = true;
          // What a forget cleared is a change to the people watching, as much as a write is.
          for (const name of marked) changed[name] = this.shared.get(name) ?? NONE;
        }
        try {
          this.saved(this.log.at(-1));
        } catch (err) {
          undoForget?.();
          this.log.pop();
          if (memoKey) this.answered.delete(memoKey);
          this.seq = seen;
          this.time = before;
          for (const item of planned) {
            if (item.existed) this.shared.set(item.name, item.before);
            else this.shared.delete(item.name);
          }
          this.tells.length = tellsBefore;
          if (forgets.length) this.reindex();
          this.serverLog(err instanceof Error ? err.message : String(err));
          return { ok: false, reject: "unavailable" };
        }
        if (!forgets.length) this.pending = applySchedule(schedule, this.pending, owner);
        // A commit that forgot has put its writes in the index already, and cleared them since.
        this.noteEvent(this.log.at(-1)!, forgets.length ? [] : rewritten);
        // The commits that a call sends on to other effects are one change to the people watching.
        this.lastChanged = this.carrying ? { ...this.lastChanged, ...changed } : changed;
        const prior = Object.fromEntries(rewritten.filter((item) => !item.rows).map((item) => [item.name, item.before]));
        this.lastCause = { caller, before: this.carrying ? { ...prior, ...this.lastCause.before } : prior };
        this.lastPatchBytes = bytes;
        this.lastEffect = effect;
        noteSession(this.surface(), as, effect);
        const state = this.sessions.get(as);
        if (state) state.cursor = this.seq;
        return this.remember(memoKey, { ok: true, result });
      };
      if (mode?.park && live) {
        const key = `${as}\0${live.field}`;
        const previous = this.flights.get(key);
        if (previous) previous.abort();
        let settled = false;
        const abort = () => {
          if (settled) return;
          settled = true;
          this.tells.length = tellsBefore;
          this.release(held!);
        };
        const finish = (): Outcome => {
          if (settled) return { ok: true, result: NONE };
          settled = true;
          try {
            return commit();
          } finally {
            this.release(held!);
            if (this.autoDeliver && !this.delivering) this.deliverCrossings();
          }
        };
        this.flights.set(key, { gen: live.gen, abort, finish });
        parked = true;
        return { ok: true, result: NONE, parked: true };
      }
      const outcome = commit();
      committed = outcome.ok;
      if (mode?.keep && outcome.ok && held) {
        hold = true;
        touchSlots(this.slots, held, this.time);
        return { ...outcome, kept: held };
      }
      return outcome;
    } finally {
      restoreTurn?.();
      this.turnWrites = null;
      this.draft = null;
      this.depth--;
      if (held && !parked && !hold) this.release(held);
      if (committed && !hold && !parked && this.autoDeliver && !this.delivering) this.deliverCrossings();
    }
  }

  private nestedCall(effect: string, as: string, args: Value[], callerId?: Value): Outcome {
    const fn = this.prog.effects.get(effect);
    if (!fn) throw new Halt("unavailable");
    args = this.withSecrets(fn.params, args);
    const caller = callerId ?? this.session(as);
    const env = this.env(caller);
    fn.params.forEach((p, i) => env.set(p.name, args[i] ?? NONE));
    const allow = fn.body.find((s) => s.k === "allow");
    if (!allow || allow.k !== "allow" || !isTruthy(this.ev(allow.expr, env))) throw new Halt("forbidden");
    const needs = resolveQueueNeeds(this.prog, effect, fn.params.map((p) => p.name), args, caller);
    const argBytes = encode({ t: "list", xs: args.filter((_, i) => !fn.params[i]?.secret) }).length;
    this.depth++;
    let held: QueueNeed[] | null = null;
    const savedResult = this.effectResult;
    this.effectResult = NONE;
    try {
      const slot = acquireSlots(this.slots, needs, { cap: this.queueCap, depth: this.depth, time: this.time, forced: this.forcedFull });
      if (slot === "wait" || !slot) throw new Halt("busy");
      held = slot;
      if (!this.charge(caller, argBytes)) throw new Halt("quota");
      runStmts(this.stmtHost(), fn.body.filter((s) => s.k !== "allow"), env, this.turnWrites!, as);
      return { ok: true, result: this.effectResult };
    } finally {
      this.effectResult = savedResult;
      this.depth--;
      if (held) this.release(held);
    }
  }

  private pushTurn(): { gateKey: string; then: Value | null; restore: () => void } {
    const readsOn = this.readsOn;
    const turnReads = this.turnReads;
    const turnSchedule = this.turnSchedule;
    const turnDeclassify = this.turnDeclassify;
    const turnGateKey = this.turnGateKey;
    const forcedGateKey = this.forcedGateKey;
    const forcedThen = this.forcedThen;
    const turnForgets = this.turnForgets;
    const turnFiled = this.turnFiled;
    const effectResult = this.effectResult;
    this.readsOn = true;
    this.turnReads = new Map();
    this.turnSchedule = [];
    this.turnDeclassify = NONE;
    this.turnForgets = [];
    this.turnFiled = new Map();
    this.effectResult = NONE;
    this.turnGateKey = "";
    this.forcedGateKey = "";
    this.forcedThen = null;
    return {
      gateKey: turnGateKey || forcedGateKey,
      then: forcedThen,
      restore: () => {
        this.readsOn = readsOn;
        this.turnReads = turnReads;
        this.turnSchedule = turnSchedule;
        this.turnDeclassify = turnDeclassify;
        this.turnGateKey = turnGateKey;
        this.forcedGateKey = forcedGateKey;
        this.forcedThen = forcedThen;
        this.turnForgets = turnForgets;
        this.turnFiled = turnFiled;
        this.effectResult = effectResult;
      },
    };
  }

  private remember(key: string | undefined, outcome: Outcome): Outcome {
    const memo = outcome.ok || (outcome.reject !== undefined && outcome.reject !== "unavailable") || outcome.failure === "forbidden";
    if (key && memo) this.keep(key, outcome);
    return outcome;
  }

  // Every call that committed, by its key, to the event that answered it. The memory of answers is a cache in front
  // of this: an answer that left it is read from the event, and a call is never run a second time.
  private answered = new Map<string, bigint>();

  private reindexCalls() {
    this.answered.clear();
    for (const [key, seq] of this.baseAnswered) this.answered.set(key, seq);
    for (const event of this.log) if (event.call) this.answered.set(memoKeyFor(event.caller, event.call), event.seq);
  }

  private answeredBefore(key: string): Outcome | undefined {
    const seq = this.answered.get(key);
    if (seq === undefined) return undefined;
    const event = seq > 0n ? this.eventAt(seq) : undefined;
    // The events of a call that a compaction replaced are gone, and so is its answer; it is still not run again.
    return event ? { ok: true, result: event.result } : { ok: false, failure: "unavailable" };
  }

  private eventAt(seq: bigint): Event | undefined {
    if (this.base && seq < (this.log[0]?.seq ?? this.seq + 1n)) return this.base.read(seq);
    const first = this.log[0]?.seq ?? 0n;
    const at = this.log[Number(seq - first)];
    return at?.seq === seq ? at : this.log.find((event) => event.seq === seq);
  }

  // The most recent answers are kept, and the oldest go first, so the memory of a long run stays bounded.
  private keep(key: string, outcome: Outcome) {
    this.memo.delete(key);
    this.memo.set(key, outcome);
    if (this.memo.size > MEMO_MAX) this.memo.delete(this.memo.keys().next().value!);
  }

  // What the clock and the gates do is bounded by the program's own schedule, so they are not charged.
  private charge(caller: Value, bytes: number): boolean {
    if (equal(caller, this.clockId) || [...this.gateIds.values()].some((id) => equal(id, caller))) return true;
    const key = idKey(caller);
    const now = this.quotaNow();
    if (!hasRoom(this.usage, `c:${key}`, 1, this.callQuota, now) || !hasRoom(this.usage, `b:${key}`, bytes, this.byteQuota, now)) return false;
    take(this.usage, `c:${key}`, 1, this.callQuota, now);
    take(this.usage, `b:${key}`, bytes, this.byteQuota, now);
    return true;
  }

  // The time a quota fills by: the server's clock, or the world's own time when it has none, as in tests.
  private quotaNow(): number {
    return Number(this.clock?.() ?? this.time);
  }

  // A socket is let in while its address and its person hold fewer than their share open, and a person who is
  // new to this server is one of the new people its address may bring in this hour.
  admit(address: string, token: string): boolean {
    const person = `t:${tokenKey(token)}`;
    const from = `a:${address}`;
    if ((this.sockets.get(from) ?? 0) >= this.socketsPerAddress) return false;
    if ((this.sockets.get(person) ?? 0) >= this.socketsPerPerson) return false;
    if (!this.idOfKey(tokenKey(token)) && !take(this.addresses, address, 1, this.addressQuota, this.quotaNow())) return false;
    this.sockets.set(from, (this.sockets.get(from) ?? 0) + 1);
    this.sockets.set(person, (this.sockets.get(person) ?? 0) + 1);
    return true;
  }

  leave(address: string, token: string) {
    for (const key of [`a:${address}`, `t:${tokenKey(token)}`]) {
      const left = (this.sockets.get(key) ?? 1) - 1;
      if (left > 0) this.sockets.set(key, left);
      else this.sockets.delete(key);
    }
  }

  verifyStamp(effect: string, args: Value[], stamp: { key: string; nonce: string; time: bigint; signature: string }): boolean {
    return verifyOperator(this.operatorKeys, this.nonces, this.clock?.() ?? this.time, this.startedAt, this.operatorWindow, effect, args, stamp, this.givenTenant ?? undefined);
  }

  reload(prog: Program) {
    Object.assign(this, { prog });
    // A declaration renamed while the server runs takes what the old name held, in the state and in the history.
    if (prog.renames.size > 0) {
      this.log = this.log.map((event) => renameEvent(prog.renames, event));
      for (const [old, now] of prog.renames) {
        const value = this.shared.get(old);
        if (value === undefined) continue;
        this.shared.delete(old);
        this.shared.set(now, renameValue(prog.renames, value));
      }
      for (const job of this.pending) job.name = prog.renames.get(job.name) ?? job.name;
      const rename = (name: string) => prog.renames.get(name) ?? name;
      // A gate keeps its identity and the messages it took; a write in the outbox its key; a window its screen.
      for (const [old, now] of prog.renames) {
        const id = this.gateIds.get(old);
        if (id === undefined) continue;
        this.gateIds.delete(old);
        this.gateIds.set(now, id);
      }
      this.gateKeys = new Set([...this.gateKeys].map((key) => renameGateKey(prog.renames, key)));
      // A message is known by the effect it calls: what was done, what was sent, and the hash it was sent with.
      this.doneCross = new Set([...this.doneCross].map((key) => renameCrossKey(prog.renames, key)));
      this.crossHash = new Map([...this.crossHash].map(([key, hash]) => [renameCrossKey(prog.renames, key), hash]));
      for (const job of this.outbox) {
        job.key = renameCrossKey(prog.renames, job.key);
        job.elseName = rename(job.elseName);
        job.thenName = rename(job.thenName);
        if (job.exec) {
          job.exec.db = rename(job.exec.db);
          job.name = `${job.exec.db}.exec`;
        } else job.name = rename(job.name);
      }
      // Their keys changed, so the box finds them again by the new ones.
      this.outbox = Outbox.from(this.outbox);
      this.baseAnswered = new Map([...this.baseAnswered].map(([key, seq]) => [renameAnswered(prog.renames, key), seq]));
      this.reindexCalls();
      for (const state of this.sessions.values()) {
        state.screen = rename(state.screen);
        for (const step of state.stack) step.screen = rename(step.screen);
      }
    }
    this.nameCallers();
    this.flow.calls.clear();
    this.flow.names.clear();
  }

  // The callers the program names, by their identities now: the clock, the operator, and each gate, which a log read
  // gives the identity it had, and a reload its new name, or its own when it is new. The window told who
  // called, `skelpy why`, and the conditions of rows read them here.
  private nameCallers() {
    for (const gate of this.prog.gates) if (!this.gateIds.has(gate.name)) this.gateIds.set(gate.name, gateId(gate.name));
    this.flow.identities = new Map([["clock", this.clockId], ["operator", this.operatorId], ...this.prog.gates.map((gate): [string, Value] => [gate.name, this.gateIds.get(gate.name)!])]);
  }

  private evBound(e: SExpr, env: Env): { value: Value; binds: [string, Value][] } {
    return evalBound(e, env, this.hooks());
  }

  private ev(e: SExpr, env: Env): Value {
    return evalExpr(e, env, this.hooks());
  }

  private hooks(): EvalHooks {
    return {
      idNew: () => this.newId(),
      versions: this.prog.version,
      textMax: this.textMax,
      onRead: (name) => {
        if (!this.readsOn || !this.prog.shared.has(name) || this.turnReads.has(name)) return;
        this.turnReads.set(name, this.seq);
      },
      declassify: (expr, value) => this.declassify(expr, value),
      onAggregate: (expr, rows, each) => {
        // The rows that went into a sum or a count, each known by a hash in which a person's values are sealed. Every
        // row a mean reads moves it, a zero too.
        const counted = expr.k === "map" && expr.agg === "mean" ? rows : rows.filter((_, i) => {
          const value = each[i]!;
          return value.t === "bool" ? value.v : value.t === "int" ? value.n !== 0n : value.t === "money" ? value.cents !== 0n : true;
        });
        this.aggregates.set(expr, { collection: expr.k === "map" && expr.list.k === "name" ? expr.list.n : "", rows: counted.map((row) => this.hashArgs([row])) });
      },
      query: (recv, sql, params, read) => this.query(recv, sql, params, read),
      outside: (recv, method, args, kind) => this.outside(recv, method, args, kind),
      verify: (recv, text) => this.verifySecret(recv, text),
      isMessage: (name) => this.prog.messages.has(name),
      message: (name, args, env) => this.projectMessage(name, args, env),
      forgotten: (id) => this.forgotten(id),
      pure: (name, args, scope) => this.runPure(name, args, scope),
    };
  }

  private pureDepth = 0;

  // A pure sees its arguments and the shared state, and nothing else of the one that calls it.
  private runPure(name: string, args: Value[], scope: Env): Value | undefined {
    const pure = this.prog.pures.get(name);
    if (!pure) return undefined;
    if (this.pureDepth >= 32) throw new Error(`${name} calls pures too deep`);
    const env: Env = new Map();
    for (const shared of this.prog.shared.keys()) {
      const value = scope.get(shared);
      if (value) env.set(shared, value);
    }
    pure.params.forEach((param, index) => env.set(param.name, args[index] ?? NONE));
    this.pureDepth++;
    try {
      return this.ev(pure.body, env);
    } finally {
      this.pureDepth--;
    }
  }

  private projectMessage(name: string, args: Value[], env: Env): Value {
    const message = this.prog.messages.get(name);
    const raw = args[0];
    const row = raw?.t === "some" ? raw.v : raw;
    if (!message || args.length !== 1 || row?.t !== "rec") throw new Halt("unavailable");
    const record = this.prog.records.get(message.of);
    const allowEnv = new Map(env);
    for (const [key, value] of row.f) allowEnv.set(key, reveal(value) ?? value);
    if (message.allow && !isTruthy(this.ev(message.allow, allowEnv))) throw new Halt("forbidden");
    const fields: Record<string, Value> = {};
    for (const fieldName of message.fields) {
      const found = row.f.find((pair) => pair[0] === fieldName)?.[1];
      if (!found) continue;
      const decl = record?.fields.find((item) => item.name === fieldName);
      if (decl?.personal && found.t !== "personal") {
        const subject = reveal(row.f.find((pair) => pair[0] === decl.personal)?.[1]) ?? NONE;
        fields[fieldName] = { t: "personal", subject, v: found };
      } else fields[fieldName] = found;
    }
    return { ...rec(fields), type: message.of, ...(row.ver ? { ver: row.ver } : {}) };
  }

  // A total is published when at least `declassifyMin` rows went into it, and when the rows that went into it differ
  // from those of every earlier release of the same line by as many: two totals that differ by one row would say
  // that row. The rows of each release are kept in its event, so this holds after a restart. Too few is `too_few`.
  private aggregates = new Map<SExpr, { collection: string; rows: string[] }>();
  // The rows of each release, by its line, and the deliveries other logs acknowledged: kept as events come, so a
  // commit does not read the history for them.
  private released = new Map<string, Set<string>[]>();
  private deliveries: Delivery[] = [];

  private noteHistory(event: Event) {
    const release = event.declassify;
    if (release?.t === "rec") {
      const key = field(release, "key");
      if (key?.t === "text") {
        const rows = new Set(((field(release, "contributors") as { xs?: Value[] })?.xs ?? []).flatMap((item) => (item.t === "text" ? [item.s] : [])));
        this.released.set(key.s, [...(this.released.get(key.s) ?? []), rows]);
      }
    }
    this.deliveries = foreignDeliveries([event], this.deliveries);
  }

  private declassify(expr: SExpr, value: Value): Value {
    const stat = this.aggregates.get(expr);
    if (!stat) throw new Halt("forbidden");
    const key = `${stat.collection}@${expr.span.line}:${expr.span.col}`;
    const rows = new Set(stat.rows);
    if (rows.size < this.declassifyMin) throw new Halt("too_few");
    for (const before of this.released.get(key) ?? []) {
      let differ = 0;
      for (const row of rows) if (!before.has(row)) differ++;
      for (const row of before) if (!rows.has(row)) differ++;
      if (differ < this.declassifyMin) throw new Halt("too_few");
    }
    const last = this.declassifyAt.get(stat.collection);
    if (this.declassifyEvery > 0 && last !== undefined && this.time - last < BigInt(this.declassifyEvery)) throw new Halt("quota");
    this.declassifyAt.set(stat.collection, this.time);
    this.turnDeclassify = rec({
      collection: vtext(stat.collection),
      rows: vint(BigInt(rows.size)),
      result: value,
      key: vtext(key),
      contributors: { t: "list", xs: [...rows].map((row) => vtext(row)) },
    });
    return value;
  }

  private release(needs: QueueNeed[]) {
    releaseSlots(this.slots, needs);
    if (this.waiters.length && !this.turnWrites) this.pump();
  }

  private pump() {
    const queued = this.waiters.splice(0);
    for (const job of queued) {
      if (waitExpired(job.at, job.wall, this.time)) {
        const outcome: Outcome = { ok: false, failure: "busy" };
        this.lastOutcome = outcome;
        job.resolve?.(outcome);
        continue;
      }
      const outcome = this.inTenant(job.tenant, () => this.call(job.effect, job.as, job.args, job.callerId, job.callId, job.stamp, job.live));
      this.lastOutcome = outcome;
      // One that waits again, behind another call or for a database, is answered when it ends, and not now.
      if (outcome.ok === false && outcome.until) {
        if (job.resolve) void outcome.until.then(job.resolve);
        continue;
      }
      if (outcome.ok === false && outcome.waiting) {
        const again = this.waiters.at(-1);
        if (again && job.resolve) again.resolve = job.resolve;
        continue;
      }
      job.resolve?.(outcome);
    }
  }

  // What a window sets: a `local` or a `presence` of the screen it is on, of the kind the checker found for it,
  // and of bounded size. Anything else is not from a window of this program, and the answer says what is wrong.
  windowValueError(session: string, name: string, value: Value): string | null {
    const state = this.sessions.get(session);
    if (!state) return "no session";
    const kept = this.prog.windows.get(state.screen)?.get(name);
    if (!kept) return `${name} is not a local or a presence of screen ${state.screen}`;
    const wrong = windowValueError(this.prog, value, kept.ty);
    if (wrong) return `${name} is ${wrong}`;
    const size = encode(value).length;
    if (size > WINDOW_VALUE_MAX) return `${name} is ${size} bytes, and a window keeps at most ${WINDOW_VALUE_MAX}`;
    return null;
  }

  // `=` in an effect changes the name on the caller's window when the screen it is on keeps that name.
  // The compiler has checked that some screen keeps it and that the kind fits each one that does.
  setLocal(session: string, name: string, value: Value) {
    const state = this.sessions.get(session) ?? (this.session(session), this.sessions.get(session)!);
    if (!this.prog.windows.get(state.screen)?.has(name)) return;
    if (state.presence.has(name)) state.presence.set(name, value);
    else state.locals.set(name, value);
    // Nothing of the program's state changed: the window is sent what it set, and what its screen works out from it,
    // and the others on its screen work out a presence for themselves. What a commit changed and the windows have
    // not been sent yet stays, so a window that sets a value between a commit and its patches loses none of them.
    if (state.presence.has(name)) this.lastChanged = { ...this.lastChanged, [name]: value, presence: rec({ count: vint(0) }) };
    publishSession(this.surface(), session, { [name]: value });
  }

  runTests(): string[] {
    const failures: string[] = [];
    for (const test of this.prog.tests) {
      const world = new World(this.prog);
      try {
        world.execTest(test.body);
      } catch (err) {
        failures.push(`${test.name}: ${err instanceof Error ? err.message : String(err)}`);
      } finally {
        world.removeTestDatabases();
      }
    }
    return failures;
  }

  // The databases the tests gave their connections, each removed when its test ends.
  private testDatabases: { name: string; remove: () => void }[] = [];

  testDatabase(name: string, sql: string | undefined) {
    if (sql === undefined) throw new Error(`the statements of ${name}'s database were not read: give its file to skelpy test, which reads it beside the test`);
    const made = testDatabase(sql);
    void this.drivers.get(name)?.close?.();
    this.testDatabases.push({ name, remove: made.remove });
    this.drivers.set(name, made.driver);
  }

  removeTestDatabases() {
    for (const made of this.testDatabases.splice(0)) {
      this.drivers.delete(made.name);
      made.remove();
    }
  }

  snapshot(session: string, full = true): Value {
    return projectSnapshot(this.surface(), session, full);
  }

  screenPayload(name: string): Value {
    return screenDocument(this.surface(), name);
  }

  reconnect(session: string, cursor: bigint): Value {
    return reconnectView(this.surface(), session, cursor);
  }

  // The first screen, or for a program that has none, as a library with tests, a screen that shows nothing, so
  // its tests open sessions and call effects as any program's do.
  private homeScreen(): Item & { k: "screen" } {
    return homeOf(this.prog) ?? NO_SCREEN;
  }

  private screenFor(session: string): Item & { k: "screen" } {
    const name = this.sessions.get(session)?.screen ?? this.screen;
    const screen = this.prog.screens.get(name) ?? this.homeScreen();
    return screen;
  }

  // A test runs line by line, and after each line every invariant of the program holds.
  execTest(body: Stmt[]) {
    const env = this.testEnv();
    for (const stmt of body) {
      this.testLine(stmt, env);
      const broken = this.brokenInvariant();
      if (broken) throw new Error(`${broken}, after line ${stmt.span.line}`);
    }
  }

  // What a test's lines are run in, and one line of it: `skelpy test --simulate` runs them one by one, with what
  // a server meets between them.
  testEnv(): Env {
    return this.env(NONE);
  }

  // A line reads the state as it is now: what the clock ran and the messages delivered since the last call too.
  testLine(stmt: Stmt, env: Env) {
    this.sync(env);
    runStmts(this.stmtHost(), [stmt], env, [], "test");
  }

  // The first invariant that does not hold of the state now, said as it is written; null when they all hold. `seen`
  // reads it as this node's windows do, with the other nodes' copies, for a test run on many nodes once every copy
  // came.
  brokenInvariant(seen = false): string | null {
    for (const rule of this.prog.invariants) {
      let held: Value;
      try {
        const env = this.env(NONE);
        if (seen) for (const [name, value] of this.visibleShared()) env.set(name, value);
        held = this.ev(rule.expr, env);
      } catch (err) {
        return `invariant ${rule.text} could not be read: ${err instanceof Error ? err.message : String(err)}`;
      }
      if (!isTruthy(held)) return `invariant ${rule.text} does not hold`;
    }
    return null;
  }

  // What is outside the program and not in a log, its databases and the writes they took, taken from another world:
  // one started again, or another node of a test on many nodes, which reaches the same databases.
  shareOutside(other: World) {
    this.databases = other.databases;
    this.memoryDone = other.memoryDone;
    this.drivers = other.drivers;
    this.testDatabases = other.testDatabases;
  }

  // The same program, started again from this one's log, as a server that stopped and started: what was in memory
  // and not in the log is gone, and the outbox and the jobs are read back from the log. What is outside the
  // program stays: its databases, and the windows of a test, which are its people.
  restarted(): World {
    const next = new World(this.prog, undefined, { ids: this.idSource, ...(this.placed ? { node: this.placed } : {}) });
    // The keys are not in the log, and stay where they are kept, as they do for a server that starts again.
    next.keys = this.keys;
    next.autoDeliver = this.autoDeliver;
    next.starts = this.starts;
    next.loadLog(this.exportLog());
    next.shareOutside(this);
    next.dataDir = this.dataDir;
    for (const [name, state] of this.sessions) if (!state.remote) next.session(name, state.id);
    // The people of a test were given their identities in memory, and keep them: no identity is handed out twice.
    next.nextId = Math.max(next.nextId, this.nextId);
    next.lastOutcome = this.lastOutcome;
    return next;
  }

  private bindRuntime(env: Env) {
    env.set("now", vint(this.turnTime ?? this.time));
    env.set("clock", this.clockId);
    env.set("operator", this.operatorId);
    for (const [name, id] of this.gateIds) env.set(name, id);
    for (const [name, value] of this.secrets) env.set(name, value);
  }

  private invoke(stmt: { name: string; args: SExpr[]; as?: string; in?: SExpr }, env: Env, session: string): Value {
    const as = stmt.as ?? this.forcedAs ?? lastWindow(this.sessions) ?? session;
    if (stmt.as) this.session(stmt.as);
    const args = stmt.args.map((arg) => this.ev(arg, env));
    // In a test block `as operator` is the operator, the same name the program reads in `allow`.
    const caller = stmt.as === "operator" ? this.operatorId : stmt.as ? undefined : this.forcedCaller;
    const place = stmt.in ? this.ev(stmt.in, env) : undefined;
    const node = this.router ? this.inTenant(place, () => this.routeOf(stmt.name, as, args, caller)) : null;
    const outcome = node && this.router ? this.router(node, this.routed(stmt.name, as, caller ?? this.session(as), args, place ?? this.tenantOfSession(as))) : this.inTenant(place, () => this.call(stmt.name, as, args, caller));
    this.lastOutcome = outcome;
    if (outcome.ok) this.sync(env);
    return outcome.ok ? outcome.result : NONE;
  }

  // A job of `after` is done when an event says so, in memory as in the log. One that commits is done. One
  // that is refused for good (a `reject`, a refused `allow`, a line that cannot be carried out) is written as
  // an event of the clock that changes nothing, so a restart does not run it again. One that could not run now
  // (`busy`, `quota`) waits, longer each time, and the server log says so.
  // The jobs of `after` whose call waits for a database: they stay in `pending` until the call ends, and are not run
  // again meanwhile.
  private inFlight = new Set<PendingJob>();

  // The commits of one pass of the clock are one change to the people watching, as those of a delivery are, so the
  // patches that follow carry what each of them changed.
  private fireDue() {
    const outer = this.carrying;
    this.carrying = true;
    try {
      this.fireJobs();
    } finally {
      this.carrying = outer;
    }
  }

  // In a world without a clock, the time the clock's pass is at, which the events it makes are stamped with.
  private dueNow: bigint | null = null;

  // The earliest time a job of `after` or of `every` is due.
  private jobDue(): bigint | null {
    let due: bigint | null = null;
    for (const job of this.pending) if (!this.inFlight.has(job) && (due === null || job.at < due)) due = job.at;
    for (const job of this.everyNext) if (job.ms > 0 && (due === null || job.at < due)) due = job.at;
    return due;
  }

  private fireJobs() {
    // What is due by the time the pass started runs in it: what the pass schedules, or makes due by moving the
    // time with its own events, runs in the next.
    const now = this.dueNow ?? this.time;
    const due = this.pending.filter((job) => job.at <= now && !this.inFlight.has(job));
    for (const job of due) {
      // On a node of a cluster, a job whose domain is another node's is sent there as a message.
      const node = this.placed?.nodeOfCall(job.name, job.args, this.clockId, job.tenant ?? null);
      if (node && node !== this.placed!.self) {
        this.sendJob(job);
        continue;
      }
      const before = this.seq;
      const outcome = this.inTenant(job.tenant ?? null, () => this.call(job.name, "clock", job.args, this.clockId));
      if (outcome.ok === false && outcome.until) {
        this.inFlight.add(job);
        void outcome.until.then((final) => {
          this.inFlight.delete(job);
          if (!this.pending.includes(job)) return;
          this.pending = this.pending.filter((item) => item !== job);
          this.retries.delete(job);
          if (!final.ok) this.settle(job, final);
          // What it scheduled may be due sooner than the server's clock is set, and what it wrote is to be shown.
          this.wake?.();
        });
        continue;
      }
      if (this.seq > before) {
        this.pending = this.pending.filter((item) => item !== job);
        this.retries.delete(job);
        continue;
      }
      if (outcome.failure === "busy" || outcome.failure === "quota") {
        const tries = (this.retries.get(job) ?? 0) + 1;
        this.retries.set(job, tries);
        job.at = this.time + BigInt(Math.min(1000 * 2 ** tries, 3_600_000));
        this.serverLog(`${job.name} could not run (${outcome.failure}), and runs again in ${Number(job.at - this.time) / 1000} s`);
        continue;
      }
      this.pending = this.pending.filter((item) => item !== job);
      this.retries.delete(job);
      this.settle(job, outcome);
    }
    for (const job of this.everyNext) {
      if (job.ms <= 0) continue;
      // Each time that came while the clock moved runs once. A time of day that came while the server was down was
      // set to now by startClock, so it runs once and not once for each day.
      while (job.at <= now) {
        const env = this.env(this.clockId);
        const args = job.args.map((arg) => this.ev(arg, env));
        // On a node of a cluster, a job of `every` runs on one node: its domain's, or for one that touches none, the
        // node its name falls on.
        if (!this.everyHere(job, args)) {
          job.at = job.daily ? nextEvery(job, job.at) : job.at + BigInt(job.ms);
          continue;
        }
        if (!job.daily) {
          // A call that waits for a database ends on its own, and the next period is not held for it.
          const outcome = this.call(job.name, "clock", args, this.clockId);
          if (outcome.ok === false && outcome.until) void outcome.until.then(() => this.wake?.());
          job.at += BigInt(job.ms);
          continue;
        }
        // A run at a time of day is written to the log whether it commits or not, with the job it was, so that a
        // restart knows the day's run happened and does not run it again.
        const before = this.seq;
        this.runningEvery = job.daily.key;
        let outcome: Outcome;
        try {
          outcome = this.call(job.name, "clock", args, this.clockId);
        } finally {
          this.runningEvery = null;
        }
        const key = job.daily.key;
        if (outcome.ok === false && outcome.until) {
          void outcome.until.then((final) => {
            if (!final.ok) this.refused(job.name, args, final, [everyMark(key)]);
            this.wake?.();
          });
        } else if (this.seq === before) this.refused(job.name, args, outcome, [everyMark(key)]);
        job.at = nextEvery(job, job.at);
      }
    }
  }

  // A job of `after` without a key, due here, whose domain is another node's: this node stops it and sends it there
  // as a message with a key of its own, by one event, so it is sent once and runs once there.
  private sendJob(job: PendingJob) {
    const stop = rec({ op: vtext("stop"), name: vtext(job.name), args: { t: "list", xs: job.args } });
    const sent = rec({
      op: vtext("after"),
      name: vtext(job.name),
      args: { t: "list", xs: job.args },
      at: vint(this.time),
      key: vtext(`job|${this.seq + 1n}|${job.name}`),
      hash: vtext(this.hashArgs(job.args)),
      from: vtext(this.worldId),
      undo: vtext(""),
      undoArgs: { t: "list", xs: [] },
      ...(job.tenant ? { tenant: job.tenant } : {}),
    });
    const subjects: Value[] = [];
    for (const arg of job.args) personalSubjects(arg, subjects);
    if (this.markEvent("sent", subjects, "", [stop, sent])) this.pending = applySchedule([stop], this.pending);
  }

  private everyHere(job: EveryJob, args: Value[]): boolean {
    if (!this.placed) return true;
    const domain = domainOf(placeOf(this.prog).routes.get(job.name), args, this.clockId, null);
    return nodeOf(this.placed.names, domain ?? groupDomain(`every:${job.daily?.key ?? job.name}`)) === this.placed.self;
  }

  // The names an effect reads: shared state, then the names the language binds, so nothing covers them.
  // What a window keeps is not among them: an effect does not read a `local` or a `presence`.
  private env(caller: Value): Env {
    const env = this.ownShared();
    // A replica is a copy that may be old: on a node, the copy of the node that holds it.
    if (this.placed) for (const name of this.replicas()) env.set(name, this.withCopies(name, env.get(name)!));
    env.set("caller", caller);
    this.bindRuntime(env);
    this.scoped(env);
    if (this.place?.k === "inside" && this.isPerson(caller) && !isMember(this.prog, this.shared, this.place.id, caller)) env.set("anyone", vbool(false));
    return env;
  }

  // Whether a caller is a person, and not the clock, the operator, or a gate.
  private isPerson(caller: Value): boolean {
    return !equal(caller, this.clockId) && !equal(caller, this.operatorId) && !this.prog.gates.some((gate) => equal(caller, this.gateIds.get(gate.name) ?? NONE));
  }

  // The collections of an organisation as the call reads them, in its place: only its rows inside one, none outside
  // any. What the call wrote itself is read as it wrote it.
  private scoped(env: Env) {
    const tenant = this.prog.tenant;
    const place = this.place;
    if (!tenant || !place) return;
    if (place.k === "inside") env.set("tenant", place.id);
    for (const name of [...tenant.organisations, ...tenant.scoped.keys()]) {
      if (this.draft?.has(name)) continue;
      const value = env.get(name);
      if (value) env.set(name, viewOf(tenant, name, value, place));
    }
  }

  // The messages a call sends, each with the organisation it runs in: the call's own inside one, and the one it made
  // outside any. Across them, the one the message names, `after ... in org`, as one sent outside any may too.
  private stamped(ops: Value[], writes: [string, Value][]): Value[] {
    const tenant = this.prog.tenant;
    const place = this.place;
    if (!tenant || !place) return ops;
    const fresh = place.k === "outside" ? made(tenant, writes, this.shared.get(tenant.collection)) : [];
    const id = place.k === "inside" ? place.id : fresh.length === 1 ? fresh[0]! : null;
    if (!id) return ops;
    const stamp = (op: Value) => (op.t === "rec" && (textOf(op, "op") === "after" || textOf(op, "op") === "then") && !field(op, "tenant") ? { ...op, f: [...op.f, ["tenant", id] as [string, Value]] } : op);
    return ops.map(stamp);
  }

  // What a call wrote of the collections of an organisation, put back among the rows it did not see. One that wrote a
  // row that is not its own is refused, and the server log says which.
  private putBack(writes: [string, Value][]) {
    const tenant = this.prog.tenant;
    const place = this.place;
    if (!tenant || !place) return;
    const fresh = place.k === "outside" ? made(tenant, writes, this.shared.get(tenant.collection)) : [];
    for (const item of writes) {
      const whole = this.shared.get(item[0]) ?? { t: "list" as const, xs: [] };
      const merged = mergeInto(tenant, item[0], whole, viewOf(tenant, item[0], whole, place), item[1], place, fresh);
      if (typeof merged === "string") throw new Halt("forbidden", `${merged}, which the call does not write`);
      item[1] = merged;
    }
  }

  // The state this node holds, with what the call now running wrote: what an effect reads.
  private ownShared(): Env {
    const env: Env = new Map();
    const state = this.at === null ? this.shared : this.folded(this.at);
    for (const [name, value] of state) env.set(name, value);
    if (this.at === null && this.draft) for (const [name, value] of this.draft) env.set(name, value);
    return env;
  }

  // What a window reads: on a node, what it holds and the copy of what the other nodes hold, which may be a moment
  // old (docs/design/domains.md).
  private visibleShared(): Env {
    const env = this.ownShared();
    if (!this.placed || !this.copies.size || this.at !== null) return env;
    for (const [name, value] of env) env.set(name, this.withCopies(name, value));
    return env;
  }

  // ---- the copy of the other nodes

  // For each other node, what of its state this node last received, and the number of its last commit in it.
  private copies = new Map<string, { seq: bigint; values: Map<string, Value> }>();
  // Changes when a copy does, so a window worked out from the copy is worked out again.
  private copyGen = 0n;
  private merged = new Map<string, { own: Value; gen: bigint; value: Value }>();

  private replicas(): string[] {
    return [...this.prog.shared.values()].filter((shared) => shared.replicaOf).map((shared) => shared.name);
  }

  // A name as a window reads it on a node: a collection is the rows of every node, this node's and the others'
  // copies, node by node in the order of their names, so a window at any node lists them in the same order; a value
  // another node holds is its copy.
  private withCopies(name: string, own: Value): Value {
    if (!this.copies.size) return own;
    const kept = this.merged.get(name);
    if (kept && kept.own === own && kept.gen === this.copyGen) return kept.value;
    let value = own;
    const self = this.placed!.self;
    const nodes = [...this.copies.keys()].sort();
    if (own.t === "list") {
      const xs: Value[] = [];
      for (const node of [...nodes, self].sort()) {
        const rows = node === self ? own : this.copies.get(node)!.values.get(name);
        if (rows?.t === "list") xs.push(...rows.xs);
      }
      value = { t: "list", xs };
    } else {
      for (const node of nodes) {
        const copy = this.copies.get(node)!.values.get(name);
        if (copy) value = copy;
      }
    }
    this.merged.set(name, { own, gen: this.copyGen, value });
    return value;
  }

  private forgetInCopies(id: Value) {
    if (!this.copies.size) return;
    for (const held of this.copies.values()) for (const [name, value] of held.values) held.values.set(name, redactValue(value, id));
    this.copyGen += 1n;
  }

  // The windows of this node that are present, as another node shows them in its `presence`: each with its person,
  // its place, and what it says there.
  presenceSummary(): Value {
    const xs: Value[] = [];
    for (const name of [...this.present].sort()) {
      const state = this.sessions.get(name);
      if (!state || state.remote) continue;
      xs.push(rec({
        name: vtext(name),
        id: state.id,
        screen: vtext(state.screen),
        args: { t: "list", xs: state.args },
        tenant: state.tenant ?? NONE,
        presence: rec(Object.fromEntries(state.presence)),
      }));
    }
    return { t: "list", xs };
  }

  // What another node said of its windows: they are here, for `presence`, in place of what it said before, and the
  // windows here are told.
  applyPresence(node: string, summary: Value, now = Date.now()) {
    if (!this.placed || node === this.placed.self || !this.placed.names.includes(node) || summary.t !== "list") return;
    this.presenceSaid.set(node, now);
    this.dropPresence(node);
    const prefix = `@${node}/`;
    for (const window of summary.xs) {
      const name = field(window, "name");
      const id = field(window, "id");
      const screen = field(window, "screen");
      const args = field(window, "args");
      const tenant = field(window, "tenant");
      const presence = field(window, "presence");
      // A window is on a screen of the program, or, of a program with none, on the screen that shows nothing.
      const known = screen?.t === "text" && (this.prog.screens.has(screen.s) || screen.s === this.homeScreen().name);
      if (name?.t !== "text" || !id || !known || args?.t !== "list" || presence?.t !== "rec") continue;
      const phantom = `${prefix}${name.s}`;
      this.sessions.set(phantom, {
        id,
        locals: new Map(),
        presence: new Map(presence.f),
        cursor: 0n,
        screen: screen.s,
        args: args.xs,
        ...(tenant && tenant.t !== "none" ? { tenant } : {}),
        stack: [],
        scroll: new Map(),
        mode: "connected",
        remote: node,
      });
      this.present.add(phantom);
    }
    this.copyGen += 1n;
    this.lastChanged = { ...this.lastChanged, presence: rec({ count: vint(0) }) };
  }

  // When each other node last said which of its windows are present.
  private presenceSaid = new Map<string, number>();

  // The windows of another node, as it said them, gone from here: the screens they were on.
  private dropPresence(node: string): string[] {
    const prefix = `@${node}/`;
    const screens = new Set<string>();
    for (const [name, state] of [...this.sessions]) {
      if (!name.startsWith(prefix)) continue;
      screens.add(state.screen);
      this.sessions.delete(name);
      this.present.delete(name);
    }
    return [...screens];
  }

  // A node says its windows at least every ten seconds; one that has not for thirty is down, or cut off from this
  // one, and its windows are no longer counted here. The screens whose presence changed, for their windows to be told.
  expirePresence(now = Date.now()): string[] {
    const screens = new Set<string>();
    for (const [node, at] of [...this.presenceSaid]) {
      if (now - at < PRESENCE_SAID_MS) continue;
      this.presenceSaid.delete(node);
      for (const screen of this.dropPresence(node)) screens.add(screen);
    }
    return [...screens];
  }

  // The number of the last commit of a node that this node's copy holds: 0 when it holds none.
  copySeq(node: string): bigint {
    return this.copies.get(node)?.seq ?? 0n;
  }

  // Changes whenever a window's view of the state may have changed: a commit here, or a copy that came.
  get viewSeq(): bigint {
    return (this.seq << 32n) + this.copyGen;
  }

  // What this node holds, for the copy of another node that has its commits up to `since`: the rows and the values
  // the commits after it wrote, each as it is now, or, when the copy holds nothing or the commits are not all in
  // memory, all of it. Null when the other node is up to date.
  copyFor(since: bigint): Value | null {
    if (!this.placed || since >= this.seq) return null;
    const plan = placeOf(this.prog);
    const holds = (name: string) => {
      const place = plan.names.get(name);
      return place?.k === "row" || place?.k === "org" || (place?.k === "group" && nodeOf(this.placed!.names, groupDomain(place.name)) === this.placed!.self);
    };
    const first = this.log[0]?.seq ?? this.seq + 1n;
    // A forget clears what it clears without saying each row, so a copy after one is all of it.
    const forgot = (event: Event) => event.name === "forget" || listOf(event.schedule).some((op) => textOf(op, "op") === "forget");
    const whole = since === 0n || first > since + 1n || this.log.some((event) => event.seq > since && forgot(event));
    const values: [string, Value][] = [];
    const rows: Value[] = [];
    if (whole) {
      for (const [name, value] of this.shared) if (holds(name)) values.push([name, value]);
    } else {
      const names = new Set<string>();
      const ids = new Map<string, Value[]>();
      for (const event of this.log) {
        if (event.seq <= since || event.writes.t !== "rec") continue;
        for (const [name, written] of event.writes.f) {
          if (!holds(name)) continue;
          const patched = field(written, "rows");
          if (patched?.t === "list" && plan.names.get(name)?.k !== "group") {
            const list = ids.get(name) ?? [];
            for (const patch of patched.xs) list.push(field(patch, "id")!);
            ids.set(name, list);
          } else names.add(name);
        }
      }
      for (const name of names) values.push([name, this.shared.get(name)!]);
      for (const [name, list] of ids) {
        if (names.has(name)) continue;
        const current = this.shared.get(name);
        const xs = current?.t === "list" ? current.xs : [];
        const seen = new Set<string>();
        for (const id of list) {
          if (seen.has(idKey(id))) continue;
          seen.add(idKey(id));
          const at = rowAt(xs, id);
          rows.push(rec({ name: vtext(name), id, row: at < 0 ? NONE : { t: "some", v: xs[at]! } }));
        }
      }
    }
    return rec({ since: vint(since), seq: vint(this.seq), whole: vbool(whole), values: rec(Object.fromEntries(values)), rows: { t: "list", xs: rows } });
  }

  // A copy another node sent: kept when it follows the one this node holds, or when it is whole; one made for a copy
  // this node does not hold, as after it started again, is not, and the answer tells the other node what it holds.
  // The windows are told what changed. The answer is the number of the commit the copy now holds.
  applyCopy(node: string, copy: Value): bigint {
    if (!this.placed || node === this.placed.self || !this.placed.names.includes(node)) return 0n;
    const seq = field(copy, "seq");
    const since = field(copy, "since");
    const whole = field(copy, "whole");
    const values = field(copy, "values");
    const rows = field(copy, "rows");
    if (seq?.t !== "int" || whole?.t !== "bool" || values?.t !== "rec" || rows?.t !== "list") return this.copySeq(node);
    const held = this.copies.get(node) ?? { seq: 0n, values: new Map<string, Value>() };
    if (seq.n <= held.seq) return held.seq;
    if (!whole.v && (since?.t !== "int" || since.n !== held.seq)) return held.seq;
    if (whole.v) held.values = new Map();
    const changed: Record<string, Value> = {};
    for (const [name, value] of values.f) {
      if (!this.prog.shared.has(name)) continue;
      held.values.set(name, value);
      changed[name] = value;
    }
    for (const patch of rows.xs) {
      const name = field(patch, "name");
      const id = field(patch, "id");
      const row = field(patch, "row");
      if (name?.t !== "text" || !id || !row || !this.prog.shared.has(name.s)) continue;
      const list = held.values.get(name.s);
      const xs = list?.t === "list" ? [...list.xs] : [];
      const at = rowAt(xs, id);
      if (row.t === "some") {
        if (at < 0) xs.push(row.v);
        else xs[at] = row.v;
      } else if (at >= 0) xs.splice(at, 1);
      const value: Value = { t: "list", xs };
      held.values.set(name.s, value);
      changed[name.s] = value;
    }
    held.seq = seq.n;
    this.copies.set(node, held);
    this.copyGen += 1n;
    this.lastChanged = this.carrying ? { ...this.lastChanged, ...changed } : changed;
    // A window here in an organisation the other node took away goes home, as one on that node does.
    const tenant = this.prog.tenant;
    if (tenant && changed[tenant.collection]) {
      const seen = listOf(this.visibleShared().get(tenant.collection));
      for (const [name, state] of this.sessions) {
        if (!state.remote && state.tenant && rowAt(seen, state.tenant) < 0) this.go(name, this.homeScreen().name, [], false);
      }
    }
    return held.seq;
  }

  arrive(name: string, cursor: bigint) {
    this.session(name);
    const state = this.sessions.get(name)!;
    state.mode = cursor > 0n && cursor < this.seq ? "late" : "caught_up";
    this.present.add(name);
  }

  // The languages a window's browser prefers, of which the texts of its views are given in the first they have. A
  // window says at most a few, each a short tag.
  speaks(name: string, languages: string[]) {
    this.session(name);
    this.sessions.get(name)!.languages = languages.filter((one) => /^[A-Za-z]{2,3}(-[A-Za-z0-9]{1,8}){0,3}$/.test(one)).slice(0, 8);
  }

  markCaughtUp(name: string) {
    const state = this.sessions.get(name);
    if (state && state.mode !== "suspended") state.mode = "caught_up";
  }

  // Whether a window may be at a screen: in a program with a tenant, a screen of an organisation is open to its
  // members, and to a guest when its allow reads a relation across organisations; then the screen's allow, which
  // reads `tenant` as the window's organisation.
  private screenAllowed(session: string, screen: Item & { k: "screen" }, args: Value[], tenant = this.sessions.get(session)?.tenant): boolean {
    const into = this.tenantOf(screen, tenant);
    if (into === false) return false;
    // A window decides by the members as the node's windows see them: on a node of a cluster, an organisation's
    // members are on its node, and the others read their copy.
    const guest = !!into && !isMember(this.prog, this.seenMembers(), into, this.sessions.get(session)?.id ?? NONE);
    if (guest && !readsGuests(this.prog, screen.allow)) return false;
    return allowScreen(this.sessions, session, screen, args, this.visibleShared(), (env) => {
      this.bindRuntime(env);
      if (into) env.set("tenant", into);
      if (screen.allow) this.scopeTo(env, into || null, freeNames(screen.allow));
      if (guest) env.set("anyone", vbool(false));
    }, (expr, env) => this.ev(expr, env));
  }

  // The collections of an organisation as a window in it reads them in a condition: its rows alone, as an effect
  // reads them, so a relation, a row, or a count a view's or a screen's allow reads is of the window's organisation.
  // `names` are the ones read so; the rows of a flow are its organisation's by its own condition (runtime/tenant.ts
  // `keptTo`). A window outside any reads them as they are, through the flows that say which of their rows it sees.
  scopeTo(env: Env, tenant: Value | null, names: Iterable<string>) {
    const kept = this.prog.tenant;
    if (!kept || !tenant) return;
    for (const name of names) {
      const value = env.get(name);
      if (value && (kept.organisations.has(name) || kept.scoped.has(name))) env.set(name, viewOf(kept, name, value, { k: "inside", id: tenant }));
    }
  }

  // The members of the organisations as a window of this node sees them.
  private seenMembers(): Map<string, Value> {
    return this.placed && this.copies.size ? this.visibleShared() : this.shared;
  }

  // Whether a window is a guest's: in an organisation its person is not a member of, let in by a relation across
  // organisations. Its flows send what a relation across organisations lets it see, and nothing else.
  private guest(session: string): boolean {
    const state = this.sessions.get(session);
    return !!this.prog.tenant && !!state?.tenant && !isMember(this.prog, this.seenMembers(), state.tenant, state.id);
  }

  // The organisation a window at a screen is in: none for a screen outside any, or of a program without a tenant;
  // false for a screen of one when the window names none.
  private tenantOf(screen: Item & { k: "screen" }, tenant: Value | undefined): Value | undefined | false {
    if (!this.prog.tenant || screen.outside) return undefined;
    return tenant ?? false;
  }

  private resetSurface(state: SessionState, screen: Item & { k: "screen" }) {
    fillSurface(state, screen, this.visibleShared());
  }

  private scrollWord(session: string, word: string) {
    this.session(session);
    const state = this.sessions.get(session)!;
    const offset = word === "bottom" ? 1_000_000 : 0;
    for (const flow of this.prog.flows.values()) state.scroll.set(flow.name, offset);
  }

  liveStale(session: string, live: LiveCall): boolean {
    const cur = this.liveGen.get(`${session}\0${live.field}`) ?? 0n;
    return live.gen < cur;
  }

  private query(recv: Value, sql: string, params: Value[], read?: { kind: string; one: boolean }): Value {
    if (recv.t !== "tag" || !recv.name.startsWith("secret:")) throw new Error("query needs a secret");
    const name = recv.name.slice("secret:".length);
    const secret = this.prog.secrets.find((item) => item.name === name);
    if (!secret || !isDatabase(secret.source)) throw new Error("query needs a connection");
    if (this.down.has(name) || this.secretMaterial.get(name) === "down") {
      throw new Error(`connection ${name} is down`);
    }
    if (secret.source === "connect") {
      let db = this.databases.get(name);
      if (!db) {
        db = new Map();
        this.databases.set(name, db);
      }
      // A query that names no kind gives the rows as they are, and may write: the stand-in of tests, as before.
      if (!read) return runQuery(db, sql, params);
      return this.checkedRows(name, read, memoryRows(runQuery(db, sql, params)));
    }
    // The rows of a query that waits are read once for a call, and the call is run again when they are there.
    const key = `${name}\0${sql}\0${Buffer.from(encode({ t: "list", xs: params })).toString("hex")}`;
    const cached = this.queryCache?.get(key);
    if (cached instanceof Error) throw new Halt("unavailable", `${name}: ${cached.message}`);
    if (Array.isArray(cached)) return this.checkedRows(name, read!, cached, this.drivers.get(name)?.cells);
    const driver = this.driver(name, secret);
    let asked: Row[] | Promise<Row[]>;
    try {
      asked = driver.read(sql.trim().replace(/;\s*$/, ""), params, QUERY_ROWS);
    } catch (err) {
      // A database that answers at once fails at once: the call fails, and the server log says why.
      throw new Halt("unavailable", `${name}: ${err instanceof Error ? err.message : String(err)}`);
    }
    if (asked instanceof Promise) throw new Suspend(key, asked);
    return this.checkedRows(name, read!, asked, driver.cells);
  }

  // A call to a model or a service: what it is sent, a person's values open since the program says what for, and
  // the text it answers. A client that waits suspends the call, as a query does, and the call is run again with the
  // answer; it is asked once for a run of the call however often the call is run again.
  private outside(recv: Value, method: string, args: Value[], kind?: SType): Value {
    if (recv.t !== "tag" || !recv.name.startsWith("secret:")) throw new Error(`${method} needs a secret`);
    const name = recv.name.slice("secret:".length);
    const secret = this.prog.secrets.find((item) => item.name === name);
    if (!secret || (secret.source !== "model" && secret.source !== "http")) throw new Error(`${name} is not a model or a service`);
    if (this.down.has(name)) throw new Halt("unavailable", `${name} is down`);
    const open = (value: Value): unknown => jsonOf(value, (personal) => {
      if (personal.t !== "personal") throw new Error("a sealed value is not sent");
      return open(personal.v);
    });
    const text = (value: Value) => {
      const plain = open(value);
      if (typeof plain !== "string") throw new Error(`${method} takes a Text`);
      return plain;
    };
    const asked: Parameters<Client>[0] = method === "ask" ? { method, prompt: text(args[0]!) } : method === "get" ? { method, path: text(args[0]!) } : { method: "post", path: text(args[0]!), body: open(args[1]!) };
    const key = `${name}\0${JSON.stringify(asked)}`;
    const cached = this.queryCache?.get(key);
    if (cached instanceof Error) throw new Halt("unavailable", `${name}: ${cached.message}`);
    if (typeof cached === "string") return this.answerOf(name, cached, kind);
    let answer: string | Promise<string>;
    try {
      answer = this.client(secret as OutsideSecret)(asked);
    } catch (err) {
      throw new Halt("unavailable", `${name}: ${err instanceof Error ? err.message : String(err)}`);
    }
    if (answer instanceof Promise) throw new Suspend(key, answer);
    return this.answerOf(name, answer, kind);
  }

  // An answer as the call reads it: its text, or the kind it names, checked; one that is not fails the call, and the
  // server log says why.
  private answerOf(name: string, text: string, kind?: SType): Value {
    if (!kind) return vtext(text);
    try {
      return answerValue(this.prog, kind, text, `the answer of ${name}`);
    } catch (err) {
      if (err instanceof RowError) throw new Halt("unavailable", `${name}: ${err.message}`);
      throw err;
    }
  }

  private clients = new Map<string, Client>();

  // The client of a model or a service, made when it is first asked, with its key from the environment.
  private client(secret: OutsideSecret): Client {
    let client = this.clients.get(secret.name);
    if (!client) {
      client = clientOf(secret, this.secretMaterial.get(secret.name) ?? "");
      this.clients.set(secret.name, client);
    }
    return client;
  }

  // The client a model or a service uses, given by a test or a tool instead of the one its address names.
  useClient(name: string, client: Client) {
    this.clients.set(name, client);
  }

  // The rows a query gave, each checked against the record it names, and no more than a query gives.
  private checkedRows(name: string, read: { kind: string; one: boolean }, rows: Row[], cells: CellMode = {}): Value {
    if (rows.length > QUERY_ROWS) throw new Halt("unavailable", `${name}: a query gave more than ${QUERY_ROWS} rows; ask for fewer, with limit`);
    let values: Value[];
    try {
      values = rows.map((row, i) => rowValue(this.prog, read.kind, row, `row ${i + 1} of a query of ${name}`, cells));
    } catch (err) {
      if (err instanceof RowError) throw new Halt("unavailable", `${name}: ${err.message}`);
      throw err;
    }
    if (!read.one) return { t: "list", xs: values };
    if (values.length > 1) throw new Halt("unavailable", `${name}: one gave ${values.length} rows`);
    return values.length ? { t: "some", v: values[0]! } : NONE;
  }

  private drivers = new Map<string, Driver>();
  private queryCache: Map<string, Waited | Error> | null = null;

  // The driver of a database, made when it is first asked. The address is the secret's, from the environment, or
  // the path of an SQLite file, beside the program's data.
  private driver(name: string, secret: { env: string; source: string; file?: string }): Driver {
    let driver = this.drivers.get(name);
    if (!driver) {
      const address = this.secretMaterial.get(name) ?? "";
      if (!address) throw new Halt("unavailable", `${name}: ${secret.env} is not set, so the database is not reached`);
      try {
        driver = secret.source === "sqlite" ? sqliteDriver(isAbsolute(address) ? address : join(this.dataDir, address)) : secret.source === "mysql" ? mysqlDriver(address) : postgresDriver(address);
      } catch (err) {
        // An address that does not read, as a mode of TLS that is none of the six: the operator mends it.
        throw new Halt("unavailable", `${name}: ${err instanceof Error ? err.message : String(err)}`);
      }
      this.drivers.set(name, driver);
    }
    return driver;
  }

  // The folder a relative path of the program's data is read from: the folder of its log, which `dev` keeps beside
  // the program and a built server beside itself.
  dataDir = process.cwd();

  // The driver a connection uses, given by a test or a tool instead of the one its address names.
  useDriver(name: string, driver: Driver) {
    this.drivers.set(name, driver);
  }

  // A call that may wait for a database, and its outcome once it ends.
  callAndWait(effect: string, as: string, args: Value[] = [], callerId?: Value): Promise<Outcome> {
    return this.ended(this.call(effect, as, args, callerId));
  }

  // The outcome of a call once it ends: one that waits for a database, or for the queue another call holds, ends
  // later, and is not refused for it. Asked right after the call, so a call waiting for the queue is the last waiter.
  ended(outcome: Outcome): Promise<Outcome> {
    if (outcome.ok === false && outcome.until) return outcome.until;
    if (outcome.waiting) return this.takeWait();
    return Promise.resolve(outcome);
  }

  // Lets go of the connections to databases, as a server that stops does.
  async closeDatabases() {
    const drivers = [...this.drivers.values()];
    this.drivers.clear();
    await Promise.all(drivers.map((driver) => driver.close?.()));
  }

  // A call that waits for rows: it is run again from its start once they are there, with every row it has read so
  // far, until it ends. `until` is its outcome.
  private resumeLater(suspend: Suspend, again: () => Outcome, cache: Map<string, Waited | Error>): Outcome {
    if (cache.size >= QUERY_WAITS) return { ok: false, failure: "busy" };
    const until = suspend.answer
      .then((rows) => void cache.set(suspend.key, rows), (err: unknown) => void cache.set(suspend.key, err instanceof Error ? err : new Error(String(err))))
      .then((): Outcome | Promise<Outcome> => {
        const previous = this.queryCache;
        this.queryCache = cache;
        let outcome: Outcome;
        try {
          outcome = again();
        } finally {
          this.queryCache = previous;
        }
        return outcome.until ?? outcome;
      });
    return { ok: false, waiting: true, until };
  }

  // A text against a secret, in a time that does not depend on how much of it matches. Both sides are hashed
  // first, so the length of the secret is not told either. An empty secret matches nothing.
  private verifySecret(recv: Value, text: string): boolean {
    if (recv.t !== "tag" || !recv.name.startsWith("secret:")) throw new Error("verify needs a secret");
    const material = this.secretMaterial.get(recv.name.slice("secret:".length)) ?? "";
    if (material === "") return false;
    const a = createHash("sha256").update(material).digest();
    const b = createHash("sha256").update(text).digest();
    return timingSafeEqual(a, b);
  }

  // A call its `allow` refused, which the log of a running server says, as attempted unauthorised access is reported
  // (Annex I, 2(d), of the Cyber Resilience Act): the first of each effect in a minute at once, with who called, and the
  // others of that minute counted, said with the next one after it, so many refusals do not fill the log.
  private refusals = new Map<string, { since: number; count: number; callers: Set<string> }>();
  private refusedCall(effect: string, caller: Value) {
    if (!this.clock) return;
    const now = Date.now();
    const kept = this.refusals.get(effect);
    if (kept && now - kept.since < 60_000) {
      kept.count++;
      kept.callers.add(idKey(caller));
      return;
    }
    if (kept && kept.count > 0) this.serverLog(`refused ${effect} ${kept.count} more time${kept.count === 1 ? "" : "s"} in the minute after, by ${kept.callers.size} caller${kept.callers.size === 1 ? "" : "s"}`);
    this.refusals.set(effect, { since: now, count: 0, callers: new Set() });
    // A caller the program names, the operator, the clock, or a gate, is said by its name, and a person by the short
    // form of their Id.
    const named = [...this.named].find(([, id]) => equal(caller, id));
    this.serverLog(`refused ${effect}: its allow does not hold for ${named ? `the ${named[0]}` : caller.t === "id" ? shortId(caller) : "the caller"}`);
  }

  // The lines kept for tests and `/account` are the last thousand; every line still goes to standard error.
  serverLog(detail: string) {
    this.logs.push(detail);
    if (this.logs.length > 1000) this.logs.splice(0, this.logs.length - 1000);
    console.error(detail);
  }

  // A test reads the state: on a node of a test run on many nodes, as its windows see it, with the others' copies.
  private sync(env: Env) {
    if (this.placed) for (const [name, value] of this.visibleShared()) env.set(name, value);
    else {
      for (const [name, value] of this.shared) env.set(name, value);
      if (this.draft) for (const [name, value] of this.draft) env.set(name, value);
    }
    this.scoped(env);
  }

  // The arguments a caller sent, with each secret parameter given the secret it names, in its place.
  private withSecrets(params: { name: string; secret?: boolean }[], args: Value[]): Value[] {
    let next = 0;
    return params.map((param) => (param.secret ? (this.secrets.get(param.name) ?? NONE) : (args[next++] ?? NONE)));
  }

  private markArgs(params: { personal?: string; name: string; secret?: boolean }[], args: Value[], caller: Value): Value[] {
    const logged: Value[] = [];
    args.forEach((arg, i) => {
      const param = params[i];
      if (param?.secret) return;
      if (!param?.personal) {
        // A parameter a write put in someone's personal field is kept as theirs.
        const filed = this.turnFiled.get(param?.name ?? "");
        logged.push(filed ? { t: "personal", subject: filed, v: reveal(arg) } : arg);
        return;
      }
      const subject = param.personal === "caller" ? caller : args[params.findIndex((item) => item.name === param.personal)] ?? NONE;
      logged.push({ t: "personal", subject, v: reveal(arg) });
    });
    return logged;
  }

  private applyForgets(ids: Value[]): () => void {
    // A forget clears the events that hold the person, wherever they are. A store that keeps events by number reads
    // those events alone; the file is written whole, so its history is read whole first.
    if (!this.rows) this.materialize();
    const marks = this.baseMarks ? new Map(this.baseMarks) : null;
    this.forgetting = ids.map(idKey);
    const undo = revertForgets(this.journal(), ids, {
      where: (id) => this.domains(id),
      // Nothing of them is left to find, and no one else's marks moved.
      drop: (id) => {
        this.personalIndex.delete(idKey(id));
        this.baseMarks?.delete(idKey(id));
        this.outbox.takeChanges();
      },
      reindex: () => this.reindex(),
      base: (seq) => this.base?.read(seq),
    });
    return () => {
      if (marks) this.baseMarks = marks;
      this.forgetting = [];
      undo();
    };
  }

  exportLog(): Uint8Array {
    this.materialize();
    return exportJournal(this.journal());
  }

  logCut: { bytes: number; events: number } | null = null;

  // A world that reads a log and runs nothing of it, for a tool that looks: what waits in the log is not delivered,
  // so a message, a write to a database, or a call of a service is not made by reading. With the log's keys, a
  // person's values are open in it.
  static reading(prog: Program, bytes: Uint8Array, keys?: KeyStore): World {
    const world = new World(prog);
    world.autoDeliver = false;
    if (keys) world.keys = keys;
    world.loadLog(bytes);
    return world;
  }

  loadLog(bytes: Uint8Array): number {
    this.base = null;
    this.baseMarks = null;
    const end = ingestLog(this.journal(), bytes, {
      reindex: () => this.reindex(),
      deliver: () => this.deliverCrossings(),
    });
    this.nameCallers();
    // A call that committed before a restart is answered, and not run again, when its window sends it again.
    this.reindexCalls();
    this.released.clear();
    this.deliveries = [];
    for (const event of this.log) this.noteHistory(event);
    return end;
  }

  // The events before a checkpoint, read when something asks for them: one by its number, or all of them.
  private base: { count: number; read(seq: bigint): Event | undefined; all(): Event[] } | null = null;
  private baseMarks: Map<string, string[]> | null = null;
  private baseAnswered = new Map<string, bigint>();
  private baseEveryLast = new Map<string, bigint>();
  // The last event before the events in memory, of a world opened from a checkpoint.
  private baseSeq = 0n;

  // A log opened from a checkpoint: `bytes` hold the root and the frames after it, and `history` gives the events
  // before it as the store has them.
  loadCheckpoint(bytes: Uint8Array, start: CheckpointData, history: { read(seq: bigint): Event | undefined; all(): Event[] }): number {
    const renames = this.prog.renames;
    this.base = {
      count: start.events,
      read: (seq) => {
        const event = history.read(seq);
        return event ? renameEvent(this.prog.renames, event) : undefined;
      },
      all: () => history.all().map((event) => renameEvent(this.prog.renames, event)),
    };
    this.baseMarks = start.marks;
    this.baseSeq = start.seq;
    this.checkpointedAt = start.seq;
    const end = ingestLog(this.journal(), bytes, { reindex: () => this.reindex(), deliver: () => this.deliverCrossings() }, start);
    this.nameCallers();
    this.baseAnswered = this.prog.renames.size ? new Map([...start.answered].map(([key, seq]) => [renameAnswered(this.prog.renames, key), seq])) : start.answered;
    // A name after its kind, `effect:place`, is the program's name now.
    this.baseEveryLast = new Map([...start.everyLast].map(([key, at]) => {
      const colon = key.indexOf(":");
      const kind = key.slice(0, colon);
      const name = key.slice(colon + 1);
      return [kind === "job" ? key : `${kind}:${renames.get(name) ?? name}`, at];
    }));
    this.reindexCalls();
    this.released = new Map([...start.released].map(([key, sets]) => [key, sets.map((rows) => new Set(rows))]));
    this.deliveries = [...start.deliveries];
    for (const event of this.log) this.noteHistory(event);
    return end;
  }

  // Every event, the ones before a checkpoint read from the store, for what looks at the history and changes nothing,
  // as `why` asked of a running server; the world keeps holding only what it held.
  history(): Event[] {
    return this.base ? [...this.base.all(), ...this.log] : this.log;
  }

  // The whole history in memory, for what reads all of it: a forget, writing the log whole, the state at an instant.
  private materialize() {
    if (!this.base) return;
    const older = this.base.all();
    if (older.length !== this.base.count) throw new Error(`the log holds ${older.length} events before its checkpoint, and the checkpoint says ${this.base.count}`);
    this.base = null;
    this.baseMarks = null;
    this.baseAnswered = new Map();
    this.baseEveryLast = new Map();
    this.log = [...older, ...this.log];
    this.durable += older.length;
    this.reindexCalls();
    this.reindex();
  }

  // What a checkpoint keeps: what the server derives from the events up to now.
  checkpointData(): CheckpointData {
    const marks = new Map<string, string[]>();
    for (const [subject, domains] of this.personalIndex) {
      const inLog = [...domains].filter((domain) => domain.startsWith("log:"));
      if (inLog.length) marks.set(subject, inLog);
    }
    // The last time of each effect, of each effect the clock ran, and of each daily job by its mark.
    const everyLast = new Map(this.baseEveryLast);
    for (const event of this.log) {
      everyLast.set(`effect:${event.name}`, event.time);
      if (idKey(event.caller) !== idKey(this.clockId)) continue;
      const marks = (event.schedule.t === "list" ? event.schedule.xs : []).filter((op) => textOf(op, "op") === "every");
      if (marks.length) for (const op of marks) everyLast.set(`job:${textOf(op, "job")}`, event.time);
      else everyLast.set(`clock:${event.name}`, event.time);
    }
    const answered = new Map(this.baseAnswered);
    for (const event of this.log) if (event.call) answered.set(memoKeyFor(event.caller, event.call), event.seq);
    return {
      seq: this.seq,
      time: this.time,
      nextId: this.nextId,
      events: (this.base?.count ?? 0) + this.log.length,
      schema: Object.fromEntries(this.prog.version),
      shared: new Map(this.shared),
      accounts: new Map(this.accounts),
      gateIds: new Map(this.gateIds),
      forgetDone: [...this.forgetDone],
      pending: this.pending,
      outbox: this.outbox.toArray(),
      crossHash: new Map(this.crossHash),
      gateKeys: [...this.gateKeys],
      released: new Map([...this.released].map(([key, sets]) => [key, sets.map((rows) => [...rows])])),
      deliveries: [...this.deliveries],
      marks,
      answered,
      everyLast,
    };
  }

  // A server starts its clock once the log is read. A job of `every` that fell due while the server was down
  // runs once now, and not once for each period it missed.
  startClock(clock: () => bigint) {
    this.clock = clock;
    const now = clock();
    this.startedAt = now;
    // A period counts from the last event of the log, or from now for a log that has none. A time of day counts
    // from the last time the job ran: one that came while the server was down runs once, now.
    const base = this.seq > 0n && this.time < now ? this.time : now;
    for (const job of this.everyNext) {
      if (job.ms <= 0) continue;
      if (job.daily) {
        const ran = lastEveryRun(this.log, job, this.clockId) ?? this.baseEveryLast.get(`job:${job.daily.key}`) ?? this.baseEveryLast.get(`clock:${job.name}`);
        const at = nextEvery(job, ran ?? now);
        job.at = at < now ? now : at;
        continue;
      }
      const at = base + BigInt(job.ms);
      job.at = at < now ? now : at;
    }
  }

  private retries = new WeakMap<PendingJob | Crossing, number>();

  // The hash of a crossing's arguments, with each person's value sealed by that person's key.
  hashArgs(args: Value[]): string {
    return argsHash(args, (value) => {
      const key = this.keys.make(idKey(value.subject));
      return vtext(createHmac("sha256", key).update(encode(value.v)).digest("hex"));
    });
  }

  // The event of a job that the clock ran and that was refused: it writes nothing and says why, and the replay of
  // the log reads it as the job being done, as it reads an event that committed.
  private settle(job: PendingJob, outcome: Outcome) {
    try {
      this.refused(job.name, job.args, outcome, []);
    } catch (err) {
      this.pending.push(job);
      throw err;
    }
  }

  private refused(name: string, args: Value[], outcome: Outcome, schedule: Value[]) {
    const before = this.time;
    this.seq++;
    this.time = this.nextStamp();
    const event: Event = {
      seq: this.seq,
      time: this.time,
      caller: this.clockId,
      name,
      args: { t: "list", xs: args },
      result: rec({ refused: vtext(outcome.reject ?? outcome.failure ?? "refused") }),
      reads: { t: "list", xs: [] },
      writes: rec({}),
      schema: Object.fromEntries(this.prog.version),
      schedule: { t: "list", xs: schedule },
      gateKey: "",
      declassify: NONE,
      next: this.nextId,
      call: "",
    };
    this.log.push(event);
    try {
      this.saved(event);
    } catch (err) {
      this.log.pop();
      this.seq--;
      this.time = before;
      throw err;
    }
  }

  // The earliest time something is due: a job of `after`, one of `every`, or a crossing to deliver.
  nextDue(): bigint | null {
    let due: bigint | null = null;
    const consider = (at: bigint) => {
      if (due === null || at < due) due = at;
    };
    for (const job of this.pending) consider(job.at);
    for (const job of this.everyNext) if (job.ms > 0) consider(job.at);
    const outboxDue = this.outbox.earliest();
    if (outboxDue !== null) consider(outboxDue);
    // A program that keeps a person's value for a time clears it when its day ends, so the clock wakes then.
    if (this.keeps) consider(((this.time / DAY) + 1n) * DAY);
    // The rows of an organisation taken away are cleared at once, a bounded number at each wake.
    if (this.closing?.size) consider(this.time);
    return due;
  }

  // Whether the program keeps a person's value for a time (`keep`), which the clock clears.
  private get keeps(): boolean {
    return [...this.prog.records.values()].some((record) => record.fields.some((field) => field.keep !== undefined));
  }

  // The values the program keeps for a time whose day has ended: forgotten, as one event of the clock, `keep`, which
  // says what it cleared, and then the keys of those days deleted, so every copy of the log loses them at once.
  private clearKept() {
    if (!this.keeps) return;
    const now = this.time;
    const after = new Map<string, Value>();
    for (const [name, before] of this.shared) {
      const cleared = clearEnded(before, now);
      if (cleared !== before) after.set(name, cleared);
    }
    // After the log says it, so a crash between the two leaves a key whose values the log has already cleared.
    if (!after.size || this.clockEvent("keep", [vint(now)], after)) this.keys.expire(now);
  }

  // The organisations taken away whose rows are still there, by the idKey of each: found once from the state, and
  // then from each write that takes one away (noteEvent).
  private closing: Map<string, Value> | null = null;

  // The rows of an organisation that is not there are cleared by the clock, as events `close` of at most CLOSE_ROWS
  // rows each, one after the other, until none is left; a window that was in it goes to the first screen.
  private clearClosed() {
    const tenant = this.prog.tenant;
    if (!tenant) return;
    this.closing ??= new Map(orphaned(tenant, this.shared).map((id) => [idKey(id), id]));
    for (const [key, id] of this.closing) {
      for (const [name, state] of this.sessions) {
        if (!state.remote && state.tenant && idKey(state.tenant) === key) this.go(name, this.homeScreen().name, [], false);
      }
      const after = clearClosed(tenant, this.shared, id, CLOSE_ROWS);
      if (!after.size) {
        this.closing.delete(key);
        continue;
      }
      if (!this.clockEvent("close", [id], after)) return;
    }
  }

  // One event of the clock that writes `after`, as `keep` and `close` are: false when it could not be written, and
  // nothing changed.
  private clockEvent(name: string, args: Value[], after: Map<string, Value>): boolean {
    const logged: Record<string, Value> = {};
    const changed: Record<string, Value> = {};
    const rewritten: { name: string; before: Value; after: Value; rows: Value | null }[] = [];
    for (const [shared, value] of after) {
      const before = this.shared.get(shared) ?? NONE;
      const rows = rowPatch(before, value);
      logged[shared] = rows ?? rec({ before, after: value });
      changed[shared] = value;
      rewritten.push({ name: shared, before, after: value, rows });
    }
    const seen = this.seq;
    this.seq += 1n;
    const event: Event = {
      seq: this.seq,
      time: this.time,
      caller: this.clockId,
      name,
      args: { t: "list", xs: args },
      result: NONE,
      reads: { t: "list", xs: [] },
      writes: rec(logged),
      schema: Object.fromEntries(this.prog.version),
      schedule: { t: "list", xs: [] },
      gateKey: "",
      declassify: NONE,
      next: this.nextId,
      call: "",
    };
    for (const item of rewritten) this.shared.set(item.name, item.after);
    this.log.push(event);
    try {
      this.saved(event);
    } catch (err) {
      this.log.pop();
      this.seq = seen;
      for (const item of rewritten) this.shared.set(item.name, item.before);
      this.serverLog(err instanceof Error ? err.message : String(err));
      return false;
    }
    this.noteEvent(event, rewritten);
    this.lastChanged = this.carrying ? { ...this.lastChanged, ...changed } : changed;
    this.lastCause = { caller: null, before: {} };
    noteSession(this.surface(), "clock", name);
    return true;
  }

  // The clock has reached `now`: what fell due runs, each as one event of the clock.
  tick(now: bigint) {
    // A clock that jumped over two times of day of a job is a server that did not run meanwhile, as when the machine
    // slept. As after a restart, the job runs once, now. A test that moves its clock runs each one, by advance.
    for (const job of this.everyNext) if (job.daily && job.at <= now && nextEvery(job, job.at) <= now) job.at = now;
    this.advance(now > this.time ? Number(now - this.time) : 0);
  }

  advance(ms: number) {
    const writes = this.turnWrites;
    const draft = this.draft;
    this.turnWrites = null;
    this.draft = null;
    try {
      const until = this.time + BigInt(ms);
      if (this.clock) {
        this.time = until;
        this.fireDue();
      } else {
        // Without a clock, as in a test, what falls due runs in the order it falls due, each event at the time it was
        // due, so a job of `every` runs once for each of its periods, however short, and what a job schedules runs
        // at its time too.
        for (let due = this.jobDue(); due !== null && due <= until; due = this.jobDue()) {
          this.dueNow = due;
          try {
            this.fireDue();
          } finally {
            this.dueNow = null;
          }
          if (this.time < due) this.time = due;
        }
        if (this.time < until) this.time = until;
      }
      this.clearKept();
      this.clearClosed();
      if (this.autoDeliver) this.deliverCrossings();
    } finally {
      this.turnWrites = writes;
      this.draft = draft;
    }
  }

  openEffects(session: string): string[] {
    const id = this.sessions.get(session)?.id;
    if (!id) return [];
    const caller = idKey(id);
    return [...new Set(this.outbox.ofCaller(caller).map((job) => job.source))];
  }

  private carrying = false;

  // The commits of one delivery pass are one change to the people watching, so their changed
  // names are joined and the patch carries each collection that any of them wrote.
  deliverCrossings(): number {
    const outer = this.carrying;
    this.carrying = true;
    try {
      return deliverReady(
        this.delivering,
        (busy) => {
          this.delivering = busy;
        },
        (skip) => {
          // A write that is in flight is looked at once its answer is there, and of the writes not sent yet, only as
          // many as their database takes now, the earliest: the others wait without a step, so a pass reads what it
          // can send and not the whole queue, which drains in a time that grows as its length.
          const ready: Crossing[] = [];
          const due = (job: Crossing) => job.at <= this.time && !skip.has(job.intent) && this.isHere(job);
          for (const group of this.outbox.headGroups()) {
            const heads = this.outbox.headsOf(group);
            if (group === "") {
              for (const job of heads) if (job.kind !== "forget" && due(job)) ready.push(job);
              continue;
            }
            // The writes sent and not yet recorded, in flight or answered, are the earliest firsts; once they are
            // passed and the database has no room, the rest wait.
            let room = this.writersOf(group) - (this.writesOut.get(group) ?? 0);
            let sent = 0;
            for (const key of this.written.keys()) if (key.startsWith(`${group}.exec|`)) sent++;
            for (const job of heads) {
              const state = this.written.get(job.key);
              if (state) {
                sent--;
                if ((state.answer || state.error) && due(job)) ready.push(job);
              } else if (room > 0 && due(job)) {
                ready.push(job);
                room--;
              }
              if (room <= 0 && sent <= 0) break;
            }
          }
          return ready.sort((a, b) => (a.intent < b.intent ? -1 : a.intent > b.intent ? 1 : a.ord - b.ord));
        },
        (job) => this.receive(job),
      );
    } finally {
      this.carrying = outer;
    }
  }

  step(job: Crossing): string {
    if (!this.outbox.has(job)) return "duplicate";
    return this.guard(() => this.receive(job));
  }

  again(): string {
    if (!this.lastCrossing) return "later";
    return this.guard(() => this.receive(this.lastCrossing!));
  }

  miss(): string {
    if (!headCrossing(this.outbox.heads(), this.time)) return "later";
    this.dropped++;
    return "drop";
  }

  hand(other: World): string {
    // A write to a database goes to the database, and not to another server.
    const job = headCrossing(this.outbox.heads(), this.time, (item) => item.kind !== "exec");
    if (!job) return "later";
    return this.handJob(job, other);
  }

  // A message given to another world, which takes it once: what it answers is what the network carried back, and
  // a message it took, or had taken, is done here.
  handJob(job: Crossing, other: { accept(job: Crossing, group?: string): string }): string {
    return this.settleHanded(job, other.accept(job, this.handGroup(job)));
  }

  // The intention a message keeps on the other world: the sender's, so its messages are taken in the order sent.
  handGroup(job: Crossing): string {
    return job.kind === "forget" ? `${job.from || this.worldId}:forget:${job.key}` : `${job.from || this.worldId}:${job.intent}`;
  }

  // What the other world answered a message handed to it: one it took, or had taken, is done here.
  settleHanded(job: Crossing, result: string): string {
    if (result === "done" || result === "duplicate") this.acknowledge(job);
    return result;
  }

  // The organisation a window is in: none outside any.
  tenantOfSession(as: string): Value | null {
    return this.sessions.get(as)?.tenant ?? null;
  }

  // The node a call of a window or of the operator runs on, its domain's: null when it runs here.
  routeOf(effect: string, as: string, args: Value[], callerId?: Value): string | null {
    if (!this.placed || !this.prog.effects.has(effect)) return null;
    const caller = callerId ?? this.session(as);
    const tenant = this.givenTenant ?? this.tenantOfSession(as);
    const node = this.placed.nodeOfCall(effect, args, caller, tenant);
    return node === this.placed.self ? null : node;
  }

  // A call another node sent here, its domain's: run as the person who made it, in the organisation it was made in,
  // and answered with the number of the commit it made, so the other node waits for its copy before it says done.
  callFrom(effect: string, caller: Value, args: Value[], callId: string | undefined, tenant: Value | null): { outcome: Outcome; seq: bigint } {
    const outcome = this.inTenant(tenant, () => this.call(effect, `@${idKey(caller)}`, args, caller, callId));
    return { outcome, seq: this.seq };
  }

  // Whether a message's effect runs on this node: always, on a server alone.
  private isHere(job: Crossing): boolean {
    return !this.placed || this.placed.nodeOfJob(job, this.clockId) === this.placed.self;
  }

  // The messages first of their intention, due, whose effect runs on this node.
  localHeads(): Crossing[] {
    return readyHeads(this.outbox.heads(), this.time, (job) => job.kind !== "forget" && this.isHere(job));
  }

  // The messages first of their intention, due, whose effect runs on another node, with that node's name.
  remoteHeads(): { job: Crossing; node: string }[] {
    if (!this.placed) return [];
    const out: { job: Crossing; node: string }[] = [];
    for (const job of readyHeads(this.outbox.heads(), this.time)) {
      const node = this.placed.nodeOfJob(job, this.clockId);
      if (node !== this.placed.self) out.push({ job, node });
    }
    return out;
  }

  // A message another world handed here. Its sender hands the messages of an intention one at a time, each once the
  // one before it was taken, wherever that one ran, so this world takes each as it comes, once by its key.
  accept(job: Crossing, group?: string): string {
    if (job.kind === "forget") return this.acceptForget(job);
    if (this.mismatch(job)) return this.compensate(job);
    if (this.doneCross.has(job.key)) return "duplicate";
    const intent = group ?? `${job.callerKey}:${job.intent}`;
    return this.guard(() => {
      this.lastCrossing = job;
      const gate = `${CROSS}${job.key}\0${intent}\0${job.ord}`;
      const ran = this.runCrossing(job, job.name, job.args, gate, job.thenName ? job : undefined);
      if (ran !== "refused") return ran === "done" ? "done" : "held";
      if (job.kind === "then") {
        this.serverLog(`${job.name} refused what followed ${job.source}, and is not sent again`);
        return "done";
      }
      const undone = this.runFollow(job, job.elseName, job.elseArgs, "else", gate);
      if (undone !== "refused") return undone === "done" ? "done" : "held";
      return "retry";
    });
  }

  private acceptForget(job: Crossing): string {
    if (this.doneCross.has(job.key)) return "duplicate";
    const subject = job.args.find((arg) => arg.t === "id");
    if (!subject) return "retry";
    const ok = this.guard(() => this.commitDeletion(subject, CROSS + job.key));
    if (!ok) return "retry";
    // What the copy of the other nodes holds of the person goes too: the node that asked holds nothing of them now,
    // and the others are asked as this one was.
    this.forgetInCopies(subject);
    return "done";
  }

  private mismatch(job: Crossing): boolean {
    if (job.kind === "forget") return false;
    const known = this.crossHash.get(job.key);
    const hash = job.hash || this.hashArgs(job.args);
    return !!known && !!hash && known !== hash;
  }

  private compensate(job: Crossing): string {
    const hash = job.hash || this.hashArgs(job.args);
    const mark = conflictMark(job.key, hash);
    if (this.doneCross.has(mark)) return "duplicate";
    return this.guard(() => {
      this.lastCrossing = job;
      const undone = this.runFollow(job, job.elseName, job.elseArgs, "else", CROSS + mark);
      if (undone !== "refused") return undone === "done" ? "done" : "held";
      return "retry";
    });
  }

  // An event of the clock that marks a message done. One that cannot be written leaves the message to send again.
  private acknowledge(job: Crossing): boolean {
    if (this.doneCross.has(job.key)) return true;
    const subjects: Value[] = [];
    if (job.kind !== "forget") for (const arg of [...job.args, ...job.elseArgs, ...job.thenArgs]) personalSubjects(arg, subjects);
    return this.markEvent("ack", subjects, CROSS + job.key, []);
  }

  // The `else` of a message its effect refused, or the `then` of a write to a database: run here, or, on a node of a
  // cluster where its domain is another node's, sent there as a message of its own by the event that marks the first
  // one done, so it runs where it may.
  private runFollow(job: Crossing, name: string, args: Value[], tag: "else" | "then", gate?: string): "done" | "refused" | "later" {
    if (!name) return "refused";
    const node = this.placed?.nodeOfCall(name, args, this.clockId, job.tenant ?? null);
    if (!node || node === this.placed!.self) return this.runCrossing(job, name, args, gate);
    const subjects: Value[] = [];
    for (const arg of args) personalSubjects(arg, subjects);
    const sent = rec({
      op: vtext("after"),
      name: vtext(name),
      args: { t: "list", xs: args },
      at: vint(this.time),
      key: vtext(`${tag}|${job.key}`),
      hash: vtext(this.hashArgs(args)),
      from: vtext(this.worldId),
      undo: vtext(""),
      undoArgs: { t: "list", xs: [] },
      ...(job.tenant ? { tenant: job.tenant } : {}),
    });
    return this.markEvent(tag, subjects, gate ?? CROSS + job.key, [sent]) ? "done" : "later";
  }

  // An event the clock commits that changes no value: it marks a message done by its key, and sends what it holds.
  private markEvent(name: string, subjects: Value[], gateKey: string, schedule: Value[]): boolean {
    this.seq += 1n;
    const event: Event = {
      seq: this.seq,
      time: this.time,
      caller: this.clockId,
      name,
      args: { t: "list", xs: subjects },
      result: NONE,
      reads: { t: "list", xs: [] },
      writes: rec({}),
      schema: Object.fromEntries(this.prog.version),
      schedule: { t: "list", xs: schedule },
      gateKey,
      declassify: NONE,
      next: this.nextId,
      call: "",
    };
    this.log.push(event);
    try {
      this.saved(event);
    } catch (err) {
      this.log.pop();
      this.seq -= 1n;
      this.serverLog(err instanceof Error ? err.message : String(err));
      return false;
    }
    this.noteEvent(event);
    return true;
  }

  // The shared names that hold a mark of these people. It is read before their values are cleared.
  private markedNames(ids: Value[]): string[] {
    const names = new Set<string>();
    for (const id of ids) {
      for (const domain of this.domains(id)) if (domain.startsWith("name:")) names.add(domain.slice("name:".length).split(":")[0]!);
    }
    return [...names];
  }

  private commitDeletion(subject: Value, gate: string): boolean {
    const marked = this.markedNames([subject]);
    const undo = this.applyForgets([subject]);
    this.rewrite = true;
    const seen = this.seq;
    this.seq += 1n;
    const event: Event = {
      seq: this.seq,
      time: this.time,
      caller: this.clockId,
      name: "forget",
      args: { t: "list", xs: [subject] },
      result: NONE,
      reads: { t: "list", xs: [] },
      writes: rec({}),
      schema: Object.fromEntries(this.prog.version),
      schedule: { t: "list", xs: [] },
      gateKey: gate,
      declassify: NONE,
      next: this.nextId,
      call: "",
    };
    this.log.push(event);
    try {
      this.saved(event);
    } catch (err) {
      this.log.pop();
      this.seq = seen;
      undo();
      this.serverLog(err instanceof Error ? err.message : String(err));
      return false;
    }
    this.noteEvent(event, []);
    const cleared = Object.fromEntries(marked.map((name) => [name, this.shared.get(name) ?? NONE]));
    this.lastChanged = this.carrying ? { ...this.lastChanged, ...cleared } : cleared;
    // A forget says no values, and is not said to have been called by anyone.
    if (!this.carrying) this.lastCause = { caller: null, before: {} };
    noteSession(this.surface(), "clock", "forget");
    return true;
  }

  private guard<T>(body: () => T): T {
    const outer = this.delivering;
    this.delivering = true;
    try {
      return body();
    } finally {
      this.delivering = outer;
    }
  }

  private receive(job: Crossing): string {
    if (job.kind === "forget") return "later";
    if (this.mismatch(job)) {
      const mark = conflictMark(job.key, job.hash || this.hashArgs(job.args));
      if (this.doneCross.has(mark)) return "duplicate";
      if (job.at > this.time) return "later";
      const listed = this.outbox.withKey(job.key).find((item) => item.intent === job.intent && item.hash === (job.hash || this.hashArgs(job.args)));
      if (!listed) return "duplicate";
      if (this.outbox.head(job.intent) !== listed) return "held";
      this.outbox.delete(listed);
      this.lastCrossing = listed;
      const undone = this.runFollow(listed, listed.elseName, listed.elseArgs, "else", CROSS + mark);
      if (undone === "done") return "done";
      if (undone === "later") {
        this.outbox.add(listed);
        return "held";
      }
      return this.retryLater(listed);
    }
    if (this.doneCross.has(job.key)) return "duplicate";
    if (job.at > this.time) return "later";
    const listed = this.outbox.withKey(job.key).find((item) => item.intent === job.intent);
    if (!listed) return "duplicate";
    if (this.outbox.head(job.intent) !== listed) return "held";
    this.outbox.delete(listed);
    this.lastCrossing = listed;
    if (listed.exec) return this.receiveWrite(listed, listed.exec);
    const ran = this.runCrossing(listed, listed.name, listed.args, undefined, listed.thenName ? listed : undefined);
    if (ran === "done") return "done";
    if (ran === "later") {
      this.outbox.add(listed);
      return "held";
    }
    // A `then` follows a message that was taken. What took it is done, so one that refuses is not sent again: the
    // server log says so, and the message is done.
    if (listed.kind === "then") {
      this.serverLog(`${listed.name} refused what followed ${listed.source}, and is not sent again`);
      return this.acknowledge(listed) ? "done" : this.retryLater(listed);
    }
    const undone = this.runFollow(listed, listed.elseName, listed.elseArgs, "else");
    if (undone === "done") return "done";
    if (undone === "later") {
      this.outbox.add(listed);
      return "held";
    }
    return this.retryLater(listed);
  }

  // ---- writes to a database

  // What a database answered to each write, until the event that records it commits. A write in flight is there
  // with no answer yet. Neither is in the log: after a restart the write is sent again, and the database, which
  // holds its key, does not run it twice.
  private written = new Map<string, { answer?: Written; error?: WriteError }>();
  // Called when a write to a database ended, so a server tells the windows and sets its clock again.
  wake: (() => void) | null = null;

  // A write is sent once it is first at the head of its intention, and the message waits for its answer. With it,
  // `then` records that it was done, or `else` that it was refused: each of them is the event that marks the message
  // done. A database that could not be reached is tried again, longer each time.
  private receiveWrite(job: Crossing, exec: NonNullable<Crossing["exec"]>): string {
    let state = this.written.get(job.key);
    if (!state) {
      // A database takes so many writes at once; the others wait their turn, and the one that ends sends the next.
      if ((this.writesOut.get(exec.db) ?? 0) >= this.writersOf(exec.db)) {
        this.outbox.add(job);
        return "held";
      }
      state = this.sendWrite(job, exec);
      if (!state.answer && !state.error) {
        this.outbox.add(job);
        return "held";
      }
    }
    if (!state.answer && !state.error) {
      this.outbox.add(job);
      return "held";
    }
    this.written.delete(job.key);
    const keep = (): string => {
      this.written.set(job.key, state!);
      this.outbox.add(job);
      return "held";
    };
    if (state.error?.retry) {
      this.serverLog(`${exec.db}: ${state.error.message}`);
      return this.retryLater(job);
    }
    if (state.answer === "done") {
      if (!job.thenName) return this.acknowledge(job) ? "done" : keep();
      const ran = this.runFollow(job, job.thenName, job.thenArgs, "then");
      if (ran === "done") return "done";
      if (ran === "later") return keep();
      // The write is in the database, so it is not sent again: the message is done, and the server log says that
      // what records it refused.
      this.serverLog(`${exec.db}: the write of ${job.key.slice(job.key.indexOf("|") + 1)} was done, and ${job.thenName} refused to record it`);
      return this.acknowledge(job) ? "done" : keep();
    }
    this.serverLog(state.answer === "conflict"
      ? `${exec.db}: the key ${job.key.slice(job.key.indexOf("|") + 1)} was written before with another statement or other values, so this one is not`
      : `${exec.db}: ${state.error!.message}`);
    const undone = this.runFollow(job, job.elseName, job.elseArgs, "else");
    if (undone === "done") return "done";
    if (undone === "later") return keep();
    return this.retryLater(job);
  }

  // The write goes to its database: at once to the memory stand-in, and to a server with an answer that comes later.
  private sendWrite(job: Crossing, exec: NonNullable<Crossing["exec"]>): { answer?: Written; error?: WriteError } {
    const settle = (state: { answer?: Written; error?: WriteError }) => {
      this.written.set(job.key, state);
      return state;
    };
    const secret = this.prog.secrets.find((item) => item.name === exec.db);
    if (secret?.source === "http" && job.name === `${secret.name}${ERASE}`) return this.sendErase(job, secret as OutsideSecret, exec.sql, settle);
    if (!secret || !isDatabase(secret.source)) return settle({ error: new WriteError(`${exec.db} is not a connection of this program`, false) });
    if (this.down.has(exec.db) || this.secretMaterial.get(exec.db) === "down") return settle({ error: new WriteError(`connection ${exec.db} is down`, true) });
    // A person forgotten before the write was sent is not written to the database: the write is refused, and `else`
    // records that it was not done.
    if (job.args.some(holdsForgotten)) return settle({ error: new WriteError("a value of the write was forgotten before it was sent, so it is not sent", false) });
    let asked: Written | Promise<Written>;
    try {
      if (secret.source === "connect" && !this.drivers.has(exec.db)) asked = this.memoryWrite(exec.db, exec.sql, job.args, job.key, job.hash);
      else {
        const driver = this.driver(exec.db, secret);
        if (!driver.exec) return settle({ error: new WriteError(`${exec.db} reads and does not write`, false) });
        asked = driver.exec(exec.sql, job.args, job.key, job.hash);
      }
    } catch (err) {
      if (err instanceof WriteError) return settle({ error: err });
      // An address that is not set is a server that is not ready yet, which an operator mends.
      // The server log names the connection before what went wrong, so the reason does not name it again.
      if (err instanceof Halt) {
        const reason = err.detail ?? err.message;
        return settle({ error: new WriteError(reason.startsWith(`${exec.db}: `) ? reason.slice(exec.db.length + 2) : reason, true) });
      }
      return settle({ error: new WriteError(err instanceof Error ? err.message : String(err), false) });
    }
    if (!(asked instanceof Promise)) return settle({ answer: asked });
    const state: { answer?: Written; error?: WriteError } = {};
    this.written.set(job.key, state);
    this.writesOut.set(exec.db, (this.writesOut.get(exec.db) ?? 0) + 1);
    void asked.then(
      (answer) => void (state.answer = answer),
      (err: unknown) => void (state.error = err instanceof WriteError ? err : new WriteError(err instanceof Error ? err.message : String(err), true)),
    ).then(() => {
      this.writesOut.set(exec.db, (this.writesOut.get(exec.db) ?? 1) - 1);
      if (this.autoDeliver) this.deliverCrossings();
      this.wake?.();
    });
    return state;
  }

  // A delete a forget asked of a service, as a write to a database: done when the service says so, tried again when it
  // may answer later, and said in the server log when it refuses, and tried again then too, since the person is not
  // forgotten until it is done.
  private sendErase(job: Crossing, secret: OutsideSecret, path: string, settle: (state: { answer?: Written; error?: WriteError }) => { answer?: Written; error?: WriteError }) {
    if (this.down.has(secret.name)) return settle({ error: new WriteError(`${secret.name} is down`, true) });
    let asked: string | Promise<string>;
    try {
      asked = this.client(secret)({ method: "delete", path });
    } catch (err) {
      return settle({ error: new WriteError(err instanceof Error ? err.message : String(err), true) });
    }
    if (!(asked instanceof Promise)) return settle({ answer: "done" });
    const state: { answer?: Written; error?: WriteError } = {};
    this.written.set(job.key, state);
    this.writesOut.set(secret.name, (this.writesOut.get(secret.name) ?? 0) + 1);
    void asked.then(
      () => void (state.answer = "done"),
      (err: unknown) => void (state.error = new WriteError(err instanceof Error ? err.message : String(err), !(err instanceof ServiceError) || err.retry)),
    ).then(() => {
      this.writesOut.set(secret.name, (this.writesOut.get(secret.name) ?? 1) - 1);
      if (this.autoDeliver) this.deliverCrossings();
      this.wake?.();
    });
    return state;
  }

  // Whether the writes sent are answered and recorded, within a time; for a command that ends after one call.
  async writesSettled(ms: number): Promise<boolean> {
    const until = Date.now() + ms;
    while (Date.now() < until) {
      const flying = [...this.writesOut.values()].some((n) => n > 0) || [...this.written.values()].some((state) => state.answer || state.error);
      if (!flying) return true;
      await new Promise((resolve) => setTimeout(resolve, 5));
    }
    return false;
  }

  // The writes each database has in flight, and how many it takes.
  private writesOut = new Map<string, number>();
  private writersOf(db: string): number {
    return this.drivers.get(db)?.writers ?? 8;
  }

  // The memory stand-in writes as a database does: once by its key, with the key in the same step as the statement.
  private memoryDone = new Map<string, Map<string, string>>();
  private memoryWrite(db: string, sql: string, params: Value[], key: string, hash: string): Written {
    let done = this.memoryDone.get(db);
    if (!done) {
      done = new Map();
      this.memoryDone.set(db, done);
    }
    const known = done.get(key);
    if (known !== undefined) return known === hash ? "done" : "conflict";
    let rows = this.databases.get(db);
    if (!rows) {
      rows = new Map();
      this.databases.set(db, rows);
    }
    try {
      runQuery(rows, sql, params);
    } catch (err) {
      throw new WriteError(err instanceof Error ? err.message : String(err), false);
    }
    done.set(key, hash);
    return "done";
  }

  // A message that neither its effect nor its `else` took waits, longer each time, and the server log says so.
  private retryLater(job: Crossing): string {
    const tries = (this.retries.get(job) ?? 0) + 1;
    this.retries.set(job, tries);
    job.at = this.time + BigInt(Math.min(1000 * 2 ** tries, 3_600_000));
    this.outbox.add(job);
    this.serverLog(`${job.name} was not delivered, and is tried again in ${Number(job.at - this.time) / 1000} s`);
    return "retry";
  }

  // Whether the effect of a message took it, refused it, or could not run now because what it needs is held. Only
  // a refusal sends it to its `else`: a message that could not run yet is not one that failed.
  // It runs in the organisation of the call that sent it.
  private runCrossing(job: Crossing, name: string, args: Value[], gate?: string, then?: Crossing): "done" | "refused" | "later" {
    const before = this.seq;
    this.forcedGateKey = gate ?? CROSS + (this.lastCrossing?.key ?? "");
    this.forcedThen = then ? this.thenOp(then) : null;
    const outcome = this.inTenant(job.tenant ?? null, () => this.call(name, "clock", args, this.clockId));
    this.forcedGateKey = "";
    this.forcedThen = null;
    if (outcome.ok && this.seq > before) return "done";
    return !outcome.ok && (outcome.failure === "busy" || outcome.failure === "quota" || outcome.waiting) ? "later" : "refused";
  }

  // The `then` of a message to an effect, as the event that takes the message schedules it. Its key is the effect it
  // calls and the message's own key, so it is one for each message, and is sent again with that key, not twice.
  private thenOp(job: Crossing): Value {
    return rec({
      op: vtext("then"),
      name: vtext(job.thenName),
      args: { t: "list", xs: job.thenArgs },
      at: vint(this.time),
      key: vtext(`${job.thenName}|${job.key}`),
      hash: vtext(this.hashArgs(job.thenArgs)),
      from: vtext(this.worldId),
      ...(job.tenant ? { tenant: job.tenant } : {}),
    });
  }

  // Where a checkpoint goes, and how many events apart: set by a store that keeps them.
  checkpoint: ((seq: bigint, value: Value) => void) | null = null;
  // Whether the store would take one now: it may ask that the log has grown by as much as the last checkpoint.
  checkpointReady: (() => boolean) | null = null;
  checkpointEvery = 1000;
  private checkpointedAt = 0n;

  // Called between turns, when what was committed is on disk and the state is the state after it.
  maybeCheckpoint() {
    if (!this.checkpoint || this.seq - this.checkpointedAt < BigInt(this.checkpointEvery)) return;
    if (this.checkpointReady && !this.checkpointReady()) return;
    this.checkpointedAt = this.seq;
    this.checkpoint(this.seq, lockPersonal(checkpointValue(this.checkpointData()), this.keys));
  }

  private noteEvent(event: Event, rewritten?: { name: string; before: Value; after: Value; rows: Value | null }[]) {
    this.noteHistory(event);
    // An organisation the event took away has its rows cleared by the clock.
    const tenant = this.prog.tenant;
    const organisations = tenant && rewritten?.find((write) => write.name === tenant.collection);
    if (organisations && this.closing) for (const id of closedBy(organisations.before, organisations.after)) this.closing.set(idKey(id), id);
    else if (organisations) this.closing = null;
    // The server's own box, after the event it just committed.
    this.outbox = foldCrossings([event], this.outbox, this.doneCross, this.crossHash, true);
    if (event.gateKey.startsWith(CROSS)) this.gateKeys.add(event.gateKey);
    this.reindexLive(event, rewritten);
  }

  // A commit adds one event, so it does not walk the log again. When it says what it wrote, the
  // marks of the written rows are swapped and nothing else is read. Without that, the marks of the
  // whole state are rebuilt. Nothing is walked when no value can be personal.
  private reindexLive(event: Event, rewritten?: { name: string; before: Value; after: Value; rows: Value | null }[]) {
    if (!this.declaresPersonal()) return;
    if (rewritten) {
      for (const write of rewritten) this.remarkShared(write);
    } else {
      for (const [key, domains] of this.personalIndex) {
        for (const domain of domains) if (domain.startsWith("name:")) domains.delete(domain);
        if (!domains.size) this.personalIndex.delete(key);
      }
      for (const [name, value] of this.shared) indexMarks(this.personalIndex, this.forgetDone, value, `name:${name}`);
    }
    this.indexEvent(event);
    this.remarkOutbox();
  }

  private remarkShared(write: { name: string; before: Value; after: Value; rows: Value | null }) {
    const rows = write.rows ? field(write.rows, "rows") : undefined;
    if (rows?.t !== "list") {
      unindexMarks(this.personalIndex, write.before, `name:${write.name}`);
      indexMarks(this.personalIndex, this.forgetDone, write.after, `name:${write.name}`);
      return;
    }
    for (const item of rows.xs) {
      const domain = `name:${write.name}:${idKey(field(item, "id") ?? NONE)}`;
      unindexMarks(this.personalIndex, field(item, "before") ?? NONE, domain);
      indexMarks(this.personalIndex, this.forgetDone, field(item, "after") ?? NONE, domain);
    }
  }

  private declaresPersonal(): boolean {
    this.personalDeclared ??=
      [...this.prog.records.values()].some((record) => record.fields.some((field) => field.personal)) ||
      [...this.prog.effects.values()].some((effect) => effect.params.some((param) => param.personal));
    return this.personalDeclared;
  }

  private indexEvent(event: Event) {
    indexMarks(this.personalIndex, this.forgetDone, event.writes, `log:${event.seq}`);
    indexMarks(this.personalIndex, this.forgetDone, event.args, `log:${event.seq}`);
    indexMarks(this.personalIndex, this.forgetDone, event.schedule, `log:${event.seq}`);
    indexMarks(this.personalIndex, this.forgetDone, event.result, `log:${event.seq}`);
    indexMarks(this.personalIndex, this.forgetDone, event.declassify, `log:${event.seq}`);
  }

  private markJob(job: Crossing, mark: (value: Value, domain: string) => void) {
    for (const arg of job.args) mark(arg, `msg:${job.key}`);
    for (const arg of job.elseArgs) mark(arg, `msg:${job.key}`);
    for (const arg of job.thenArgs) mark(arg, `msg:${job.key}`);
  }

  // Only the jobs that entered or left the outbox since the last commit are marked or unmarked.
  private remarkOutbox() {
    const { added, removed } = this.outbox.takeChanges();
    for (const job of removed) this.markJob(job, (value, domain) => unindexMarks(this.personalIndex, value, domain));
    for (const job of added) this.markJob(job, (value, domain) => indexMarks(this.personalIndex, this.forgetDone, value, domain));
  }

  forgotten(id: Value): boolean {
    const key = idKey(id);
    if (!this.forgetDone.has(key) || (this.personalIndex.get(key)?.size ?? 0) !== 0) return false;
    if (this.erasing(id).length) return false;
    return ![...this.outbox].some((job) => job.kind === "forget" && job.args.some((arg) => arg.t === "id" && idKey(arg) === key));
  }

  // The services that have not yet said they deleted a person `forget` asked them to.
  erasing(id: Value): string[] {
    const key = idKey(id);
    return [...this.outbox].filter((job) => job.exec && job.name === `${job.exec.db}${ERASE}` && job.args.some((arg) => arg.t === "id" && idKey(arg) === key)).map((job) => job.exec!.db);
  }

  // What a forget asks of each service the program sends a person's data to and that deletes a person on request: a
  // delete at its path, sent as a write to a database is, by its key, once the forget is on disk, tried again until
  // the service says it is done. Until then the person is not forgotten.
  private erasureOps(id: Value): Value[] {
    const hex = idKey(id);
    return erasingServices(this.prog).map((secret) => {
      const path = vtext(secret.forgetPath!.replace("{id}", hex));
      return rec({
        op: vtext("after"),
        name: vtext(`${secret.name}${ERASE}`),
        args: { t: "list", xs: [id] },
        at: vint(this.time),
        db: vtext(secret.name),
        sql: path,
        key: vtext(`${secret.name}${ERASE}|${hex}`),
        hash: vtext(this.hashArgs([path, id])),
        from: vtext(this.worldId),
        undo: vtext(""),
        undoArgs: { t: "list", xs: [] },
      });
    });
  }

  domains(id: Value): string[] {
    return [...(this.personalIndex.get(idKey(id)) ?? [])];
  }

  private callerForgotten(session: string): boolean {
    const id = this.sessions.get(session)?.id;
    return id ? this.forgotten(id) : false;
  }

  private reindex() {
    this.personalIndex.clear();
    // The marks of the events before a checkpoint are the checkpoint's.
    for (const [subject, domains] of this.baseMarks ?? []) {
      this.personalIndex.set(subject, new Set(domains));
      this.forgetDone.delete(subject);
    }
    for (const [name, value] of this.shared) indexMarks(this.personalIndex, this.forgetDone, value, `name:${name}`);
    for (const event of this.log) this.indexEvent(event);
    this.outbox.takeChanges();
    for (const job of this.outbox) this.markJob(job, (value, domain) => indexMarks(this.personalIndex, this.forgetDone, value, domain));
  }

  private saved(event?: Event) {
    // A log written whole holds every event; a forget in a store that keeps events by number writes only its own.
    if ((this.rewrite && !(this.rows && this.redacted)) || !this.headed) this.materialize();
    // A person forgotten is forgotten in every copy of the log once their key is gone, which is after the log says so.
    const forgetting = this.forgetting;
    if (forgetting.length && event) this.keys.plan(forgetting, event.seq);
    try {
      persistJournal(this.journal(), event, { append: this.append, store: this.store, count: this.count, rows: this.rows });
    } catch (err) {
      this.keys.cancel(forgetting);
      throw err;
    }
    if (forgetting.length) this.keys.drop(forgetting);
    this.forgetting = [];
  }

  // The people the commit being saved forgets, whose keys go once it is on disk.
  private forgetting: string[] = [];

  // A log read as it was written before a person's values were sealed is written again, sealed, at once: a copy of
  // it taken after this holds none of them as they are.
  sealLog() {
    if (!this.unsealed || !this.store) return;
    this.rewrite = true;
    this.saved();
    this.unsealed = false;
  }

  folded(until: bigint | null): Map<string, Value> {
    if (until !== null) this.materialize();
    return foldShared(this.journal(), until);
  }

  // What changed after an event, or null when the events in memory do not reach back to it, as for a world opened from
  // a checkpoint after it.
  patchesSince(seq: bigint): Record<string, Value> | null {
    if (this.base && seq < this.baseSeq) return null;
    return patchesAfter(this.journal(), seq);
  }

  // A value as this node holds it.
  read(name: string): Value | undefined {
    return this.ownShared().get(name);
  }

  // A value as a window of this node reads it, with the copy of the other nodes.
  readSeen(name: string): Value | undefined {
    return this.visibleShared().get(name);
  }

  explain(name: string, viewName?: string): string[] {
    if (viewName) {
      const view = this.prog.views.get(viewName);
      if (!view) throw new Error(`unknown view ${viewName}`);
      // A field read from a replica is changed by what writes the replica.
      const lookup = view.lookups.find((item) => item.name === name);
      if (lookup) name = lookup.replica;
      else if (!view.fields.includes(name)) throw new Error(`${name} is not in ${viewName}`);
    }
    return this.log.filter((event) => touches(event, name)).map((event) => event.name);
  }

  private stmtHost(): StmtHost {
    const w = this;
    return {
      get seq() { return w.seq; },
      get time() { return w.turnTime ?? w.time; },
      get worldId() { return w.worldId; },
      get gateKeyTtl() { return w.gateKeyTtl; },
      get clockId() { return w.clockId; },
      get prog() { return w.prog; },
      get shared() { return w.shared; },
      get sessions() { return w.sessions; },
      get forcedFull() { return w.forcedFull; },
      get turnForgets() { return w.turnForgets; },
      setStart: (name, value) => (w.startRouter ? w.startRouter(name, value) : w.startAt(name, value)),
      get turnFiled() { return w.turnFiled; },
      get turnSchedule() { return w.turnSchedule; },
      get gateSeen() { return w.gateSeen; },
      get gateKeys() { return w.gateKeys; },
      get gateIds() { return w.gateIds; },
      get tells() { return w.tells; },
      get log() { return w.log; },
      get presentCount() { return w.present.size; },
      get effectResult() { return w.effectResult; },
      set effectResult(value) { w.effectResult = value; },
      get lastOutcome() { return w.lastOutcome; },
      set lastOutcome(value) { w.lastOutcome = value; },
      get forcedCaller() { return w.forcedCaller; },
      set forcedCaller(value) { w.forcedCaller = value; },
      get forcedAs() { return w.forcedAs; },
      set forcedAs(value) { w.forcedAs = value; },
      get turnGateKey() { return w.turnGateKey; },
      set turnGateKey(value) { w.turnGateKey = value; },
      get screenArgs() { return w.screenArgs; },
      set screenArgs(value) { w.screenArgs = value; },
      session: (name, id) => w.session(name, id),
      close: (name) => w.close(name),
      testDatabase: (name, sql) => w.testDatabase(name, sql),
      ev: (expr, env) => w.ev(expr, env),
      evBound: (expr, env) => w.evBound(expr, env),
      invoke: (stmt, env, session) => w.invoke(stmt, env, session),
      setLocal: (session, name, value) => w.setLocal(session, name, value),
      advance: (ms) => w.advance(ms),
      go: (session, screen, args) => w.go(session, screen, args),
      back: (session) => w.back(session),
      scrollWord: (session, word) => w.scrollWord(session, word),
      bindRuntime: (env) => w.bindRuntime(env),
      hashArgs: (args) => w.hashArgs(args),
      screenAllowed: (session, screen, args) => w.screenAllowed(session, screen, args),
      visibleShared: () => w.visibleShared(),
      noteWrite: (name, value) => {
        if (w.draft) w.draft.set(name, value);
        else if (w.prog.shared.has(name)) w.shared.set(name, value);
      },
    };
  }

  private surface(): SurfaceHost {
    const w = this;
    return {
      get prog() { return w.prog; },
      get seq() { return w.seq; },
      get screen() { return w.screen; },
      get screenArgs() { return w.screenArgs; },
      get slow() { return w.slow; },
      get viewSeq() { return w.viewSeq; },
      get flowCap() { return w.flowCap; },
      get lastPatchBytes() { return w.lastPatchBytes; },
      set lastPatchBytes(value) { w.lastPatchBytes = value; },
      get lastChanged() { return w.lastChanged; },
      set lastChanged(value) { w.lastChanged = value; },
      get lastFields() { return w.lastFields; },
      set lastFields(value) { w.lastFields = value; },
      get lastFlows() { return w.lastFlows; },
      set lastFlows(value) { w.lastFlows = value; },
      get lastEffect() { return w.lastEffect; },
      set lastEffect(value) { w.lastEffect = value; },
      get causes() { return w.causes; },
      get audits() { return w.audits; },
      get lastCause() { return w.lastCause; },
      get sessions() { return w.sessions; },
      get present() { return w.present; },
      get flow() { return w.flow; },
      get patches() { return w.patches; },
      session: (name) => w.session(name),
      callerName: (caller, session) => w.callerName(caller, session),
      visibleShared: () => w.visibleShared(),
      hasPresence: (session, name) => w.hasPresence(session, name),
      screenFor: (session) => w.screenFor(session),
      screenAllowed: (session, screen, args) => w.screenAllowed(session, screen, args),
      guest: (session) => w.guest(session),
      scopeTo: (env, tenant, names) => w.scopeTo(env, tenant, names),
      callerForgotten: (session) => w.callerForgotten(session),
      openEffects: (session) => w.openEffects(session),
      patchesSince: (seq) => w.patchesSince(seq),
    };
  }

  private journal(): Journal {
    const w = this;
    return {
      get prog() { return w.prog; },
      get starts() { return w.starts; },
      get header() { return w.header; },
      get log() { return w.log; },
      set log(value) { w.log = value; },
      get seq() { return w.seq; },
      set seq(value) { w.seq = value; },
      get time() { return w.time; },
      set time(value) { w.time = value; },
      get nextId() { return w.nextId; },
      set nextId(value) { w.nextId = value; },
      newId: () => w.newId(),
      get accounts() { return w.accounts; },
      get gateIds() { return w.gateIds; },
      get shared() { return w.shared; },
      set shared(value) { w.shared = value; },
      get pending() { return w.pending; },
      set pending(value) { w.pending = value; },
      get gateKeys() { return w.gateKeys; },
      set gateKeys(value) { w.gateKeys = value; },
      get doneCross() { return w.doneCross; },
      set doneCross(value) { w.doneCross = value; },
      get outbox() { return w.outbox; },
      set outbox(value) { w.outbox = value; },
      get forgetDone() { return w.forgetDone; },
      set forgetDone(value) { w.forgetDone = value; },
      get everyNext() { return w.everyNext; },
      get durable() { return w.durable; },
      set durable(value) { w.durable = value; },
      get headed() { return w.headed; },
      set headed(value) { w.headed = value; },
      get rewrite() { return w.rewrite; },
      set rewrite(value) { w.rewrite = value; },
      get redacted() { return w.redacted; },
      set redacted(value) { w.redacted = value; },
      get logCut() { return w.logCut; },
      set logCut(value) { w.logCut = value; },
      get autoDeliver() { return w.autoDeliver; },
      get lastCrossing() { return w.lastCrossing; },
      set lastCrossing(value) { w.lastCrossing = value; },
      get crossHash() { return w.crossHash; },
      get keys() { return w.keys; },
      get unsealed() { return w.unsealed; },
      set unsealed(value) { w.unsealed = value; },
      get salt() { return w.logSalt; },
      set salt(value) { w.logSalt = value; },
      set crossHash(value) { w.crossHash = value; },
    };
  }

}

function deletionOps(id: Value, deliveries: { key: string; subjects: string[] }[], from: string, time: bigint): Value[] {
  const key = idKey(id);
  const marks = new Set<string>();
  for (const delivery of deliveries) if (delivery.subjects.includes(key)) marks.add(`f:${key}:${delivery.key}`);
  return [...marks].map((mark) => forgetOp(id, mark, from, time));
}

// A forget sent to another log, by its key; on a cluster, to the node it names.
function forgetOp(id: Value, key: string, from: string, time: bigint, node?: string): Value {
  return rec({
    op: vtext("forget"),
    name: vtext("forget"),
    args: { t: "list", xs: [id] },
    at: vint(time),
    key: vtext(key),
    hash: vtext(argsHash([id])),
    from: vtext(from),
    undo: vtext(""),
    undoArgs: { t: "list", xs: [] },
    ...(node ? { node: vtext(node) } : {}),
  });
}

function operatorId(): Value {
  const bytes = new Uint8Array(16);
  bytes[0] = 1;
  return { t: "id", b: bytes };
}

export function load(source: string): Program {
  return compile(source, parse(source));
}


export function runSource(source: string): string[] {
  return new World(load(source)).runTests();
}

// The services a forget asks to delete a person: those the program sends a person's data to and that say the path
// where they delete one.
export function erasingServices(prog: Program) {
  return prog.secrets.filter((secret) => secret.forgetPath !== undefined && prog.sends.some((send) => send.system === secret.name));
}
