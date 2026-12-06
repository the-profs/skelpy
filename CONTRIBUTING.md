# Contributing

Skelpy is early. A useful change is small, has a test, and leaves `examples/stock.sky` working in two windows.

## Setup

[Bun](https://bun.sh) 1.4.5 or newer.

```sh
bun test
bun install && bun run types
bun bench/commit.ts
bun bench/personal.ts
bun src/serve/cli.ts dev examples/stock.sky
bun src/serve/cli.ts test examples/stock.sky
```

`bun test` is the interpreter suite. `bun run types` checks the types of the source and the tests; it is the only step that installs anything, the types of Bun and the compiler, and CI runs it. `skelpy test` runs the `test` blocks inside a program. `bench/commit.ts` fails when a commit gets slower as the log grows. `bench/personal.ts` fails when a commit, a drop, or a forget with `personal` fields gets slower as the state grows. `bench/fanout.ts` fails when a row update reaches 300 windows more slowly as the collection grows. `bench/mine.ts` fails when a commit reaches 300 windows that each show their own rows, as `where id == caller` does, more slowly as the collection grows. `bench/disk.ts` attaches a log on a real file and fails when commits that share an `fsync` are slower than commits that wait alone, or when the log does not give back every commit. `bench/open.ts` writes logs of 8000 and 32000 events on a real file and fails when an event costs more to open in the long one than twice what it costs in the short one, or when a log does not give back what was written. CI runs all six on Linux, and `bun scripts/release.ts --host` builds the command and the stock server for this system and starts them, as the release does. `bun run verify` runs, on Linux, macOS, or Windows, the suite, the program tests, the benchmarks, the release build and, when Playwright is installed, the five browser checks: `scripts/browser.ts`, `scripts/field.ts`, `scripts/tls.ts` (which needs `openssl`), `projects/booking/browser.ts`, and `scripts/keys.ts`, which moves a list and a dialog by the keyboard.

## Changes

- Write in English: source, tests, docs, and commit messages.
- A behavior change needs a test that fails without it.
- Do not add a special case that only one program needs. If a feature is real, any `.sky` file can name it, and a test proves it with generic data.
- Keywords stay the closed list in [docs/reference.md](docs/reference.md). A package adds names.
- Keep pull requests focused. One behavior, one review.
- A change that a user can see gets a line under `Unreleased` in [CHANGELOG.md](CHANGELOG.md). The version in `package.json` changes when that section becomes a release, not before.

## Commits

[Conventional Commits](https://www.conventionalcommits.org/): `feat`, `fix`, `docs`, `test`, `refactor`, `chore`.

The subject says why.

## Reporting a bug

Include the `.sky` program, the command you ran, and what you expected. A failing `test` block is the best report. Use the bug template.

A release follows [docs/releasing.md](docs/releasing.md): the maintainer decides, and nothing is published without that yes.
