# Contributing

Skelpy is early. A useful change is small, has a test, and leaves `examples/stock/stock.sky` working in two windows.

## Setup

[Bun](https://bun.sh) 1.4.5 or newer.

```sh
bun test
bun install && bun run types
bun run bench
bun src/serve/cli.ts dev examples/stock/stock.sky
bun src/serve/cli.ts test examples && bun src/serve/cli.ts test projects && bun src/serve/cli.ts test measure
```

`bun test` is the suite of the language. It also checks that the documents name what is there: each link and each path they name, each command and flag of `skelpy` in the reference, each project in its list, each bench and each check in a browser in CI, and each design's status against the roadmap. `bun run types` checks the types of the source, the tests, the scripts, and the harvest of the conformance suite; `bun install` before it is the only step that installs anything, what `bun.lock` holds: the types of Bun, the compiler, and Playwright's package, whose types the scripts need and whose browsers `bunx playwright install` adds for the checks in a browser. CI runs it. `skelpy test` with no file runs the `test` blocks of every program under the folder it runs in; CI runs those of `examples/`, `projects/`, and `measure/`, the folders of programs, since `conformance/cases` holds programs that are wrong on purpose.

Skelpy is being rebuilt in Rust, beside the TypeScript build, in the order of the [foundation roadmap](docs/foundation-roadmap.md); until its switch the command that is released is the TypeScript one. The Rust workspace is in `crates/`, built by the Rust that `rust-toolchain.toml` names, which `rustup` installs by itself:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
```

The grammar is written once, in [its specification](docs/spec/grammar.md); a change of the language's syntax is a change of it too. `bun scripts/grammar.ts` writes the grammars published from it, GBNF and Lark, and the tests fail while they are not current, while a file of the cases that the parser reads is one the grammar does not take, or while a text the grammar writes at random is one the parser refuses but by a rule the specification lists.

What the parser reads in the programs of the cases is recorded in `conformance/spec/syntax.jsonl`, which the parser of the Rust build is held to: a change of the parser or of the cases writes it again with `bun scripts/syntax.ts`, and `bun test` fails while it is not current. The names of the time zones a program may write are listed in `crates/skelpy-core/data/zones.txt`, which the Rust build reads: `bun scripts/zones.ts` writes them from what the calendar of the TypeScript build accepts, and `test/zones.test.ts` fails when the two part. What the runtime does with the programs of the cases, what each call answers and what each window is sent, is recorded in `conformance/spec/world.jsonl`, which the world of the Rust build is held to: a change of the runtime, of what a window is sent, or of the cases writes it again with `bun scripts/world.ts`. What `skelpy test --simulate --nodes` does with the tests of the cases, on two and on three nodes with the first seeds, is recorded in `conformance/spec/cluster.jsonl`, written again with `bun scripts/cluster.ts`. The same script as the zones as the zones writes `crates/skelpy-core/data/offsets.txt`, when the clocks of each zone change from 1970 to 2100, which the calendar of both builds reads, so a job at a time of day runs at the same instant on every system; the test holds it to the system's calendar.

The [conformance suite](conformance/README.md) holds the behaviour of `skelpy` from outside its code, so the Rust build is measured against what the TypeScript build does: `cargo run -p skelpy-conformance -- conformance/cases -- bun src/serve/cli.ts`.

CI runs the first three, and the conformance suite against the TypeScript build, on Linux, Windows, and macOS, and `cargo deny check` on Linux: each crate the workspace uses must have a licence `deny.toml` allows, come from crates.io, and have no known vulnerability.

`bun run bench` runs each file of `bench/`, and CI runs each on Linux: each fails when something it measures gets slower as what it measures grows, and says what it measured in its first lines. `bun scripts/release.ts --host` builds the command and the stock server for this system and starts them, as the release does. `bun run verify` runs, on Linux, macOS, or Windows, the suite, the program tests, the benchmarks, the release build and, when Playwright is installed, each check in a real browser: each script of `scripts/` that opens one, `scripts/tls.ts` among them, which needs `openssl`, and the `browser.ts` of each project.

## Changes

- Write in English: source, tests, docs, and commit messages.
- A behavior change needs a test that fails without it.
- Do not add a special case that only one program needs. If a feature is real, any `.sky` file can name it, and a test proves it with generic data.
- Keywords stay the closed list in [docs/reference.md](docs/reference.md). A package adds names.
- Keep pull requests focused. One behavior, one review.
- A change that a user can see gets a line under `Unreleased` in [CHANGELOG.md](CHANGELOG.md). The version in `package.json` changes when that section becomes a release, not before.
- A change writes again, in the same commit, every document it makes wrong: the [reference](docs/reference.md), the [guide](docs/guide.md), the [mistakes](docs/errors.md), the [limits](docs/limits.md) and the [open problems](docs/issues.md), the [roadmap](docs/roadmap.md), the designs in `docs/design/`, and the READMEs of the repository and of each project. A limit that is lifted is deleted from the limits, and one that is found is written there.

## Commits

The subject says what the change does, in a plain sentence, as the log of `main` reads: "Keep organisations apart (roadmap 5.1)". The body says why, and what it found on the way.

## Reporting a bug

Include the `.sky` program, the command you ran, and what you expected. A failing `test` block is the best report. Use the bug template.

A release follows [docs/releasing.md](docs/releasing.md): the maintainer decides, and nothing is published without that yes.
