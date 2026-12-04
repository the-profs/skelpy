import { assertSchema, compile, effectNeeds, FLOW_CAP, reachablePures, schemaHeader, type Program, type QueueNeed, type SchemaHeader } from "./check.ts";
import { rowDelta } from "./delta.ts";
import { runQuery, type Database } from "./query.ts";
import { createHmac } from "crypto";
import { decode, decodeFrames, encode, sharingEncode } from "./codec.ts";
import { evalExpr, type Env } from "./eval.ts";
import { fail } from "./errors.ts";
import type { SExpr } from "./expr.ts";
import { parse, type Item, type Stmt } from "./parser.ts";
import type { Ui } from "./ui.ts";
import { equal, field, idKey, isTruthy, rec, reveal, setField, show, vid, vint, vtext, NONE, type Value } from "./value.ts";

export type Outcome =
  | { ok: true; result: Value; parked?: boolean }
  | { ok: false; failure?: string; reject?: string; waiting?: boolean };

type LiveCall = { field: string; gen: bigint };

type CallMode = { keep?: boolean; park?: boolean };

type Waiter = {
  effect: string;
  as: string;
  args: Value[];
  callerId?: Value;
  callId?: string;
  stamp?: { key: string; nonce: string; time: bigint; signature: string };
  live?: LiveCall;
  at: bigint;
  wall: number;
  resolve?: (outcome: Outcome) => void;
};

type Flight = { gen: bigint; finish: () => Outcome; abort: () => void };

type Slot = { exclusive: number; intents: number; since: bigint; pin: number; wall: number };

export type Patch = { seq: bigint; changed: Record<string, Value>; bytes: number };

export type Event = {
  seq: bigint;
  time: bigint;
  caller: Value;
  name: string;
  args: Value;
  result: Value;
  reads: Value;
  writes: Value;
  schema: Record<string, number>;
  schedule: Value;
  gateKey: string;
  declassify: Value;
};

type PendingJob = { name: string; args: Value[]; at: bigint };

const CROSS = "cross\0";

function carriedKey(gate: string): string {
  if (!gate.startsWith(CROSS)) return "";
  const body = gate.slice(CROSS.length);
  const cut = body.indexOf("\0");
  return cut < 0 ? body : body.slice(0, cut);
}

export type Crossing = {
  intent: bigint;
  ord: number;
  source: string;
  callerKey: string;
  from: string;
  name: string;
  args: Value[];
  key: string;
  elseName: string;
  elseArgs: Value[];
  at: bigint;
};

type LogSnapshot = {
  time: bigint;
  seq: bigint;
  state: Map<string, Value>;
  pending: PendingJob[];
  gateKeys: string[];
  crossings: Crossing[];
};

type SessionState = {
  id: Value;
  locals: Map<string, Value>;
  presence: Map<string, Value>;
  cursor: bigint;
  screen: string;
  args: Value[];
  stack: { screen: string; args: Value[] }[];
  scroll: Map<string, number>;
  mode: "connected" | "late" | "suspended" | "caught_up";
};

export class World {
  shared = new Map<string, Value>();
  sessions = new Map<string, SessionState>();
  log: Event[] = [];
  compacted: LogSnapshot | null = null;
  seq = 0n;
  time = 1_700_000_000_000n;
  present = new Set<string>();
  screen = "Page";
  queueCap = 64;
  accounts = new Map<string, Value>();
  tokens = new Map<string, string>();
  private slots = new Map<string, Slot>();
  private waiters: Waiter[] = [];
  private depth = 0;
  private kept: QueueNeed[] | null = null;
  private flights = new Map<string, Flight>();
  private databases = new Map<string, Database>();
  private forcedFull = new Set<string>();
  lastPatchBytes = 0;
  lastChanged: Record<string, Value> = {};
  slow = false;
  at: bigint | null = null;
  tells: { op: string; arg: string; args: Value[] }[] = [];
  lastOutcome: Outcome = { ok: true, result: NONE };
  readonly clockId = vid(0);
  readonly operatorId: Value = operatorId();
  declassifyMin = 5;
  declassifyEvery = 60_000;
  gateIds = new Map<string, Value>();
  pending: PendingJob[] = [];
  outbox: Crossing[] = [];
  private personalIndex = new Map<string, Set<string>>();
  private forgetDone = new Set<string>();
  private nextOrd = new Map<string, number>();
  private readonly worldId = Math.random().toString(36).slice(2);
  doneCross = new Set<string>();
  autoDeliver = true;
  dropped = 0;
  private delivering = false;
  private forcedGateKey = "";
  private lastCrossing: Crossing | null = null;
  everyNext: { name: string; args: SExpr[]; ms: number; at: bigint }[] = [];
  gateKeys = new Set<string>();
  gateSeen = new Map<string, bigint>();
  gateKeyTtl = 0;
  memo = new Map<string, Outcome>();
  usage = new Map<string, { calls: number; bytes: number }>();
  afters = new Map<string, number>();
  callQuota = 10_000;
  byteQuota = 1_000_000;
  afterQuota = 100;
  addressQuota = 100;
  addresses = new Map<string, number>();
  secrets = new Map<string, Value>();
  operatorKeys: { id: string; secret: string; active: boolean }[] = [];
  nonces = new Set<string>();
  operatorWindow = 300_000n;
  screenArgs: Value[] = [];
  textMax = 4096;
  patchMax = 65_536;
  flowCap = FLOW_CAP;
  logs: string[] = [];
  private extra: Record<string, Value> = {};
  private appliedScroll = new Map<string, number>();
  private liveGen = new Map<string, bigint>();
  private windows = new Map<string, Value>();
  private secretMaterial = new Map<string, string>();
  private down = new Set<string>();
  private readsOn = false;
  private turnReads = new Map<string, bigint>();
  lastFields: string[] = [];
  lastFlows: string[] = [];
  lastEffect = "";
  private forcedCaller: Value | undefined;
  private forcedAs: string | undefined;
  private effectResult: Value = NONE;
  private turnSchedule: Value[] = [];
  private turnGateKey = "";
  private turnDeclassify: Value = NONE;
  private pendingFold: { collection: string; rows: number; personal: boolean } | null = null;
  private foldStats = new Map<string, { collection: string; rows: number; personal: boolean }>();
  private declassifyAt = new Map<string, bigint>();
  store: ((bytes: Uint8Array) => void) | null = null;
  append: ((bytes: Uint8Array) => void) | null = null;
  count: ((events: number) => void) | null = null;
  afterCommit: (() => Promise<void>) | null = null;
  flush: (() => void) | null = null;
  private durable = 0;
  private windowCacheOn = false;
  private windowCacheSeq = -1n;
  private windowCache = new Map<string, { value: Value; start: number }>();
  private whereFree = new Map<string, string[]>();
  private screenCalls = new Map<string, Map<string, SExpr[]>>();
  private frameSeq = -1n;
  private frameShell: { fields: Value; flows: Value; effects: Value; slow: Value; bytes: Value; presence: Value; seq: Value } | null = null;
  private sharedPatches = new Map<string, { changed: Value; windows: [string, Value][] }>();
  private sharedEnvelopes = new Map<string, Value>();

  fanout(body: () => void) {
    const outer = this.windowCacheOn;
    this.windowCacheOn = true;
    if (!outer) {
      this.windowCache.clear();
      this.sharedPatches.clear();
      this.sharedEnvelopes.clear();
    }
    sharingEncode(() => {
      try {
        body();
      } finally {
        this.windowCacheOn = outer;
      }
    });
  }
  private nextId = 1;

  readonly header: SchemaHeader;

  constructor(readonly prog: Program, prior?: SchemaHeader) {
    if (prior) assertSchema(prog, prior);
    this.header = schemaHeader(prog);
    for (const gate of prog.gates) this.gateIds.set(gate.name, vid(this.nextId++));
    for (const secret of prog.secrets) {
      this.secrets.set(secret.name, { t: "tag", name: `secret:${secret.name}` });
      const material = secret.source === "env" ? (process.env[secret.env] ?? "") : secret.env;
      this.secretMaterial.set(secret.name, material);
    }
    for (const job of prog.everies) this.everyNext.push({ name: job.name, args: job.args, ms: job.ms, at: this.time + BigInt(job.ms) });
    for (const shared of prog.shared.values()) {
      this.shared.set(shared.name, evalExpr(shared.init, new Map()));
    }
    const screen = [...prog.screens.values()][0];
    if (screen) this.screen = screen.name;
  }

  session(name: string, id?: Value): Value {
    let state = this.sessions.get(name);
    if (!state) {
      const home = this.homeScreen();
      const locals = new Map<string, Value>();
      const presence = new Map<string, Value>();
      const base = this.visibleShared();
      for (const local of home.locals) {
        if (local.k === "local") locals.set(local.name, evalExpr(local.expr, base));
      }
      for (const p of home.presence) {
        if (p.k === "presence") presence.set(p.name, evalExpr(p.expr, base));
      }
      state = {
        id: id ?? vid(this.nextId++),
        locals,
        presence,
        cursor: 0n,
        screen: home.name,
        args: [],
        stack: [],
        scroll: new Map(),
        mode: "connected",
      };
      this.sessions.set(name, state);
    } else if (id) state.id = id;
    if (state.mode !== "suspended") this.present.add(name);
    return state.id;
  }

  account(token: string): Value {
    let id = this.accounts.get(token);
    if (!id) {
      id = vid(this.nextId++);
      this.accounts.set(token, id);
    }
    return id;
  }

  bind(name: string, token: string): Value {
    const id = this.account(token);
    this.tokens.set(name, token);
    return this.session(name, id);
  }

  close(name: string) {
    this.present.delete(name);
    const state = this.sessions.get(name);
    if (state) state.mode = "suspended";
  }

  suspend(name: string) {
    const state = this.sessions.get(name);
    if (!state) return;
    state.mode = "suspended";
    this.present.delete(name);
    const screen = this.prog.screens.get(state.screen);
    const changed: Record<string, Value> = {};
    if (screen) {
      for (const item of screen.presence) if (item.k === "presence") changed[item.name] = { t: "bool", v: false };
      changed.presence = rec({ count: vint(this.present.size) });
    }
    this.lastChanged = changed;
    this.noteCost(name, "");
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

  go(session: string, screen: string, args = this.screenArgs, push = true): boolean {
    const next = this.prog.screens.get(screen);
    if (!next) return false;
    this.session(session);
    const state = this.sessions.get(session)!;
    if (!this.screenAllowed(session, next, args)) return false;
    if (push && state.screen !== screen) state.stack.push({ screen: state.screen, args: state.args });
    state.screen = screen;
    state.args = args;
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
      this.extra[flag] = closed;
      return true;
    }
    const prev = state.stack.at(-1);
    if (!prev) return false;
    const dest = this.prog.screens.get(prev.screen);
    if (!dest || !this.screenAllowed(session, dest, prev.args)) return false;
    state.stack.pop();
    return this.go(session, prev.screen, prev.args, false);
  }

  pin(key: string) {
    const slot = this.slots.get(key) ?? emptySlot();
    if (slot.pin === 0 && slot.exclusive === 0 && slot.intents === 0) {
      slot.since = this.time;
      slot.wall = Date.now();
    }
    slot.pin++;
    this.slots.set(key, slot);
  }

