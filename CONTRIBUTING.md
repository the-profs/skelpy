# Contributing

Skelpy is early. A useful change is small, has a test, and leaves `examples/stock/stock.sky` working in two windows.

## Setup

[Rust](https://rustup.rs): `rust-toolchain.toml` names the Rust that builds Skelpy, with the target of WebAssembly the browser's window is built for, and `rustup` installs it by itself. The tools of the repository that run in a browser, and the measure, run on [Node](https://nodejs.org) 22.18 or newer, which runs TypeScript as it is written.

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy --target wasm32-unknown-unknown -p skelpy-web -p skelpy-engine -- -D warnings
cargo test --workspace
cargo deny check
cargo build --release -p skelpy
target/release/skelpy dev examples/stock/stock.sky
target/release/skelpy test examples && target/release/skelpy test projects && target/release/skelpy test measure
```

`cargo test --workspace` is the suite of the language. It also checks that the documents name what is there (`crates/skelpy/tests/alignment.rs`): each link and each path they name, each command and flag of `skelpy` in the reference, each project in its list, each folder of programs, each bench and the checks in a browser in CI, each design's status against the roadmap, and the changelog against the version; and that every program of the documents compiles and passes its tests (`crates/skelpy/tests/documents.rs`). `skelpy test` with no file runs the `test` blocks of every program under the folder it runs in; CI runs those of `examples/`, `projects/`, and `measure/`, the folders of programs, since `conformance/cases` holds programs that are wrong on purpose. CI runs all of it on Linux and Windows, and the release on macOS ([releasing](docs/releasing.md)); `cargo deny check` runs in CI, on Linux: each crate the workspace uses must have a licence `deny.toml` allows, come from crates.io, and have no known vulnerability.

The grammar is written once, in [its specification](docs/spec/grammar.md); a change of the language's syntax is a change of it too. `cargo run -p skelpy-grammar` writes the grammars published from it, GBNF and Lark (`conformance/grammar/`), and its tests fail while they are not current, while a file of the cases that the parser reads is one the grammar does not take, or while a text the grammar writes at random is one the parser refuses but by a rule the specification lists.

What the parser reads in the programs of the cases, what the evaluator gives of their pures, what a log holds of their records, what the runtime does with them, what each call answers and what each window is sent, what `skelpy test --simulate --nodes` does with their tests, and what each log of the cases reads as are recorded in `conformance/spec/` ([what each holds](conformance/README.md#the-specifications)): the tests make each record whole and fail while it is not current, and `SKELPY_WRITE=1 cargo test` writes them again after a change of the language or of the cases. The time zones a program may name are listed in `crates/skelpy-core/data/offsets.txt`, with when the clocks of each change from 1970 to 2100, which the calendar reads, so an hour of a day is the same instant on every system: `node scripts/zones.ts <folder>` writes them from a version of the time-zone database, compiled, as `pip download tzdata` gives it, and the version is the first line of the file; `node scripts/zones.ts --check`, which CI runs, holds the names, and the offsets of a few zones, to the calendar of Node.js. What each character is, a letter, a digit, a sign, which the patterns of a program read, is in `crates/skelpy-core/data/letters.txt`, written and checked the same way by `node scripts/letters.ts`.

The [conformance suite](conformance/README.md) holds the behaviour of `skelpy` from outside its code, so any build of it is measured the same way, as CI does on Linux and Windows and the release on every system: `cargo run --release -p skelpy-conformance -- conformance/cases -- target/release/skelpy`.

`cargo bench -p skelpy-runtime --bench world` and `cargo bench -p skelpy-web --bench window` measure what a call and the browser's window cost, and CI runs both on Linux: each fails when something it measures gets slower as what it measures grows, and says what it measured. `cargo test --release -p skelpy-core --test bytes` holds what reading a value as deep as one may be takes of the stack to 256 KiB, which only an optimised build says, and CI runs it on Linux. `cargo run --release -p skelpy-release -- run target/release/skelpy` runs the command as the release does on each system: its version, the tests of every program, the stock example served, and the stock server it builds served alone and keeping its log across a restart (`scripts/release/`).

The checks in a real browser, each script of `scripts/` that opens one, `scripts/tls.ts` among them, which needs `openssl`, and the `browser.ts` of each project, run against `target/release/skelpy`, or the command `SKELPY_BIN` names: `npm ci --prefix scripts` installs Playwright, the compiler, and the types of Node from `scripts/package-lock.json`, `scripts/node_modules/.bin/playwright install` adds the browsers, `node scripts/browsers.ts` runs every check, and `scripts/node_modules/.bin/tsc -p scripts` checks the types of the scripts, the checks of the projects, and the measure. A check that starts the server of a program is run twice: on `skelpy dev`, and on the server `skelpy build` makes of the program, whose page is the compiled one where every screen of the program is compiled ([with a Skelpy server](docs/design/compiled.md#with-a-skelpy-server)). One check alone runs on the second with `SKELPY_SERVES=built node scripts/<check>.ts`. CI runs them in Chromium, Firefox, and WebKit. `scripts/compiled.ts`, which holds the compiled code of Skelpy Front to the evaluator ([the compiled code](conformance/README.md#the-compiled-code)), needs `target/release/skelpy-compiled` as well, which `cargo build --release -p skelpy-compiled` builds, or the command `SKELPY_COMPILED` names.

## Changes

- Write in English: source, tests, docs, and commit messages.
- A behavior change needs a test that fails without it.
- Do not add a special case that only one program needs. If a feature is real, any `.sky` file can name it, and a test proves it with generic data.
- Keywords stay the closed list in [docs/reference.md](docs/reference.md). A package adds names.
- Keep pull requests focused. One behavior, one review.
- A change that a user can see gets a line under `Unreleased` in [CHANGELOG.md](CHANGELOG.md). The version of the workspace, in `Cargo.toml`, changes when that section becomes a release, not before.
- A change writes again, in the same commit, every document it makes wrong: the [reference](docs/reference.md), the [guide](docs/guide.md), the [mistakes](docs/errors.md), the [limits](docs/limits.md) and the [open problems](docs/issues.md), the [roadmap](docs/roadmap.md), the designs in `docs/design/`, and the READMEs of the repository and of each project. A limit that is lifted is deleted from the limits, and one that is found is written there.

## Commits

The subject says what the change does, in a plain sentence, as the log of `main` reads: "Keep organisations apart (roadmap 5.1)". The body says why, and what it found on the way.

## Reporting a bug

Include the `.sky` program, the command you ran, and what you expected. A failing `test` block is the best report. Use the bug template.

A release follows [docs/releasing.md](docs/releasing.md): the maintainer decides, and nothing is published without that yes.
