# Skelpy

One program for the screen and the server.

Skelpy is a language for applications where several people look at the same data and the screen has to stay current. The device draws and reacts. The server keeps the real values. The language knows what lives on each side, what is allowed to cross, and what it costs to show on a slow phone.

A Skelpy file is a program. Saving it, testing it, and running it are commands of the language. The same source runs in a phone browser, in a desktop browser, and, for the server half, as a process on Windows, Linux, and macOS.

![Two windows. Buy on the left, and the right shows the same stock.](docs/two-windows.gif)

```sky
shared stock = 5

effect buy() {
  allow anyone
  stock <- stock - 1
}

screen Page {
  text "{stock} left"
  button "buy" -> buy()
}
```

Open that file twice. Buy in one window. The other window shows the new stock. You did not write a request, a cache, or a socket message.

## Status

The latest release is [0.3.0](https://github.com/the-profs/skelpy/releases/tag/v0.3.0). `package.json` carries that number until the next tag. This repository may be ahead of 0.3.0. The [changelog](CHANGELOG.md) lists what is already released and what is only on `main`.

Skelpy is a poor fit for a brochure site, a batch job with no interface, or an app that is almost entirely local animation and has no shared truth.

## Install

Download `skelpy` for your system from the [latest release](https://github.com/the-profs/skelpy/releases/latest). That file is the command. It runs a `.sky` program without a separate install of this repository.

```sh
skelpy dev examples/stock.sky
```

To work on the language itself, use [Bun](https://bun.sh) 1.4.5 or newer:

```sh
git clone https://github.com/the-profs/skelpy.git
cd skelpy
bun test
bun src/serve/cli.ts dev examples/stock.sky
```

Then open [http://localhost:4173](http://localhost:4173) in two windows.

`bun src/serve/cli.ts` is the `skelpy` command. The useful ones:

| Command | What it does |
| --- | --- |
| `skelpy dev <file.sky>` | Run the program and serve the screens to this machine; `--host 0.0.0.0` opens it to the network |
| `skelpy check <file.sky> [--db] [--fix]` | Compile the program and say every mistake; `--db` also asks each database about each statement, `--fix` makes the edits the compiler is sure of |
| `skelpy explain <kind>` | The page of a kind of mistake: what it means, and the program mended |
| `skelpy map <file.sky>` | The rules of the program in plain words; `--diff old.sky` says what changed |
| `skelpy mcp` | Serve the language to an AI agent over MCP: its documentation, and check, test, and map |
| `skelpy agents [folder]` | Write what an AI agent opened in the folder needs: `.mcp.json`, a section of `AGENTS.md`, and an Agent Skill |
| `skelpy test [file.sky \| folder]` | Run the `test` blocks of a program, or of every program under a folder |
| `skelpy build <file.sky> [--host] [--runtime <folder>]` | Write a standalone server for that program under `dist/`: the `skelpy` command of each system with the program after it. It keeps its log beside itself |

`dev` accepts `--port <port>`, `--slow` (a tight link, so you can see what a phone would wait for), and `--at <instant>` (the shared state as it was at that instant). `skelpy --help` lists every command, and the [reference](docs/reference.md#commands) says each one.

[0.3.0](https://github.com/the-profs/skelpy/releases/tag/v0.3.0) is the `skelpy` command and the stock server, each for Windows, Linux, and macOS, as [0.2.0](https://github.com/the-profs/skelpy/releases/tag/v0.2.0) was. [0.1.1](https://github.com/the-profs/skelpy/releases/tag/v0.1.1) was the command alone. [0.1.0](https://github.com/the-profs/skelpy/releases/tag/v0.1.0) published the stock example as a server. Those `stock-*` files are the example, not the command. A version tag `v*.*.*` builds the next release, and only when it is the version in `package.json` and [CHANGELOG.md](CHANGELOG.md) has its section. [Releasing](docs/releasing.md) says who decides and the steps. The changes go in the changelog first, under Unreleased.

## A slightly larger program

`examples/stock.sky` is the program above, with a local panel, a presence flag, a pure preview, and tests. `examples/register.sky` is a list of records, a view that hides a field, and a second screen. [`projects/`](projects) holds programs that someone could run, such as a booking system for a restaurant.

```sky
record Order {
  id: Id
  customer: Text
  total: Money[eur]
  internal_cost: Money[eur]
}

view Register(Order) {
  allow anyone
  id
  total
}

shared orders = []

flow rows(orders) as Register limit 8 sort total

screen Page sees Register {
  for item in rows key item.id {
    text "{item.total}"
  }
}
```

`internal_cost` is on the server. The screen cannot name it, because `Register` does not list it. `120 eur` is 1.20 EUR: money is an integer number of cents, and a float literal is not money.

## What you stop writing

- A hand-written request between the interface and the server
- A second project for the client
- Loading states and caches kept in sync by hand
- Presence (a cursor, "someone is typing") stored next to the real data
- A live channel that resends a whole list to a phone

Read the [guide](docs/guide.md) for the model, and the [reference](docs/reference.md) for the commands and the forms. The [roadmap](docs/roadmap.md) says what the releases hold, and what many domains still leave open. The [design limits](docs/design-limits.md) are the rules the language keeps on purpose. The [known limits](docs/limits.md) are what is not built yet. The [open problems](docs/issues.md) are the known mistakes. The [changelog](CHANGELOG.md) is the list of versions. The [research](docs/research.md) asks what would make Skelpy worth choosing, and the [designs](docs/design/) are the work that is decided and not yet built.

## Development

```sh
bun test
bun src/serve/cli.ts test examples/stock.sky
```

`bun test` is the language suite. `skelpy test` runs the `test` blocks inside a `.sky` file. Both should pass before a change is proposed. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