  unpin(key: string) {
    const slot = this.slots.get(key);
    if (!slot || slot.pin === 0) return;
    slot.pin--;
    this.pump();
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

  unlock() {
    const held = this.kept;
    this.kept = null;
    if (held) this.release(held);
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
      if (this.time - job.at > 1000n || Date.now() - job.wall > 1000) {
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
    this.publishFlows(session);
    const applied = this.appliedScroll.get(flow);
    if (applied !== undefined) state.scroll.set(flow, applied);
  }

  deliver(gate: string, key: string, body: string, signature: string): Outcome {
    const found = this.prog.gates.find((item) => item.name === gate);
    if (!found) return { ok: false, failure: "unavailable" };
    const material = this.secretMaterial.get(found.secret) ?? "";
    if (!material) {
      this.serverLog(`gate ${gate}: missing secret ${found.secret}`);
      return { ok: false, reject: "unavailable" };
    }
    const expected = createHmac("sha256", material).update(body).digest("hex");
    if (expected !== signature) return { ok: false, failure: "forbidden" };
    const call = found.calls[0];
    if (!call) return { ok: false, failure: "unavailable" };
    const args = decodeGate(call.params, body);
    if (!args) return { ok: false, failure: "unavailable" };
    const caller = this.gateIds.get(gate) ?? this.clockId;
    return this.call(call.name, gate, args, caller, `gate:${gate}:${key}`);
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
    if (callId) {
      const saved = this.memo.get(callId);
      if (saved) return saved;
    }
    if (stamp && !this.verifyStamp(effect, stamp)) return { ok: false, failure: "forbidden" };
    const fn = this.prog.effects.get(effect);
    if (!fn) return { ok: false, failure: "unavailable" };
    if (live && this.liveStale(as, live)) return { ok: true, result: NONE };
    if (live) this.noteLive(as, live.field, live.gen);
    if (callerId) this.session(as, callerId);
    const caller = callerId ?? this.session(as);
    const env = this.env(caller, as);
    fn.params.forEach((p, i) => env.set(p.name, args[i] ?? NONE));
    const allow = fn.body.find((s) => s.k === "allow");
    if (!allow || allow.k !== "allow" || !isTruthy(this.ev(allow.expr, env))) {
      return this.remember(callId, { ok: false, failure: "forbidden" });
    }
    const needs = this.resolveNeeds(effect, fn.params.map((p) => p.name), args, caller);
    const argBytes = encode({ t: "list", xs: args.filter((_, i) => !fn.params[i]?.secret) }).length;
    this.depth++;
    let held: QueueNeed[] | null = null;
    let parked = false;
    let hold = false;
    let committed = false;
    try {
      const slot = this.acquire(needs);
      if (slot === "wait") {
        this.waiters.push({ effect, as, args, callerId, callId, stamp, live, at: this.time, wall: Date.now() });
        return { ok: false, waiting: true };
      }
      if (!slot) return { ok: false, failure: "busy" };
      held = slot;
      if (!this.charge(caller, argBytes)) return { ok: false, failure: "quota" };
      this.readsOn = true;
      this.turnReads = new Map();
      const tellsBefore = this.tells.length;
      if (!isTruthy(this.ev(allow.expr, env))) return this.remember(callId, { ok: false, failure: "forbidden" });
      const writes: [string, Value][] = [];
      const saved = this.effectResult;
      this.effectResult = NONE;
      this.turnSchedule = [];
      this.turnDeclassify = NONE;
      this.foldStats.clear();
      let result = NONE;
      try {
        this.execStmts(
          fn.body.filter((s) => s.k !== "allow"),
          env,
          writes,
          as,
        );
        result = this.effectResult;
      } catch (err) {
        if (err instanceof Reject) return this.remember(callId, { ok: false, reject: err.text });
        if (err instanceof Halt) return { ok: false, failure: err.failure };
        this.serverLog(err instanceof Error ? err.message : String(err));
        return { ok: false, reject: "unavailable" };
      }
      const schedule = [...this.turnSchedule];
      const readList: Value = {
        t: "list",
        xs: [...this.turnReads].map(([name, seq]) => rec({ name: vtext(name), seq: vint(seq) })),
      };
      const gateKey = this.turnGateKey || this.forcedGateKey;
      const declassify = this.turnDeclassify;
      const commit = (): Outcome => {
        if (live && this.liveStale(as, live)) {
          this.tells.length = tellsBefore;
          return { ok: true, result: NONE };
        }
        const owner = idKey(caller);
        const added = schedule.filter((op) => textOf(op, "op") === "after").length;
        if ((this.afters.get(owner) ?? 0) + added > this.afterQuota) return { ok: false, failure: "quota" };
        const planned: { name: string; before: Value; existed: boolean; sealed: Value }[] = [];
        for (const [name, value] of writes) {
          planned.push({ name, before: this.shared.get(name) ?? NONE, existed: this.shared.has(name), sealed: this.seal(value) });
        }
        const changed: Record<string, Value> = {};
        const logged: Record<string, Value> = {};
        for (const item of planned) {
          changed[item.name] = item.sealed;
          logged[item.name] = rec({ before: item.before, after: item.sealed });
        }
        const bytes = encode(rec(changed)).length;
        if (bytes > this.patchMax) {
          this.tells.length = tellsBefore;
          this.serverLog(`patch is ${bytes} bytes, above ${this.patchMax}`);
          return { ok: false, reject: "unavailable" };
        }
        for (const item of planned) this.shared.set(item.name, item.sealed);
        const seen = this.seq;
        this.seq++;
        const step = this.slow ? 250n : 1000n;
        this.time += step;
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
        });
        try {
          this.saved(this.log.at(-1));
        } catch (err) {
          this.log.pop();
          this.seq = seen;
          this.time -= step;
          for (const item of planned) {
            if (item.existed) this.shared.set(item.name, item.before);
            else this.shared.delete(item.name);
          }
          this.tells.length = tellsBefore;
          this.serverLog(err instanceof Error ? err.message : String(err));
          return { ok: false, reject: "unavailable" };
        }
        this.pending = applySchedule(schedule, this.pending);
        this.noteEvent(this.log.at(-1)!);
        this.afters.set(owner, (this.afters.get(owner) ?? 0) + added);
        this.lastChanged = changed;
        this.lastPatchBytes = bytes;
        this.lastEffect = effect;
        this.noteCost(as, effect);
        const state = this.sessions.get(as);
        if (state) state.cursor = this.seq;
        this.effectResult = saved;
        return this.remember(callId, { ok: true, result });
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
        const finish = () => {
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
        this.kept = held;
        hold = true;
        for (const need of held) {
          const slot = this.slots.get(need.key);
          if (!slot) continue;
          slot.since = this.time;
          slot.wall = Date.now();
        }
      }
      return outcome;
    } finally {
      this.depth--;
      this.readsOn = false;
      if (held && !parked && !hold) this.release(held);
      if (committed && !hold && !parked && this.autoDeliver && !this.delivering) this.deliverCrossings();
    }
  }

  private remember(callId: string | undefined, outcome: Outcome): Outcome {
    const memo = outcome.ok || (outcome.reject !== undefined && outcome.reject !== "unavailable") || outcome.failure === "forbidden";
    if (callId && memo) this.memo.set(callId, outcome);
    return outcome;
  }

  private charge(caller: Value, bytes: number): boolean {
    const key = idKey(caller);
    const use = this.usage.get(key) ?? { calls: 0, bytes: 0 };
    if (use.calls >= this.callQuota || use.bytes + bytes > this.byteQuota) return false;
    use.calls += 1;
    use.bytes += bytes;
    this.usage.set(key, use);
    return true;
  }

  admit(address: string, token: string): boolean {
    if (this.accounts.has(token)) return true;
    const seen = this.addresses.get(address) ?? 0;
    if (seen >= this.addressQuota) return false;
    this.addresses.set(address, seen + 1);
    return true;
  }

  verifyStamp(effect: string, stamp: { key: string; nonce: string; time: bigint; signature: string }): boolean {
    const key = this.operatorKeys.find((item) => item.id === stamp.key);
    if (!key?.active) return false;
    if (this.nonces.has(stamp.nonce)) return false;
    const skew = this.time > stamp.time ? this.time - stamp.time : stamp.time - this.time;
    if (skew > this.operatorWindow) return false;
    const expected = createHmac("sha256", key.secret).update(`${effect}.${stamp.time}.${stamp.nonce}`).digest("hex");
    if (expected !== stamp.signature) return false;
    this.nonces.add(stamp.nonce);
    return true;
  }

  reload(prog: Program) {
    Object.assign(this, { prog });
    this.screenCalls.clear();
    this.whereFree.clear();
  }

  private ev(e: SExpr, env: Env): Value {
    return evalExpr(e, env, {
      idNew: () => vid(this.nextId++),
      versions: this.prog.version,
      textMax: this.textMax,
      personal: (name) => this.personalField(name),
      onRead: (name) => {
        if (!this.readsOn || !this.prog.shared.has(name) || this.turnReads.has(name)) return;
        this.turnReads.set(name, this.seq);
      },
      onFold: (stat) => {
        this.pendingFold = stat;
      },
      declassify: (expr, value) => this.declassify(expr, value),
      query: (recv, sql, params) => this.query(recv, sql, params),
      isMessage: (name) => this.prog.messages.has(name),
      message: (name, args, env) => this.projectMessage(name, args, env),
      forgotten: (id) => this.forgotten(id),
    });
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

  private personalField(name: string): boolean {
    for (const record of this.prog.records.values()) {
      if (record.fields.some((field) => field.name === name && field.personal)) return true;
    }
    return false;
  }

  private declassify(expr: SExpr, value: Value): Value {
    if (expr.k !== "name") throw new Halt("forbidden");
    const stat = this.foldStats.get(expr.n);
    if (!stat?.personal || stat.rows < this.declassifyMin) throw new Halt("forbidden");
    const last = this.declassifyAt.get(stat.collection);
    if (this.declassifyEvery > 0 && last !== undefined && this.time - last < BigInt(this.declassifyEvery)) throw new Halt("quota");
    this.declassifyAt.set(stat.collection, this.time);
    this.turnDeclassify = rec({ collection: vtext(stat.collection), rows: vint(stat.rows), result: value });
    return value;
  }

  private resolveNeeds(effect: string, params: string[], args: Value[], caller: Value): QueueNeed[] {
    const seen = new Set<string>();
    const needs: QueueNeed[] = [];
    for (const need of effectNeeds(this.prog, effect)) {
      let next = need;
      const subject = (param: string) => (param === "caller" ? caller : args[params.indexOf(param)] ?? NONE);
      if (need.param && need.level === 1) next = { ...need, key: `1:${idKey(subject(need.param))}` };
      if (need.param && need.level === 3) next = { ...need, key: `3:${need.name}:${idKey(subject(need.param))}` };
      if (seen.has(next.key)) continue;
      seen.add(next.key);
      needs.push(next);
    }
    return needs;
  }

  private acquire(needs: QueueNeed[]): QueueNeed[] | "wait" | null {
    const ordered = [...needs].sort((a, b) => a.level - b.level || (a.key < b.key ? -1 : a.key > b.key ? 1 : 0));
    for (const need of ordered) {
      if (this.forcedFull.has(need.name)) return null;
      const slot = this.slots.get(need.key) ?? emptySlot();
      if (slot.exclusive + slot.intents + slot.pin >= this.queueCap) return null;
      const blocked =
        (need.mode === "exclusive" && (slot.exclusive > 0 || slot.intents > 0 || slot.pin > 0)) ||
        (need.mode === "intent" && (slot.exclusive > 0 || slot.pin > 0));
      if (!blocked) continue;
      const waited = this.time - (slot.since || this.time);
      const wall = slot.wall ? Date.now() - slot.wall : 0;
      if (this.depth > 1 || waited > 1000n || wall > 1000) return null;
      return "wait";
    }
    for (const need of ordered) {
      const slot = this.slots.get(need.key) ?? emptySlot();
      if (slot.exclusive === 0 && slot.intents === 0 && slot.pin === 0) {
        slot.since = this.time;
        slot.wall = Date.now();
      }
      if (need.mode === "exclusive") slot.exclusive++;
      else slot.intents++;
      this.slots.set(need.key, slot);
    }
    return ordered;
  }

  private release(needs: QueueNeed[]) {
    for (const need of needs) {
      const slot = this.slots.get(need.key);
      if (!slot) continue;
      if (need.mode === "exclusive") slot.exclusive = Math.max(0, slot.exclusive - 1);
      else slot.intents = Math.max(0, slot.intents - 1);
    }
    if (this.waiters.length) this.pump();
  }

  private pump() {
    const queued = this.waiters.splice(0);
    for (const job of queued) {
      if (this.time - job.at > 1000n || Date.now() - job.wall > 1000) {
        const outcome: Outcome = { ok: false, failure: "busy" };
        this.lastOutcome = outcome;
        job.resolve?.(outcome);
        continue;
      }
      const outcome = this.call(job.effect, job.as, job.args, job.callerId, job.callId, job.stamp, job.live);
      this.lastOutcome = outcome;
      job.resolve?.(outcome);
    }
  }

  setLocal(session: string, name: string, value: Value) {
    const state = this.sessions.get(session) ?? (this.session(session), this.sessions.get(session)!);
    if (state.presence.has(name)) state.presence.set(name, value);
    else state.locals.set(name, value);
    this.lastChanged = { [name]: value };
    this.publishFlows(session);
    this.lastChanged = { ...this.lastChanged, [name]: value };
    if (state.presence.has(name)) this.lastChanged.presence = rec({ count: vint(this.present.size) });
    this.noteCost(session, "");
  }

  runTests(): string[] {
    const failures: string[] = [];
    for (const test of this.prog.tests) {
      const world = new World(this.prog);
      try {
        world.execTest(test.body);
      } catch (err) {
        failures.push(`${test.name}: ${err instanceof Error ? err.message : String(err)}`);
      }
    }
    return failures;
  }

  snapshot(session: string, full = true): Value {
    this.session(session);
    const screen = this.screenFor(session);
    const state = this.sessions.get(session)!;
    if (!full && this.windowCacheOn && this.canSharePatch(screen)) {
      const shared = this.sharedPatch(session, screen, state);
      state.cursor = this.seq;
      return this.patchEnvelope(session, screen, state, shared.changed);
    }
    const env = this.visibleEnv(session, screen, full || this.patchNeedsPresence(screen));
    this.applyFlows(env, screen, session);
    const shell = this.patchShell();
    const body: Record<string, Value> = {
      k: vtext(full ? "snap" : "patch"),
      screen: vtext(screen.name),
      seq: shell.seq,
      bytes: shell.bytes,
      slow: shell.slow,
      presence: shell.presence,
      mode: vtext(state.mode),
      fields: shell.fields,
      flows: shell.flows,
      effects: shell.effects,
      scrolls: rec(Object.fromEntries([...state.scroll].map(([name, at]) => [name, vint(BigInt(at))]))),
      open: this.openList(session),
      forgotten: { t: "bool", v: this.callerForgotten(session) },
    };
    if (full) {
      const visible = Object.fromEntries([...env].filter(([key]) => !this.collectionName(key)));
      body.env = rec(visible);
      body.ui = uiValue(screen.ui);
      body.pures = this.purePayload(screen);
      for (const flow of this.prog.flows.values()) {
        if (env.has(flow.name)) this.windows.set(`${session}\0${flow.name}`, env.get(flow.name)!);
      }
    } else {
      body.changed = rec(this.clientChanges(session, env));
    }
    state.cursor = this.seq;
    return rec(body);
  }

  private canSharePatch(screen: Item & { k: "screen" }): boolean {
    if (Object.keys(this.extra).length > 0) return false;
    if (this.patchNeedsPresence(screen)) return false;
    const calls = this.callsFor(screen);
    for (const flow of this.prog.flows.values()) {
      if (!calls.has(flow.name) || !this.lastChanged[flow.collection]) continue;
      if (flow.params.length > 0) return false;
      for (const name of this.whereNames(flow)) {
        if (name === "caller") return false;
        const fields = this.rowFields(flow);
        if (!fields?.has(name)) return false;
      }
    }
    return true;
  }

  private sharedPatch(
    session: string,
    screen: Item & { k: "screen" },
    state: { scroll: Map<string, number> },
  ): { changed: Value; windows: [string, Value][] } {
    const key = `${screen.name}\0${this.scrollKey(state.scroll)}`;
    const hit = this.sharedPatches.get(key);
    if (hit) {
      for (const [name, value] of hit.windows) this.windows.set(`${session}\0${name}`, value);
      return hit;
    }
    const env = this.visibleEnv(session, screen, false);
    this.applyFlows(env, screen, session);
    const changed = rec(this.clientChanges(session, env));
    const windows: [string, Value][] = [];
    for (const flow of this.prog.flows.values()) {
      const value = env.get(flow.name);
      if (value) windows.push([flow.name, value]);
    }
    const built = { changed, windows };
    this.sharedPatches.set(key, built);
    return built;
  }

  private scrollKey(scroll: Map<string, number>): string {
    return [...scroll.entries()]
      .sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))
      .map(([name, at]) => `${name}=${at}`)
      .join(",");
  }

  private openList(session: string): Value {
    return { t: "list", xs: this.openEffects(session).map((name) => vtext(name)) };
  }

  private patchEnvelope(
    session: string,
    screen: Item & { k: "screen" },
    state: { mode: string; scroll: Map<string, number> },
    changed: Value,
  ): Value {
    const key = `${screen.name}\0${state.mode}\0${this.scrollKey(state.scroll)}\0${this.openEffects(session).join(",")}\0${this.callerForgotten(session) ? 1 : 0}`;
    if (this.windowCacheOn) {
      const hit = this.sharedEnvelopes.get(key);
      if (hit) return hit;
    }
    const shell = this.patchShell();
    const body: Record<string, Value> = {
      k: vtext("patch"),
      screen: vtext(screen.name),
      seq: shell.seq,
      bytes: shell.bytes,
      slow: shell.slow,
      presence: shell.presence,
      mode: vtext(state.mode),
      fields: shell.fields,
      flows: shell.flows,
      effects: shell.effects,
      scrolls: rec(Object.fromEntries([...state.scroll].map(([name, at]) => [name, vint(BigInt(at))]))),
      open: this.openList(session),
      forgotten: { t: "bool", v: this.callerForgotten(session) },
      changed,
    };
    const value = rec(body);
    if (this.windowCacheOn) this.sharedEnvelopes.set(key, value);
    return value;
  }

  screenPayload(name: string): Value {
    const screen = this.prog.screens.get(name);
    if (!screen) return rec({ k: vtext("screen"), screen: vtext(name) });
    return rec({
      k: vtext("screen"),
      screen: vtext(name),
      ui: uiValue(screen.ui),
      pures: this.purePayload(screen),
    });
  }

  reconnect(session: string, cursor: bigint): Value {
    this.session(session);
    if (cursor <= 0n || cursor > this.seq) return this.snapshot(session, true);
    this.lastChanged = this.patchesSince(cursor);
    this.lastPatchBytes = encode(rec(this.lastChanged)).length;
    return this.snapshot(session, false);
  }

  private homeScreen(): Item & { k: "screen" } {
    const screen = [...this.prog.screens.values()][0];
    if (!screen) fail({ line: 1, col: 1 }, "no screen");
    return screen;
  }

  private screenFor(session: string): Item & { k: "screen" } {
    const name = this.sessions.get(session)?.screen ?? this.screen;
    const screen = this.prog.screens.get(name) ?? this.homeScreen();
    return screen;
  }

  private currentScreen(): Item & { k: "screen" } {
    return this.prog.screens.get(this.screen) ?? this.homeScreen();
  }

  execTest(body: Stmt[]) {
    const env = this.env(NONE);
    this.execStmts(body, env, [], "test");
  }

  private execStmts(body: Stmt[], env: Env, writes: [string, Value][], session: string) {
    for (const stmt of body) {
      if (stmt.k === "allow") continue;
      if (stmt.k === "session") {
        this.session(stmt.name);
        env.set(stmt.name, this.sessions.get(stmt.name)!.id);
        continue;
      }
      if (stmt.k === "close") {
        this.close(stmt.name);
        continue;
      }
      if (stmt.k === "let") {
        this.pendingFold = null;
        const value = stmt.expr.k === "call" ? this.invoke(stmt.expr, env, session).result : this.ev(stmt.expr, env);
        env.set(stmt.name, value);
        if (this.pendingFold) this.foldStats.set(stmt.name, this.pendingFold);
        continue;
      }
      if (stmt.k === "queueFull") {
        this.forcedFull.add(stmt.name);
        try {
          this.execStmts(stmt.body, env, writes, session);
        } finally {
          this.forcedFull.delete(stmt.name);
        }
        continue;
      }
      if (stmt.k === "assign") {
        const value = this.ev(stmt.expr, env);
        if (this.prog.shared.has(stmt.name)) {
          this.shared.set(stmt.name, value);
          writes.push([stmt.name, value]);
        } else if (session !== "test") this.setLocal(session, stmt.name, value);
        env.set(stmt.name, value);
        continue;
      }
      if (stmt.k === "forget") {
        this.redact(this.ev(stmt.subject, env));
        continue;
      }
      if (stmt.k === "write") {
        const value = plain(this.ev(stmt.expr, env));
        const index = stmt.path.steps.find((step) => step.k === "index");
        const named = stmt.path.steps.find((step) => step.k === "field");
        if (index?.k === "index" && named?.k === "field") {
          const key = this.ev(index.i, env);
          const cur = env.get(stmt.path.root);
          const xs = cur?.t === "list" ? [...cur.xs] : [];
          const at = xs.findIndex((item) => sameRow(item, key));
          const row = at >= 0 ? xs[at]! : rec({ id: key });
          const nextRow = keepType(row, setField(row, named.name, value));
          if (at >= 0) xs[at] = nextRow;
          else xs.push(nextRow);
          const next: Value = { t: "list", xs };
          writes.push([stmt.path.root, next]);
          env.set(stmt.path.root, next);
          continue;
        }
        if (index?.k === "index" && stmt.path.steps.length === 1) {
          const key = this.ev(index.i, env);
          const cur = env.get(stmt.path.root);
          const xs = cur?.t === "list" ? [...cur.xs] : [];
          const at = xs.findIndex((item) => sameRow(item, key));
          if (at >= 0) xs[at] = value;
          else xs.push(value);
          const next: Value = { t: "list", xs };
          writes.push([stmt.path.root, next]);
          env.set(stmt.path.root, next);
          continue;
        }
        if (stmt.path.steps.length === 0) {
          writes.push([stmt.path.root, value]);
          env.set(stmt.path.root, value);
        }
        continue;
      }
      if (stmt.k === "reject") throw new Reject(stmt.text);
      if (stmt.k === "call") {
        this.invoke(stmt, env, session);
        continue;
      }
      if (stmt.k === "result") {
        this.effectResult = this.ev(stmt.expr, env);
        continue;
      }
      if (stmt.k === "after") {
        const at = this.time + BigInt(stmt.ms);
        const args = stmt.args.map((arg) => this.ev(arg, env));
        const op: Record<string, Value> = { op: vtext("after"), name: vtext(stmt.name), args: { t: "list", xs: args }, at: vint(at) };
        if (stmt.key) {
          const key = crossingText(this.ev(stmt.key, env));
          if (!key || !stmt.compensate) throw new Halt("unavailable");
          op.key = vtext(key);
          op.from = vtext(this.worldId);
          op.undo = vtext(stmt.compensate.name);
          op.undoArgs = { t: "list", xs: stmt.compensate.args.map((arg) => this.ev(arg, env)) };
        }
        this.turnSchedule.push(rec(op));
        continue;
      }
      if (stmt.k === "stop") {
        const args = stmt.args.map((arg) => this.ev(arg, env));
        this.turnSchedule.push(rec({ op: vtext("stop"), name: vtext(stmt.name), args: { t: "list", xs: args } }));
        continue;
      }
      if (stmt.k === "drop") {
        const index = stmt.path.steps.find((step) => step.k === "index");
        if (index?.k === "index") {
          const key = this.ev(index.i, env);
          const cur = env.get(stmt.path.root);
          const xs = cur?.t === "list" ? cur.xs.filter((item) => !sameRow(item, key)) : [];
          const next: Value = { t: "list", xs };
          writes.push([stmt.path.root, next]);
          env.set(stmt.path.root, next);
        }
        continue;
      }
      if (stmt.k === "at") {
        this.advance(stmt.ms);
        this.execStmts(stmt.body, env, writes, session);
        continue;
      }
      if (stmt.k === "gateCall") {
        const token = `${stmt.name}\0${stmt.key}`;
        const seenAt = this.gateSeen.get(token);
        if (seenAt !== undefined && this.gateKeyTtl > 0 && this.time - seenAt > BigInt(this.gateKeyTtl)) {
          this.lastOutcome = { ok: false, failure: "unavailable" };
          continue;
        }
        if (!this.gateKeys.has(token)) {
          const before = this.seq;
          const caller = this.gateIds.get(stmt.name) ?? this.clockId;
          const prevCaller = this.forcedCaller;
          const prevAs = this.forcedAs;
          const prevKey = this.turnGateKey;
          this.forcedCaller = caller;
          this.forcedAs = stmt.name;
          this.turnGateKey = token;
          this.session(stmt.name, caller);
          this.execStmts(stmt.body, env, writes, stmt.name);
          this.forcedCaller = prevCaller;
          this.forcedAs = prevAs;
          this.turnGateKey = prevKey;
          if (this.seq > before) {
            this.gateKeys.add(token);
            this.gateSeen.set(token, this.time);
          }
        }
        continue;
      }
      if (stmt.k === "expect") {
        if (!isTruthy(this.evalTest(stmt.expr, env))) {
          throw new Error(`expected ${showExpr(stmt.expr)} at seq ${this.seq}`);
        }
        continue;
      }
      if (stmt.k === "expectFailure") {
        if (!(this.lastOutcome.ok === false && this.lastOutcome.failure === stmt.name)) {
          throw new Error(`expected failure ${stmt.name}`);
        }
        this.lastOutcome = { ok: true, result: NONE };
        continue;
      }
      if (stmt.k === "expectReject") {
        if (!(this.lastOutcome.ok === false && this.lastOutcome.reject === stmt.text)) {
          throw new Error(`expected reject ${stmt.text}`);
        }
        this.lastOutcome = { ok: true, result: NONE };
        continue;
      }
      if (stmt.k === "tell") {
        const told = stmt.args.map((arg) => this.ev(arg, env));
        const who = session === "test" ? ([...this.sessions.keys()].at(-1) ?? "test") : session;
        if (stmt.op === "go") {
          this.screenArgs = told;
          if (!this.go(who, stmt.arg, told)) continue;
        } else if (stmt.op === "back") {
          this.back(who);
        } else if (stmt.op === "scroll") {
          this.scrollWord(who, stmt.arg);
        }
        this.tells.push({ op: stmt.op, arg: stmt.arg, args: told });
        continue;
      }
      if (stmt.k === "if") {
        if (stmt.cond.k === "is" && stmt.cond.pattern.k === "some") {
          const subject = this.ev(stmt.cond.a, env);
          if (subject.t === "some") {
            const name = stmt.cond.pattern.name;
            const prev = env.get(name);
            const had = env.has(name);
            env.set(name, subject.v);
            this.execStmts(stmt.then, env, writes, session);
            if (had && prev) env.set(name, prev);
            else env.delete(name);
          } else this.execStmts(stmt.else, env, writes, session);
          continue;
        }
        const branch = isTruthy(this.ev(stmt.cond, env)) ? stmt.then : stmt.else;
        this.execStmts(branch, env, writes, session);
      }
    }
  }

  private evalTest(e: SExpr, env: Env): Value {
    const wrapped = new Map(env);
    this.bindRuntime(wrapped);
    wrapped.set("history", this.historyValue());
    wrapped.set("presence", rec({ count: vint(this.present.size) }));
    for (const [name, state] of this.sessions) wrapped.set(name, state.id);
    for (const effect of this.prog.effects.keys()) {
      if (!wrapped.has(effect)) wrapped.set(effect, vtext(effect));
    }
    for (const [name, value] of this.visibleShared()) wrapped.set(name, value);
    return this.ev(e, wrapped);
  }

  private historyValue(): Value {
    const last = this.log.at(-1);
    return rec({
      empty: { t: "bool", v: this.log.length === 0 },
      last: last ? rec({ name: vtext(last.name), who: last.caller }) : rec({ name: vtext(""), who: NONE }),
      names: { t: "list", xs: this.log.map((event) => vtext(event.name)) },
    });
  }

  private bindRuntime(env: Env) {
    env.set("clock", this.clockId);
    env.set("operator", this.operatorId);
    for (const [name, id] of this.gateIds) env.set(name, id);
    for (const [name, value] of this.secrets) env.set(name, value);
  }

  private invoke(stmt: { name: string; args: SExpr[]; as?: string }, env: Env, session: string): Outcome & { result: Value } {
    const as = stmt.as ?? this.forcedAs ?? ([...this.sessions.keys()].at(-1) ?? session);
    if (stmt.as) this.session(stmt.as);
    const args = stmt.args.map((arg) => this.ev(arg, env));
    const outcome = this.call(stmt.name, as, args, stmt.as ? undefined : this.forcedCaller);
    this.lastOutcome = outcome;
    if (outcome.ok) this.sync(env);
    return outcome.ok ? outcome : { ...outcome, result: NONE };
  }

  private fireDue() {
    const due = this.pending.filter((job) => job.at <= this.time);
    this.pending = this.pending.filter((job) => job.at > this.time);
    for (const job of due) this.call(job.name, "clock", job.args, this.clockId);
    for (const job of this.everyNext) {
      if (job.ms <= 0) continue;
      while (job.at <= this.time) {
        const env = this.env(this.clockId, "clock");
        this.call(job.name, "clock", job.args.map((arg) => this.ev(arg, env)), this.clockId);
        job.at += BigInt(job.ms);
      }
    }
  }

  private env(caller: Value, session?: string): Env {
    const env = this.visibleShared();
    env.set("caller", caller);
    this.bindRuntime(env);
    if (session) {
      const state = this.sessions.get(session);
      if (state) {
        for (const [k, v] of state.locals) env.set(k, v);
        for (const [k, v] of state.presence) env.set(k, v);
      }
    }
    return env;
  }

  private visibleShared(): Env {
    const env: Env = new Map();
    const state = this.at === null ? this.shared : this.folded(this.at);
    for (const [name, value] of state) env.set(name, value);
    return env;
  }

  private patchShell() {
    if (this.windowCacheOn && this.frameShell && this.frameSeq === this.seq) return this.frameShell;
    this.frameSeq = this.seq;
    this.frameShell = {
      fields: { t: "list", xs: this.lastFields.map((name) => vtext(name)) },
      flows: { t: "list", xs: this.lastFlows.map((name) => vtext(name)) },
      effects: { t: "list", xs: this.lastEffect ? [vtext(this.lastEffect)] : [] },
      slow: { t: "bool", v: this.slow },
      bytes: vint(this.lastPatchBytes),
      presence: vint(this.present.size),
      seq: vint(this.seq),
    };
    return this.frameShell;
  }

  private patchNeedsPresence(screen: Item & { k: "screen" }): boolean {
    const presence = new Set(
      screen.presence.flatMap((item) => (item.k === "presence" ? [item.name] : [])),
    );
    for (const name of Object.keys(this.lastChanged)) {
      if (name === "presence" || presence.has(name)) return true;
    }
    const calls = this.callsFor(screen);
    for (const flow of this.prog.flows.values()) {
      if (!calls.has(flow.name) || !this.lastChanged[flow.collection]) continue;
      for (const name of this.whereNames(flow)) if (presence.has(name)) return true;
    }
    return false;
  }

  private callsFor(screen: Item & { k: "screen" }): Map<string, SExpr[]> {
    const found = this.screenCalls.get(screen.name);
    if (found) return found;
    const calls = flowCalls(screen.ui);
    this.screenCalls.set(screen.name, calls);
    return calls;
  }

  private visibleEnv(session: string, screen: Item & { k: "screen" }, withPresence = true): Env {
    const env = this.visibleShared();
    const state = this.sessions.get(session);
    if (state) {
      env.set("caller", state.id);
      for (const [k, v] of state.locals) env.set(k, v);
      for (const [k, v] of state.presence) env.set(k, v);
    }
    for (const local of screen.locals) {
      if (local.k === "local" && !env.has(local.name)) env.set(local.name, evalExpr(local.expr, env));
    }
    for (const p of screen.presence) {
      if (p.k !== "presence") continue;
      const own = state?.presence.get(p.name);
      if (!withPresence) {
        if (!env.has(p.name)) env.set(p.name, own ?? evalExpr(p.expr, env));
        continue;
      }
      const fallback = evalExpr(p.expr, env);
      env.set(p.name, this.shownPresence(session, screen, p.name, own, fallback));
    }
    const args = state?.args ?? this.screenArgs;
    screen.params.forEach((param, index) => {
      if (!env.has(param.name)) env.set(param.name, args[index] ?? NONE);
    });
    if (withPresence) env.set("presence", this.presenceRecord(session, screen));
    return env;
  }

  arrive(name: string, cursor: bigint) {
    this.session(name);
    const state = this.sessions.get(name)!;
    state.mode = cursor > 0n && cursor < this.seq ? "late" : "caught_up";
    this.present.add(name);
  }

  markCaughtUp(name: string) {
    const state = this.sessions.get(name);
    if (state && state.mode !== "suspended") state.mode = "caught_up";
  }

  private presenceRecord(session: string, screen: Item & { k: "screen" }): Value {
    const fields: Record<string, Value> = { count: vint(this.present.size) };
    const viewer = this.sessions.get(session);
    const allowed = !viewer || this.screenAllowed(session, screen, viewer.args);
    for (const item of screen.presence) {
      if (item.k !== "presence") continue;
      const xs: Value[] = [];
      if (allowed) {
        for (const [other, state] of this.sessions) {
          if (other === session || !this.present.has(other) || state.screen !== screen.name) continue;
          if (!this.screenAllowed(other, screen, state.args)) continue;
          const value = state.presence.get(item.name);
          if (value) xs.push(value);
        }
      }
      fields[item.name] = { t: "list", xs };
    }
    return rec(fields);
  }

  private shownPresence(session: string, screen: Item & { k: "screen" }, name: string, own: Value | undefined, fallback: Value): Value {
    const mine = own ?? fallback;
    const viewer = this.sessions.get(session);
    if (viewer && !this.screenAllowed(session, screen, viewer.args)) return mine;
    const others = [...this.sessions.entries()].filter(([other, state]) => {
      if (other === session || !this.present.has(other) || state.screen !== screen.name) return false;
      return this.screenAllowed(other, screen, state.args);
    });
    if (mine.t !== "bool") return mine;
    const on = mine.v || others.some(([, state]) => {
      const value = state.presence.get(name);
      return value?.t === "bool" && value.v;
    });
    return { t: "bool", v: on };
  }

  private collectionName(name: string): boolean {
    return this.prog.shared.get(name)?.init.k === "list";
  }

  private clientChanges(session: string, env: Env): Record<string, Value> {
    const changed: Record<string, Value> = { ...this.extra };
    this.extra = {};
    for (const [name, value] of Object.entries(this.lastChanged)) {
      if (this.collectionName(name)) continue;
      changed[name] = name === "presence" && env.has("presence")
        ? env.get("presence")!
        : this.hasPresence(session, name) && env.has(name)
          ? env.get(name)!
          : value;
    }
    for (const flow of this.prog.flows.values()) {
      if (this.lastChanged[flow.collection] && env.has(flow.name)) {
        changed[flow.name] = this.flowPatch(session, flow.name, env.get(flow.name)!);
      }
    }
    return changed;
  }

  private applyFlows(env: Env, screen: Item & { k: "screen" }, session: string) {
    const calls = this.callsFor(screen);
    for (const flow of this.prog.flows.values()) {
      const args = calls.get(flow.name);
      if (flow.params.length > 0 && !args) continue;
      const scope = new Map(env);
      flow.params.forEach((param, i) => {
        const arg = args?.[i];
        if (arg) scope.set(param.name, evalExpr(arg, env));
      });
      env.set(flow.name, this.window(flow, scope, this.sessions.get(session)?.scroll.get(flow.name) ?? 0));
    }
  }

  private window(flow: Item & { k: "flow" }, env: Env, offset = 0): Value {
    const cacheKey = this.windowCacheOn ? this.windowKey(flow, env, offset) : null;
    if (cacheKey) {
      if (this.windowCacheSeq !== this.seq) {
        this.windowCache.clear();
        this.windowCacheSeq = this.seq;
      }
      const hit = this.windowCache.get(cacheKey);
      if (hit) {
        this.appliedScroll.set(flow.name, hit.start);
        return hit.value;
      }
    }
    const value = this.computeWindow(flow, env, offset);
    if (cacheKey) this.windowCache.set(cacheKey, { value, start: this.appliedScroll.get(flow.name) ?? offset });
    return value;
  }

  private windowKey(flow: Item & { k: "flow" }, env: Env, offset: number): string | null {
    const fields = this.rowFields(flow);
    const parts = [flow.name, String(offset)];
    for (const param of flow.params) {
      const printed = finger(env.get(param.name));
      if (printed === null) return null;
      parts.push(param.name, printed);
    }
    for (const name of this.whereNames(flow)) {
      if (flow.params.some((param) => param.name === name)) continue;
      if (name !== "caller" && fields?.has(name)) continue;
      if (!fields && name !== "caller") return null;
      const printed = finger(env.get(name));
      if (printed === null) return null;
      parts.push(name, printed);
    }
    return parts.join("\0");
  }

  private whereNames(flow: Item & { k: "flow" }): string[] {
    const found = this.whereFree.get(flow.name);
    if (found) return found;
    const names = flow.where ? [...new Set(freeNames(flow.where))] : [];
    this.whereFree.set(flow.name, names);
    return names;
  }

  private rowFields(flow: Item & { k: "flow" }): Set<string> | null {
    if (!flow.view) return null;
    const view = this.prog.views.get(flow.view);
    const record = view ? this.prog.records.get(view.of) : undefined;
    if (!record) return null;
    return new Set(record.fields.map((item) => item.name));
  }

  private computeWindow(flow: Item & { k: "flow" }, env: Env, offset: number): Value {
    const coll = env.get(flow.collection);
    const rows = coll?.t === "list" ? coll.xs : [];
    let xs = rows.filter((row) => {
      if (!flow.where) return true;
      const scope = new Map(env);
      if (row.t === "rec") {
        for (const [key, value] of row.f) {
          if (key === "caller" || flow.params.some((p) => p.name === key)) continue;
          scope.set(key, reveal(value) ?? NONE);
        }
      }
      return isTruthy(evalExpr(flow.where, scope));
    });
    if (flow.sort) {
      const key = flow.sort;
      xs.sort((a, b) => compareValues(field(a, key), field(b, key)));
    }
    const take = Math.min(flow.limit, this.flowCap);
    const start = Math.min(Math.max(0, offset), Math.max(0, xs.length - take));
    this.appliedScroll.set(flow.name, start);
    xs = xs.slice(start, start + take).map((row) => project(this.prog, flow.view, row));
    return { t: "list", xs };
  }

  private flowPatch(session: string, name: string, next: Value): Value {
    const key = `${session}\0${name}`;
    const prev = this.windows.get(key);
    this.windows.set(key, next);
    if (!prev) return next;
    return rowDelta(prev, next);
  }

  private publishFlows(session: string) {
    const screen = this.screenFor(session);
    const env = this.visibleEnv(session, screen);
    this.applyFlows(env, screen, session);
    const changed: Record<string, Value> = {};
    for (const flow of this.prog.flows.values()) {
      if (env.has(flow.name)) changed[flow.name] = this.flowPatch(session, flow.name, env.get(flow.name)!);
    }
    this.lastChanged = changed;
    this.noteCost(session, "");
  }

  private noteCost(session: string, effect: string) {
    const fields = Object.keys(this.lastChanged).filter((name) => !this.prog.flows.has(name) && !this.collectionName(name));
    const flows = Object.keys(this.lastChanged).filter((name) => this.prog.flows.has(name));
    for (const flow of this.prog.flows.values()) {
      if (this.lastChanged[flow.collection] && !flows.includes(flow.name)) flows.push(flow.name);
    }
    this.lastFields = fields;
    this.lastFlows = flows;
    this.lastEffect = effect;
    void session;
  }

  private purePayload(screen: Item & { k: "screen" }): Value {
    const names = new Set(reachablePures(this.prog, screen));
    return {
      t: "list",
      xs: [...this.prog.pures.values()]
        .filter((pure) => names.has(pure.name))
        .map((pure) =>
          rec({
            name: vtext(pure.name),
            params: { t: "list", xs: pure.params.map((param) => vtext(param.name)) },
            body: exprValue(pure.body),
          }),
        ),
    };
  }

  private screenAllowed(session: string, screen: Item & { k: "screen" }, args: Value[]): boolean {
    if (!screen.allow) return true;
    const env = this.visibleShared();
    const state = this.sessions.get(session);
    env.set("caller", state?.id ?? NONE);
    this.bindRuntime(env);
    screen.params.forEach((param, index) => env.set(param.name, args[index] ?? NONE));
    return isTruthy(this.ev(screen.allow, env));
  }

  private resetSurface(state: SessionState, screen: Item & { k: "screen" }) {
    const base = this.visibleShared();
    state.locals.clear();
    state.presence.clear();
    for (const local of screen.locals) {
      if (local.k === "local") state.locals.set(local.name, evalExpr(local.expr, base));
    }
    for (const item of screen.presence) {
      if (item.k === "presence") state.presence.set(item.name, evalExpr(item.expr, base));
    }
  }

  private scrollWord(session: string, word: string) {
    this.session(session);
    const state = this.sessions.get(session)!;
    const offset = word === "bottom" ? 1_000_000 : 0;
    for (const flow of this.prog.flows.values()) state.scroll.set(flow.name, offset);
  }

  private liveStale(session: string, live: LiveCall): boolean {
    const cur = this.liveGen.get(`${session}\0${live.field}`) ?? 0n;
    return live.gen < cur;
  }

  private query(recv: Value, sql: string, params: Value[]): Value {
    if (recv.t !== "tag" || !recv.name.startsWith("secret:")) throw new Error("query needs a secret");
    const name = recv.name.slice("secret:".length);
    const secret = this.prog.secrets.find((item) => item.name === name);
    if (!secret || secret.source !== "connect") throw new Error("query needs a connection");
    if (this.down.has(name) || this.secretMaterial.get(name) === "down") {
      throw new Error(`connection ${name} is down`);
    }
    let db = this.databases.get(name);
    if (!db) {
      db = new Map();
      this.databases.set(name, db);
    }
    return runQuery(db, sql, params);
  }

  private serverLog(detail: string) {
    this.logs.push(detail);
    console.error(detail);
  }

  private sync(env: Env) {
    for (const [name, value] of this.shared) env.set(name, value);
  }

  private markArgs(params: { personal?: string; name: string }[], args: Value[], caller: Value): Value[] {
    const logged: Value[] = [];
    args.forEach((arg, i) => {
      const param = params[i];
      if (param?.secret) return;
      if (!param?.personal) {
        logged.push(arg);
        return;
      }
      const subject = param.personal === "caller" ? caller : args[params.findIndex((item) => item.name === param.personal)] ?? NONE;
      logged.push({ t: "personal", subject, v: plain(arg) });
    });
    return logged;
  }

  private seal(value: Value): Value {
    if (value.t === "list") return { t: "list", xs: value.xs.map((item) => this.seal(item)) };
    if (value.t === "rec" && value.type) {
      const record = this.prog.records.get(value.type);
      if (!record) return value;
      const f = value.f.map(([key, fieldValue]) => {
        const decl = record.fields.find((field) => field.name === key);
        const revealed = fieldValue.t === "personal" ? fieldValue.v : fieldValue;
        if (fieldValue.t === "forgotten" || revealed.t === "forgotten") return [key, { t: "forgotten" }] as [string, Value];
        const inner = this.seal(plain(fieldValue));
        if (!decl?.personal) return [key, inner] as [string, Value];
        const subject = reveal(value.f.find((pair) => pair[0] === decl.personal)?.[1]) ?? NONE;
        return [key, { t: "personal" as const, subject, v: inner }] as [string, Value];
      });
      return { ...value, f };
    }
    if (value.t === "personal") return { ...value, v: this.seal(value.v) };
    return value;
  }

  private redact(id: Value) {
    const walk = (value: Value): Value => {
      if (value.t === "personal") return equal(value.subject, id) ? { t: "forgotten" } : { ...value, v: walk(value.v) };
      if (value.t === "list") return { t: "list", xs: value.xs.map(walk) };
      if (value.t === "rec") return { ...value, f: value.f.map(([key, fieldValue]) => [key, walk(fieldValue)]) };
      return value;
    };
    for (const event of this.log) {
      event.writes = walk(event.writes);
      event.args = walk(event.args);
      event.result = walk(event.result);
      event.declassify = walk(event.declassify);
      event.schedule = walk(event.schedule);
    }
    if (this.compacted) {
      const state = new Map<string, Value>();
      for (const [key, value] of this.compacted.state) state.set(key, walk(value));
      this.compacted = {
        ...this.compacted,
        state,
        pending: this.compacted.pending.map((job) => ({ ...job, args: job.args.map(walk) })),
        crossings: this.compacted.crossings.map((job) => ({ ...job, args: job.args.map(walk), elseArgs: job.elseArgs.map(walk) })),
      };
    }
    for (const [key, value] of this.shared) this.shared.set(key, walk(value));
    const redactJob = (job: Crossing): Crossing => ({ ...job, args: job.args.map(walk), elseArgs: job.elseArgs.map(walk) });
    this.outbox = this.outbox.map(redactJob);
    if (this.lastCrossing) this.lastCrossing = redactJob(this.lastCrossing);
    this.reindex();
    this.forgetDone.add(idKey(id));
    this.saved();
  }

  exportLog(): Uint8Array {
    return encode(this.logRoot(this.log.map(eventValue)));
  }

  private diskLog(): Uint8Array {
    const parts = [LOG_MAGIC, u32bytes(this.log.length), frame(encode(this.logRoot([]))), ...this.log.map((event) => frame(encode(eventValue(event))))];
    const len = parts.reduce((sum, part) => sum + part.length, 0);
    const out = new Uint8Array(len);
    let at = 0;
    for (const part of parts) {
      out.set(part, at);
      at += part.length;
    }
    return out;
  }

  private logRoot(events: Value[]): Value {
    const accounts: Record<string, Value> = {};
    for (const [token, id] of this.accounts) accounts[token] = id;
    const gates: Record<string, Value> = {};
    for (const [name, id] of this.gateIds) gates[name] = id;
    return rec({
      k: vtext("skelpy-log"),
      header: {
        t: "list",
        xs: this.header.records.map((record) => rec({ name: vtext(record.name), version: vint(record.version), hash: vtext(record.hash) })),
      },
      next: vint(this.nextId),
      seq: vint(this.seq),
      time: vint(this.time),
      accounts: rec(accounts),
      gates: rec(gates),
      events: { t: "list", xs: events },
      snapshot: snapshotValue(this.compacted),
      forgotten: { t: "list", xs: [...this.forgetDone].map((key) => vtext(key)) },
    });
  }

  logCut: { bytes: number; events: number } | null = null;

  loadLog(bytes: Uint8Array): number {
    const framed = hasMagic(bytes);
    const scanned = framed ? scanFrames(bytes) : legacyFrames(bytes);
    const { values: frames, end, lost } = scanned;
    this.logCut = lost > 0 || end < bytes.length ? { bytes: bytes.length - end, events: lost } : null;
    const root = frames[0];
    if (!root) return end;
    const header = readHeader(root);
    assertSchema(this.prog, header);
    const embedded = field(root, "events");
    const embeddedEvents = embedded?.t === "list" ? embedded.xs : [];
    this.log = (embeddedEvents.length > 0 ? embeddedEvents : frames.slice(1)).map(eventFrom);
    const seq = field(root, "seq");
    const time = field(root, "time");
    const next = field(root, "next");
    if (seq?.t === "int") this.seq = seq.n;
    if (time?.t === "int") this.time = time.n;
    if (next?.t === "int") this.nextId = Number(next.n);
    this.accounts.clear();
    const accounts = field(root, "accounts");
    if (accounts?.t === "rec") for (const [token, id] of accounts.f) this.accounts.set(token, id);
    const gates = field(root, "gates");
    if (gates?.t === "rec") for (const [name, id] of gates.f) this.gateIds.set(name, id);
    for (const gate of this.prog.gates) if (!this.gateIds.has(gate.name)) this.gateIds.set(gate.name, vid(this.nextId++));
    this.compacted = snapshotFrom(field(root, "snapshot"));
    this.restoreShared();
    this.pending = replayPending(this.log, this.compacted?.pending ?? []);
    const kept = this.compacted?.gateKeys ?? [];
    this.gateKeys = new Set([...kept, ...this.log.map((event) => event.gateKey).filter((key) => key.length > 0)]);
    this.doneCross = new Set([...this.gateKeys].filter((key) => key.startsWith(CROSS)).map(carriedKey));
    this.outbox = foldCrossings(this.log, this.compacted?.crossings ?? [], this.doneCross);
    const forgotten = field(root, "forgotten");
    if (forgotten?.t === "list") {
      for (const item of forgotten.xs) if (item.t === "text") this.forgetDone.add(item.s);
    }
    this.reindex();
    this.rebuildOrder();
    if (this.autoDeliver) this.deliverCrossings();
    for (const job of this.everyNext) {
      const last = [...this.log].reverse().find((event) => event.name === job.name);
      job.at = (last?.time ?? this.time) + BigInt(job.ms);
    }
    const oneFrame = embeddedEvents.length > 0 && frames.length === 1;
    this.durable = framed && !oneFrame ? this.log.length : 0;
    return end;
  }

  advance(ms: number) {
    this.time += BigInt(ms);
    this.fireDue();
    if (this.autoDeliver) this.deliverCrossings();
  }

  openEffects(session: string): string[] {
    const id = this.sessions.get(session)?.id;
    if (!id) return [];
    const caller = idKey(id);
    return [...new Set(this.outbox.filter((job) => job.callerKey === caller).map((job) => job.source))];
  }

  deliverCrossings(): number {
    if (this.delivering) return 0;
    this.delivering = true;
    let count = 0;
    try {
      for (;;) {
        const job = this.headCrossing();
        if (!job) break;
        const result = this.receive(job);
        if (result !== "done") break;
        count++;
      }
    } finally {
      this.delivering = false;
    }
    return count;
  }

  step(index: number): string {
    const job = this.outbox[index];
    if (!job) return "duplicate";
    return this.guard(() => this.receive(job));
  }

  again(): string {
    if (!this.lastCrossing) return "later";
    return this.guard(() => this.receive(this.lastCrossing!));
  }

  miss(): string {
    if (!this.headCrossing()) return "later";
    this.dropped++;
    return "drop";
  }

  hand(other: World): string {
    const job = this.headCrossing();
    if (!job) return "later";
    const result = other.accept(job, `${job.from || this.worldId}:${job.intent}`);
    if (result === "done" || result === "duplicate") this.acknowledge(job.key);
    return result;
  }

  accept(job: Crossing, group?: string): string {
    if (this.doneCross.has(job.key)) return "duplicate";
    const intent = group ?? `${job.callerKey}:${job.intent}`;
    if (job.ord !== (this.nextOrd.get(intent) ?? 0)) return "held";
    const result = this.guard(() => {
      this.lastCrossing = job;
      const gate = `${CROSS}${job.key}\0${intent}\0${job.ord}`;
      if (this.runCrossing(job.name, job.args, gate)) return "done";
      if (job.elseName && this.runCrossing(job.elseName, job.elseArgs, gate)) return "done";
      return "retry";
    });
    if (result === "done") this.nextOrd.set(intent, job.ord + 1);
    return result;
  }

  private acknowledge(key: string) {
    if (this.doneCross.has(key)) return;
    this.seq += 1n;
    const event: Event = {
      seq: this.seq,
      time: this.time,
      caller: this.clockId,
      name: "ack",
      args: { t: "list", xs: [] },
      result: NONE,
      reads: { t: "list", xs: [] },
      writes: rec({}),
      schema: Object.fromEntries(this.prog.version),
      schedule: { t: "list", xs: [] },
      gateKey: CROSS + key,
      declassify: NONE,
    };
    this.log.push(event);
    this.noteEvent(event);
    this.saved(event);
  }

  private rebuildOrder() {
    this.nextOrd.clear();
    for (const event of this.log) {
      if (!event.gateKey.startsWith(CROSS)) continue;
      const parts = event.gateKey.slice(CROSS.length).split("\0");
      if (parts.length < 3) continue;
      const intent = parts[1]!;
      const ord = Number(parts[2]);
      const seen = this.nextOrd.get(intent) ?? 0;
      if (ord + 1 > seen) this.nextOrd.set(intent, ord + 1);
    }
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

  private headCrossing(): Crossing | undefined {
    let best: Crossing | undefined;
    for (const job of this.outbox) {
      if (job.at > this.time) continue;
      const head = this.outbox.reduce((min, item) => (item.intent === job.intent ? Math.min(min, item.ord) : min), job.ord);
      if (job.ord !== head) continue;
      if (!best || job.intent < best.intent || (job.intent === best.intent && job.ord < best.ord)) best = job;
    }
    return best;
  }

  private receive(job: Crossing): string {
    if (this.doneCross.has(job.key)) return "duplicate";
    if (job.at > this.time) return "later";
    const listed = this.outbox.find((item) => item.intent === job.intent && item.key === job.key);
    if (!listed) return "duplicate";
    const head = this.outbox.reduce((min, item) => (item.intent === job.intent ? Math.min(min, item.ord) : min), listed.ord);
    if (listed.ord !== head) return "held";
    this.outbox = this.outbox.filter((item) => item !== listed);
    this.lastCrossing = listed;
    const ran = this.runCrossing(listed.name, listed.args);
    if (ran) return "done";
    const undone = listed.elseName ? this.runCrossing(listed.elseName, listed.elseArgs) : false;
    if (undone) return "done";
    this.outbox.push(listed);
    return "retry";
  }

  private runCrossing(name: string, args: Value[], gate?: string): boolean {
    const before = this.seq;
    this.forcedGateKey = gate ?? CROSS + (this.lastCrossing?.key ?? "");
    const outcome = this.call(name, "clock", args, this.clockId);
    this.forcedGateKey = "";
    return outcome.ok && this.seq > before;
  }

  private noteEvent(event: Event) {
    this.outbox = foldCrossings([event], this.outbox, this.doneCross);
    if (event.gateKey.startsWith(CROSS)) this.gateKeys.add(event.gateKey);
    this.reindex();
  }

  forgotten(id: Value): boolean {
    const key = idKey(id);
    return this.forgetDone.has(key) && (this.personalIndex.get(key)?.size ?? 0) === 0;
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
    for (const [name, value] of this.shared) this.indexPersonal(value, `name:${name}`);
    for (const event of this.log) {
      this.indexPersonal(event.writes, `log:${event.seq}`);
      this.indexPersonal(event.args, `log:${event.seq}`);
      this.indexPersonal(event.schedule, `log:${event.seq}`);
    }
    for (const job of this.outbox) {
      for (const arg of job.args) this.indexPersonal(arg, `msg:${job.key}`);
      for (const arg of job.elseArgs) this.indexPersonal(arg, `msg:${job.key}`);
    }
  }

  private indexPersonal(value: Value, domain: string) {
    const walk = (item: Value, dom: string) => {
      if (item.t === "personal") {
        const key = idKey(item.subject);
        const found = this.personalIndex.get(key) ?? new Set<string>();
        found.add(dom);
        this.personalIndex.set(key, found);
        this.forgetDone.delete(key);
        walk(item.v, dom);
        return;
      }
      if (item.t === "list") {
        for (const child of item.xs) {
          const id = child.t === "rec" ? child.f.find((pair) => pair[0] === "id")?.[1] : undefined;
          walk(child, id ? `${dom}:${idKey(reveal(id) ?? id)}` : dom);
        }
        return;
      }
      if (item.t === "rec") for (const [, child] of item.f) walk(child, dom);
      if (item.t === "some") walk(item.v, dom);
    };
    walk(value, domain);
  }

  compact(untilSeq: bigint) {
    const dropped = this.log.filter((event) => event.seq <= untilSeq);
    if (dropped.length === 0) return;
    const cutoff = dropped.at(-1)!;
    const state = this.folded(cutoff.time);
    const pending = replayPending(dropped, this.compacted?.pending ?? []);
    const gateKeys = [...(this.compacted?.gateKeys ?? []), ...dropped.map((event) => event.gateKey).filter((key) => key.length > 0)];
    const folded = new Set(gateKeys.filter((key) => key.startsWith(CROSS)).map(carriedKey));
    const crossings = foldCrossings(dropped, this.compacted?.crossings ?? [], folded);
    this.compacted = { time: cutoff.time, seq: cutoff.seq, state, pending, gateKeys, crossings };
    this.log = this.log.filter((event) => event.seq > untilSeq);
    this.pending = replayPending(this.log, pending);
    this.gateKeys = new Set([...gateKeys, ...this.log.map((event) => event.gateKey).filter((key) => key.length > 0)]);
    this.doneCross = new Set([...this.gateKeys].filter((key) => key.startsWith(CROSS)).map(carriedKey));
    this.outbox = foldCrossings(this.log, crossings, this.doneCross);
    this.reindex();
    this.saved();
  }

  private restoreShared() {
    const state = this.folded(null);
    this.shared = state;
  }

  private saved(event?: Event) {
    if (event && this.append && this.durable > 0 && this.durable === this.log.length - 1) {
      this.append(frame(encode(eventValue(event))));
      this.durable = this.log.length;
      this.count?.(this.log.length);
      return;
    }
    this.store?.(this.diskLog());
    this.durable = this.log.length;
  }

  private migrateValue(value: Value, schema: Record<string, number> | undefined): Value {
    if (value.t === "list") return { t: "list", xs: value.xs.map((item) => this.migrateValue(item, schema)) };
    if (value.t === "personal") return { ...value, v: this.migrateValue(value.v, schema) };
    if (value.t !== "rec" || !value.type) return value;
    const type = value.type;
    let current = value;
    let version = value.ver ?? schema?.[type] ?? this.prog.version.get(type) ?? 1;
    while (version < (this.prog.version.get(type) ?? 1)) {
      const step = this.prog.migrates.find((item) => item.record === type && item.from === version && item.to === version + 1);
      if (!step) break;
      const env = new Map<string, Value>();
      for (const [key, fieldValue] of current.f) env.set(key, reveal(fieldValue) ?? NONE);
      const next = evalExpr(step.body, env, { recordVersion: () => step.to });
      current = next.t === "rec" ? { ...next, type, ver: step.to } : current;
      version = step.to;
    }
    return current;
  }

  folded(until: bigint | null): Map<string, Value> {
    if (this.compacted && until !== null && until < this.compacted.time) {
      throw new Error("instant is outside the compaction window");
    }
    const state = new Map<string, Value>();
    const fromSnapshot = this.compacted && (until === null || until >= this.compacted.time);
    if (fromSnapshot && this.compacted) for (const [name, value] of this.compacted.state) state.set(name, value);
    else for (const shared of this.prog.shared.values()) state.set(shared.name, evalExpr(shared.init, new Map()));
    for (const event of this.log) {
      if (until !== null && event.time > until) break;
      if (this.compacted && event.seq <= this.compacted.seq) continue;
      if (event.writes.t !== "rec") continue;
      for (const [name, value] of event.writes.f) state.set(name, this.migrateValue(committedValue(value), event.schema));
    }
    return state;
  }

  patchesSince(seq: bigint): Record<string, Value> {
    const changed: Record<string, Value> = {};
    for (const event of this.log) {
      if (event.seq <= seq || event.writes.t !== "rec") continue;
      for (const [name, value] of event.writes.f) changed[name] = this.migrateValue(committedValue(value), event.schema);
    }
    return changed;
  }

  read(name: string): Value | undefined {
    return this.visibleShared().get(name);
  }

  explain(name: string, viewName?: string): string[] {
    if (viewName) {
      const view = this.prog.views.get(viewName);
      if (!view) throw new Error(`unknown view ${viewName}`);
      if (!view.fields.includes(name)) throw new Error(`${name} is not in ${viewName}`);
    }
    return this.log.filter((event) => touches(event, name)).map((event) => event.name);
  }
}

function committedValue(value: Value): Value {
  if (value.t !== "rec") return value;
  const before = value.f.find((pair) => pair[0] === "before");
  const after = value.f.find((pair) => pair[0] === "after");
  if (before && after && value.f.length === 2) return after[1];
  return value;
}

function operatorId(): Value {
  const bytes = new Uint8Array(16);
  bytes[0] = 1;
  return { t: "id", b: bytes };
}

class Halt extends Error {
  constructor(readonly failure: string) {
    super(failure);
  }
}

class Reject extends Error {
  constructor(readonly text: string) {
    super(text);
  }
}

function flowCalls(ui: Ui[]): Map<string, SExpr[]> {
  const calls = new Map<string, SExpr[]>();
  const walk = (nodes: Ui[]) => {
    for (const node of nodes) {
      if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") walk(node.children);
      if (node.k === "if") {
        walk(node.then);
        walk(node.else);
      }
      if (node.k === "for" && node.flow) {
        calls.set(node.flow, node.args);
        walk(node.children);
      }
    }
  };
  walk(ui);
  return calls;
}

function project(prog: Program, viewName: string | null, row: Value): Value {
  if (!viewName || row.t !== "rec") return row;
  const view = prog.views.get(viewName);
  if (!view) return row;
  const allowed = new Set(view.fields);
  return rec(Object.fromEntries(row.f.filter(([key]) => allowed.has(key)).map(([key, value]) => [key, reveal(value) ?? NONE])));
}

function compareValues(a: Value | undefined, b: Value | undefined): number {
  a = reveal(a);
  b = reveal(b);
  if (!a && !b) return 0;
  if (!a) return -1;
  if (!b) return 1;
  if (a.t === "int" && b.t === "int") return a.n < b.n ? -1 : a.n > b.n ? 1 : 0;
  if (a.t === "money" && b.t === "money" && a.cur === b.cur) return a.cents < b.cents ? -1 : a.cents > b.cents ? 1 : 0;
  return show(a).localeCompare(show(b));
}

const LOG_MAGIC = new Uint8Array([0x53, 0x4b, 0x4c, 0x33]);
const LOG_MAGIC_V2 = new Uint8Array([0x53, 0x4b, 0x4c, 0x32]);
const CRC = (() => {
  const table = new Uint32Array(256);
  for (let n = 0; n < 256; n++) {
    let c = n;
    for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
    table[n] = c;
  }
  return table;
})();

function crc32(bytes: Uint8Array): number {
  let c = 0xffffffff;
  for (let i = 0; i < bytes.length; i++) c = CRC[(c ^ bytes[i]!) & 0xff]! ^ (c >>> 8);
  return (c ^ 0xffffffff) >>> 0;
}

function sameMagic(bytes: Uint8Array, magic: Uint8Array): boolean {
  return bytes.length >= 4 && magic.every((byte, i) => bytes[i] === byte);
}

function hasMagic(bytes: Uint8Array): boolean {
  return sameMagic(bytes, LOG_MAGIC) || sameMagic(bytes, LOG_MAGIC_V2);
}

function u32bytes(n: number): Uint8Array {
  const out = new Uint8Array(4);
  new DataView(out.buffer).setUint32(0, n, true);
  return out;
}

function frame(payload: Uint8Array): Uint8Array {
  const out = new Uint8Array(8 + payload.length);
  const view = new DataView(out.buffer);
  view.setUint32(0, payload.length, true);
  out.set(payload, 4);
  view.setUint32(4 + payload.length, crc32(out.subarray(0, 4 + payload.length)), true);
  return out;
}

function u32at(buf: Uint8Array, offset: number): number {
  return new DataView(buf.buffer, buf.byteOffset + offset, 4).getUint32(0, true);
}

function logValue(value: Value): boolean {
  if (value.t !== "rec") return false;
  const kind = field(value, "k");
  if (kind?.t === "text" && kind.s === "skelpy-log") return true;
  return field(value, "seq")?.t === "int" && field(value, "name")?.t === "text";
}

function readFrame(buf: Uint8Array, at: number): { ok: true; value: Value; next: number } | { ok: false } | null {
  if (buf.length - at < 8) return null;
  const length = u32at(buf, at);
  if (buf.length - at < 8 + length) return null;
  const crc = u32at(buf, at + 4 + length);
  if (crc32(buf.subarray(at, at + 4 + length)) !== crc) return { ok: false };
  try {
    const value = decode(buf.subarray(at + 4, at + 4 + length));
    if (!logValue(value)) return { ok: false };
    return { ok: true, value, next: at + 8 + length };
  } catch {
    return { ok: false };
  }
}

function laterFrame(buf: Uint8Array, from: number): boolean {
  for (let j = from; j + 8 <= buf.length; j++) {
    const found = readFrame(buf, j);
    if (found?.ok) return true;
  }
  return false;
}

function isHeader(value: Value): boolean {
  const kind = field(value, "k");
  return kind?.t === "text" && kind.s === "skelpy-log";
}

function countTail(buf: Uint8Array, from: number): number {
  let records = 0;
  let at = from;
  while (at < buf.length) {
    records++;
    if (buf.length - at < 8) break;
    const length = u32at(buf, at);
    const next = at + 8 + length;
    if (length > buf.length || next > buf.length || next <= at) break;
    at = next;
  }
  return records;
}

function lostEvents(buf: Uint8Array, values: Value[], end: number, committed: number | null): number {
  const loaded = values.filter((value) => !isHeader(value)).length;
  const tail = end < buf.length ? countTail(buf, end) : 0;
  const missing = committed === null ? 0 : Math.max(0, committed - loaded);
  return Math.max(missing, tail);
}

function scanFrames(buf: Uint8Array): { values: Value[]; end: number; lost: number } {
  const version3 = sameMagic(buf, LOG_MAGIC);
  if (version3 && buf.length < 8) return { values: [], end: 0, lost: buf.length > 0 ? 1 : 0 };
  const committed = version3 ? u32at(buf, 4) : null;
  const values: Value[] = [];
  let at = version3 ? 8 : 4;
  while (at < buf.length) {
    const found = readFrame(buf, at);
    if (found?.ok) {
      if (found.next <= at) throw new Error(`unreadable log record at byte ${at}`);
      values.push(found.value);
      at = found.next;
      continue;
    }
    if (laterFrame(buf, at + 1)) throw new Error(`unreadable log record at byte ${at}`);
    return { values, end: at, lost: lostEvents(buf, values, at, committed) };
  }
  return { values, end: at, lost: lostEvents(buf, values, at, committed) };
}

function legacyFrames(buf: Uint8Array): { values: Value[]; end: number; lost: number } {
  const decoded = decodeFrames(buf);
  return { values: decoded.values, end: decoded.end, lost: decoded.end < buf.length ? 1 : 0 };
}

function eventValue(event: Event): Value {
  const schema: Record<string, Value> = {};
  for (const [name, version] of Object.entries(event.schema)) schema[name] = vint(version);
  return rec({
    seq: vint(event.seq),
    time: vint(event.time),
    caller: event.caller,
    name: vtext(event.name),
    args: event.args,
    result: event.result,
    reads: event.reads,
    writes: event.writes,
    schema: rec(schema),
    schedule: event.schedule?.t === "list" ? event.schedule : { t: "list", xs: [] },
    gate: vtext(event.gateKey ?? ""),
    declassify: event.declassify ?? NONE,
  });
}

function eventFrom(value: Value): Event {
  const schema: Record<string, number> = {};
  const raw = field(value, "schema");
  if (raw?.t === "rec") for (const [name, version] of raw.f) if (version.t === "int") schema[name] = Number(version.n);
  return {
    seq: intOf(value, "seq"),
    time: intOf(value, "time"),
    caller: field(value, "caller") ?? NONE,
    name: textOf(value, "name"),
    args: field(value, "args") ?? { t: "list", xs: [] },
    result: field(value, "result") ?? NONE,
    reads: field(value, "reads") ?? { t: "list", xs: [] },
    writes: field(value, "writes") ?? rec({}),
    schema,
    schedule: field(value, "schedule") ?? { t: "list", xs: [] },
    gateKey: textOf(value, "gate"),
    declassify: field(value, "declassify") ?? NONE,
  };
}

function readHeader(root: Value): SchemaHeader {
  const list = field(root, "header");
  const records = list?.t === "list"
    ? list.xs.map((item) => ({ name: textOf(item, "name"), version: Number(intOf(item, "version")), hash: textOf(item, "hash") }))
    : [];
  return { records };
}

function snapshotValue(snapshot: LogSnapshot | null): Value {
  if (!snapshot) return NONE;
  const state: Record<string, Value> = {};
  for (const [name, value] of snapshot.state) state[name] = value;
  return rec({
    time: vint(snapshot.time),
    seq: vint(snapshot.seq),
    state: rec(state),
    pending: {
      t: "list",
      xs: snapshot.pending.map((job) => rec({ name: vtext(job.name), args: { t: "list", xs: job.args }, at: vint(job.at) })),
    },
    gates: { t: "list", xs: snapshot.gateKeys.map((key) => vtext(key)) },
    crossings: { t: "list", xs: snapshot.crossings.map(crossingValue) },
  });
}

function snapshotFrom(value: Value | undefined): LogSnapshot | null {
  if (!value || value.t !== "rec") return null;
  const time = field(value, "time");
  const seq = field(value, "seq");
  const state = new Map<string, Value>();
  const raw = field(value, "state");
  if (raw?.t === "rec") for (const [name, item] of raw.f) state.set(name, item);
  const pending = field(value, "pending");
  const gates = field(value, "gates");
  return {
    time: time?.t === "int" ? time.n : 0n,
    seq: seq?.t === "int" ? seq.n : 0n,
    state,
    pending: pending?.t === "list"
      ? pending.xs.map((job) => ({
          name: textOf(job, "name"),
          args: field(job, "args")?.t === "list" ? field(job, "args")!.xs : [],
          at: intOf(job, "at"),
        }))
      : [],
    gateKeys: gates?.t === "list" ? gates.xs.flatMap((item) => (item.t === "text" ? [item.s] : [])) : [],
    crossings: crossingList(field(value, "crossings")),
  };
}

function crossingValue(job: Crossing): Value {
  return rec({
    intent: vint(job.intent),
    ord: vint(BigInt(job.ord)),
    source: vtext(job.source),
    caller: vtext(job.callerKey),
    from: vtext(job.from),
    name: vtext(job.name),
    args: { t: "list", xs: job.args },
    key: vtext(job.key),
    undo: vtext(job.elseName),
    undoArgs: { t: "list", xs: job.elseArgs },
    at: vint(job.at),
  });
}

function crossingList(value: Value | undefined): Crossing[] {
  if (value?.t !== "list") return [];
  return value.xs.map((job) => ({
    intent: intOf(job, "intent"),
    ord: Number(intOf(job, "ord")),
    source: textOf(job, "source"),
    callerKey: textOf(job, "caller"),
    from: textOf(job, "from"),
    name: textOf(job, "name"),
    args: field(job, "args")?.t === "list" ? field(job, "args")!.xs : [],
    key: textOf(job, "key"),
    elseName: textOf(job, "undo"),
    elseArgs: field(job, "undoArgs")?.t === "list" ? field(job, "undoArgs")!.xs : [],
    at: intOf(job, "at"),
  }));
}

function foldCrossings(events: Event[], open: Crossing[], done: Set<string>): Crossing[] {
  let box = open.filter((job) => !done.has(job.key));
  for (const event of events) {
    if (event.gateKey.startsWith(CROSS)) {
      const key = carriedKey(event.gateKey);
      done.add(key);
      box = box.filter((job) => job.key !== key);
    }
    const ops = event.schedule?.t === "list" ? event.schedule.xs : [];
    let ord = 0;
    for (const op of ops) {
      const kind = textOf(op, "op");
      if (kind === "stop") {
        const name = textOf(op, "name");
        const args = field(op, "args")?.t === "list" ? field(op, "args")!.xs : [];
        box = box.filter((job) => job.name !== name || !sameArgs(job.args, args));
      }
      if (kind === "after" && textOf(op, "key")) {
        const key = textOf(op, "key");
        if (!done.has(key) && !box.some((job) => job.intent === event.seq && job.key === key)) box.push(crossingFrom(event, op, ord));
        ord++;
      }
    }
  }
  return box;
}

function crossingFrom(event: Event, op: Value, ord: number): Crossing {
  return {
    intent: event.seq,
    ord,
    source: event.name,
    callerKey: idKey(event.caller),
    from: textOf(op, "from"),
    name: textOf(op, "name"),
    args: field(op, "args")?.t === "list" ? field(op, "args")!.xs : [],
    key: textOf(op, "key"),
    elseName: textOf(op, "undo"),
    elseArgs: field(op, "undoArgs")?.t === "list" ? field(op, "undoArgs")!.xs : [],
    at: intOf(op, "at"),
  };
}

function crossingText(value: Value): string | null {
  if (value.t === "text") return `t:${value.s}`;
  if (value.t === "int") return `i:${value.n}`;
  if (value.t === "id") return `d:${idKey(value)}`;
  return null;
}

function touches(event: Event, name: string): boolean {
  if (event.writes.t !== "rec") return false;
  return event.writes.f.some(([key, value]) => key === name || hasField(value, name));
}

function hasField(value: Value, name: string): boolean {
  if (value.t === "rec") return value.f.some(([key, child]) => key === name || hasField(child, name));
  if (value.t === "list") return value.xs.some((item) => hasField(item, name));
  if (value.t === "personal" || value.t === "some") return hasField(value.v, name);
  return false;
}

function applySchedule(ops: Value[], pending: PendingJob[]) {
  let open = pending;
  for (const op of ops) {
    const kind = textOf(op, "op");
    const name = textOf(op, "name");
    const args = field(op, "args")?.t === "list" ? field(op, "args")!.xs : [];
    if (kind === "after" && !textOf(op, "key")) open = [...open, { name, args, at: intOf(op, "at") }];
    if (kind === "stop") open = open.filter((job) => job.name !== name || !sameArgs(job.args, args));
  }
  return open;
}

function replayPending(log: Event[], open: PendingJob[] = []): PendingJob[] {
  for (const event of log) {
    const ops = event.schedule?.t === "list" ? event.schedule.xs : [];
    open = applySchedule(ops, open);
    const fired = event.args?.t === "list" ? event.args.xs : [];
    open = open.filter((job) => !(job.name === event.name && sameArgs(job.args, fired) && job.at <= event.time));
  }
  return open;
}

function textOf(value: Value | undefined, name: string): string {
  const found = value ? field(value, name) : undefined;
  return found?.t === "text" ? found.s : "";
}

function intOf(value: Value | undefined, name: string): bigint {
  const found = value ? field(value, name) : undefined;
  return found?.t === "int" ? found.n : 0n;
}

function sameArgs(a: Value[], b: Value[]): boolean {
  return a.length === b.length && a.every((value, i) => equal(value, b[i]!));
}

function plain(v: Value): Value {
  return v.t === "personal" ? v.v : v;
}

function sameRow(item: Value, key: Value): boolean {
  return equal(item, key) || equal(reveal(field(item, "id")) ?? NONE, key);
}

function keepType(row: Value, next: Value): Value {
  if (row.t === "rec" && next.t === "rec") return { ...next, type: row.type, ver: row.ver };
  return next;
}

function showExpr(e: SExpr): string {
  if (e.k === "name") return e.n;
  if (e.k === "binop") return `${showExpr(e.a)} ${e.op} ${showExpr(e.b)}`;
  return e.k;
}

export function load(source: string): Program {
  return compile(source, parse(source));
}

function uiValue(ui: Ui[]): Value {
  return { t: "list", xs: ui.map(oneUi) };
}

function oneUi(node: Ui): Value {
  return faced(node, nodeBody(node));
}

function faced(node: Ui, fields: Record<string, Value>): Value {
  const look = node.look;
  if (!look) return rec(fields);
  const face: Record<string, Value> = {};
  if (look.ink) face.ink = vtext(look.ink);
  if (look.paper) face.paper = vtext(look.paper);
  if (look.pad !== undefined) face.pad = vint(look.pad);
  if (look.radius !== undefined) face.radius = vint(look.radius);
  if (look.size !== undefined) face.size = vint(look.size);
  if (look.cap !== undefined) face.cap = vint(look.cap);
  if (look.grow !== undefined) face.grow = vint(look.grow);
  if (look.face) face.face = vtext(look.face);
  if (!Object.keys(face).length) return rec(fields);
  return rec({ ...fields, look: rec(face) });
}

function nodeBody(node: Ui): Record<string, Value> {
  if (node.k === "column" || node.k === "row") {
    return { k: vtext(node.k), gap: vint(node.gap), children: uiValue(node.children) };
  }
  if (node.k === "scroll" || node.k === "table" || node.k === "cell" || node.k === "layer") {
    return { k: vtext(node.k), children: uiValue(node.children) };
  }
  if (node.k === "text") {
    return {
      k: vtext("text"),
      parts: {
        t: "list",
        xs: node.parts.map((p) =>
          p.k === "lit" ? rec({ k: vtext("lit"), s: vtext(p.s) }) : rec({ k: vtext("expr"), e: exprValue(p.e) }),
        ),
      },
    };
  }
  if (node.k === "button") return { k: vtext("button"), label: vtext(node.label), action: actionValue(node.action) };
  if (node.k === "if") {
    return { k: vtext("if"), cond: exprValue(node.cond), then: uiValue(node.then), else: uiValue(node.else) };
  }
  if (node.k === "for") {
    return {
      k: vtext("for"),
      item: vtext(node.item),
      flow: vtext(node.flow),
      args: { t: "list", xs: node.args.map(exprValue) },
      key: node.key ? exprValue(node.key) : NONE,
      source: node.source ? exprValue(node.source) : NONE,
      children: uiValue(node.children),
    };
  }
  if (node.k !== "input") return { k: vtext(node.k) };
  const callOf = (call: { name: string; args: SExpr[] } | null) =>
    call ? rec({ k: vtext("call"), name: vtext(call.name), args: { t: "list", xs: call.args.map(exprValue) } }) : NONE;
  return {
    k: vtext("input"),
    name: vtext(node.name),
    live: vint(node.liveMs),
    check: vtext(node.check ?? ""),
    hint: vtext(node.hint ?? ""),
    call: callOf(node.call),
    else: callOf(node.else),
  };
}

function actionValue(a: { k: string; name?: string; args?: SExpr[]; expr?: SExpr }): Value {
  if (a.k === "back") return rec({ k: vtext("back") });
  if (a.k === "assign" && a.name && a.expr) return rec({ k: vtext("assign"), name: vtext(a.name), expr: exprValue(a.expr) });
  return rec({
    k: vtext(a.k),
    name: vtext(a.name ?? ""),
    args: { t: "list", xs: (a.args ?? []).map(exprValue) },
  });
}

export function exprValue(e: SExpr): Value {
  switch (e.k) {
    case "int":
      return rec({ k: vtext("int"), n: vint(e.n) });
    case "text":
      return rec({ k: vtext("text"), s: vtext(e.s) });
    case "bool":
      return rec({ k: vtext("bool"), v: { t: "bool", v: e.v } });
    case "money":
      return rec({ k: vtext("money"), cents: vint(e.cents), cur: vtext(e.cur) });
    case "name":
      return rec({ k: vtext("name"), n: vtext(e.n) });
    case "pending":
      return rec({ k: vtext("pending"), name: vtext(e.name) });
    case "forgotten":
      return rec({ k: vtext("forgotten"), subject: exprValue(e.subject) });
    case "list":
      return rec({ k: vtext("list"), xs: { t: "list", xs: e.xs.map(exprValue) } });
    case "unop":
      return rec({ k: vtext("unop"), op: vtext(e.op), a: exprValue(e.a) });
    case "binop":
      return rec({ k: vtext("binop"), op: vtext(e.op), a: exprValue(e.a), b: exprValue(e.b) });
    case "preview":
      return rec({ k: vtext("preview"), name: vtext(e.name), args: { t: "list", xs: e.args.map(exprValue) } });
    case "field":
      return rec({ k: vtext("field"), a: exprValue(e.a), name: vtext(e.name) });
    case "index":
      return rec({ k: vtext("index"), a: exprValue(e.a), i: exprValue(e.i) });
    case "none":
      return rec({ k: vtext("none") });
    case "some":
      return rec({ k: vtext("some"), value: exprValue(e.value) });
    case "is":
      return rec({
        k: vtext("is"),
        a: exprValue(e.a),
        pat: vtext(e.pattern.k),
        name: vtext(e.pattern.k === "none" ? "" : e.pattern.name),
      });
    case "fold":
      return rec({
        k: vtext("fold"),
        list: exprValue(e.list),
        init: exprValue(e.init),
        acc: vtext(e.acc),
        item: vtext(e.item),
        body: exprValue(e.body),
      });
    case "map":
      return rec({
        k: vtext("map"),
        list: exprValue(e.list),
        item: vtext(e.item),
        body: exprValue(e.body),
      });
    case "call":
      return rec({ k: vtext("call"), name: vtext(e.name), args: { t: "list", xs: e.args.map(exprValue) } });
    default:
      return rec({ k: vtext(e.k) });
  }
}

function emptySlot(): Slot {
  return { exclusive: 0, intents: 0, since: 0n, pin: 0, wall: 0 };
}

function layerLocal(ui: Ui[]): string | null {
  const walk = (nodes: Ui[], flag: string | null): string | null => {
    for (const node of nodes) {
      if (node.k === "if") {
        const next = node.cond.k === "name" ? node.cond.n : flag;
        const then = walk(node.then, next);
        if (then) return then;
        const other = walk(node.else, flag);
        if (other) return other;
        continue;
      }
      if (node.k === "layer") return flag;
      if (node.k === "column" || node.k === "row" || node.k === "scroll" || node.k === "table" || node.k === "cell") {
        const found = walk(node.children, flag);
        if (found) return found;
      }
    }
    return null;
  };
  return walk(ui, null);
}

function decodeGate(params: { type: { name: string } }[], body: string): Value[] | null {
  const param = params[0];
  if (!param) return body.length === 0 ? [] : null;
  if (params.length !== 1) return null;
  if (param.type.name === "Text") return [vtext(body)];
  if (param.type.name === "Int") {
    if (!/^-?\d+$/.test(body)) return null;
    return [vint(BigInt(body))];
  }
  if (param.type.name === "Id") {
    if (!/^[0-9a-fA-F]{32}$/.test(body)) return null;
    const bytes = new Uint8Array(16);
    for (let i = 0; i < 16; i++) bytes[i] = Number.parseInt(body.slice(i * 2, i * 2 + 2), 16);
    return [{ t: "id", b: bytes }];
  }
  return null;
}

function finger(value: Value | undefined): string | null {
  if (!value) return "missing";
  switch (value.t) {
    case "int":
      return `i:${value.n}`;
    case "text":
      return `t:${value.s}`;
    case "bool":
      return value.v ? "b:1" : "b:0";
    case "none":
      return "none";
    case "tag":
      return `tag:${value.name}`;
    case "money":
      return `m:${value.cents}:${value.cur}`;
    case "id":
      return `id:${[...value.b].join(".")}`;
    default:
      return null;
  }
}

function freeNames(expr: SExpr, bound = new Set<string>()): string[] {
  switch (expr.k) {
    case "name":
      return bound.has(expr.n) ? [] : [expr.n];
    case "unop":
      return freeNames(expr.a, bound);
    case "binop":
      return [...freeNames(expr.a, bound), ...freeNames(expr.b, bound)];
    case "call":
    case "preview":
      return expr.args.flatMap((arg) => freeNames(arg, bound));
    case "field":
    case "currency":
    case "declassify":
      return freeNames("expr" in expr ? expr.expr : expr.a, bound);
    case "index":
      return [...freeNames(expr.a, bound), ...freeNames(expr.i, bound)];
    case "method":
      return [expr.recv, ...expr.args].flatMap((arg) => freeNames(arg, bound));
    case "list":
      return expr.xs.flatMap((arg) => freeNames(arg, bound));
    case "some":
      return freeNames(expr.value, bound);
    case "is":
      return freeNames(expr.a, bound);
    case "fold": {
      const inner = new Set(bound);
      inner.add(expr.acc);
      inner.add(expr.item);
      return [...freeNames(expr.list, bound), ...freeNames(expr.init, bound), ...freeNames(expr.body, inner)];
    }
    case "map": {
      const inner = new Set(bound);
      inner.add(expr.item);
      return [...freeNames(expr.list, bound), ...freeNames(expr.body, inner)];
    }
    case "if":
      return [expr.cond, expr.then, expr.else].flatMap((arg) => freeNames(arg, bound));
    case "record":
      return expr.fields.flatMap((item) => freeNames(item.value, bound));
    default:
      return [];
  }
}

export function runSource(source: string): string[] {
  return new World(load(source)).runTests();
}
