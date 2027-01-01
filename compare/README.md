# The comparison

The three programs of [`projects/`](../projects) written three more times, each for a stack people build such programs on today, and the tool that checks and loads all four through their windows; the log of Skelpy beside three stores that applications keep their data in; and the screens of Skelpy beside the same pages written for three frameworks. What each found, and how it was measured, is in [docs/compare.md](../docs/compare.md).

| Folder | What it is |
| --- | --- |
| `booking/`, `teams/`, `courses/` | The program of the same name in `projects/`, on three stacks: `node/` is Node.js with `ws` and `pg` on PostgreSQL, `phoenix/` is Elixir with Phoenix channels and Ecto on PostgreSQL, `axum/` is Rust with axum and SQLite. |
| `load/` | `skelpy-compare`, the tool: it opens windows on a server of any of the four stacks, runs the checks of a program against it, plays its load, and writes the tables. |
| `results/` | What the loads measured, a line of JSON for each run. |
| `store/` | `skelpy-stores`, the tool of [the stores side by side](../docs/compare.md#the-stores-side-by-side): the log of Skelpy, SQLite, PostgreSQL, and KurrentDB asked for the same commits, the same reads, and the same person erased, with what each measured in `results.jsonl`. It is a workspace of its own, as the `axum` ports are, so the clients of the other stores are no part of Skelpy's build. |
| `pages/` | [The screens side by side](../docs/compare.md#the-screens-side-by-side): the views of the three programs written as pages of React (`react/`), of Vue (`vue/`), and of Svelte (`svelte/`), with what the three share, the socket of a port (`live.js`) and the order of each list (`programs.js`); `front/`, the page of a port that holds the screens `skelpy build` compiled and nothing else of Skelpy, which is Skelpy Front alone ([screens compiled to JavaScript](../docs/design/compiled.md#the-screens)); `serve.mjs`, by which a port for Node.js serves one of them; `check.ts`, which does the same things in the pages of a program and reads that they show the same; `measure.ts`, which measures one page in Chromium; `table.ts`, which writes the tables; and what was measured, in `results.jsonl`. |
| `run.sh` | All of it from nothing: build, check, load, table. |

```sh
compare/run.sh all
compare/run.sh stores
compare/run.sh pages
compare/run.sh same
```

`same` is the first part of `pages`, with nothing measured: the sides of the screens built, and each held to the first after each thing the people of a program do.

It needs `cargo`, `node` with `npm`, `mix`, `python3`, `curl`, and `psql` with a PostgreSQL that it may make databases in, told as `psql` is told (`PGHOST`, `PGPORT`, `PGUSER`, `PGPASSWORD`); the screens need the Chromium of the Playwright that `scripts/` installs too. `compare/run.sh` alone says what else it takes. The versions the results were measured with are in docs/compare.md, and each port locks its own (`package-lock.json`, `mix.lock`, `Cargo.lock`).

## What a port is

A port is a server, and no page: a window is a WebSocket that is sent the page whole as JSON when it opens, and then what changed of what it shows. The tool plays the browser, so what is checked and measured is what a page would be sent, on every stack the same. A port for Node.js serves a page too when `PAGES` names the folder of one, a build of `pages/`: that is how the pages of the three frameworks are served, and no load uses it.

A port does what the program says and promises what the program promises: a call is answered once the database has it on disk, a window is told what changes without asking, and what windows do at once comes to what the program's rules allow. The checks say so, the same ones for the four. A port is written as someone who knows the stack would write it for these loads, with what the stack gives: prepared statements and a pool on PostgreSQL, one writer whose waiting calls share a commit on SQLite, processes and PubSub on Phoenix.

A port does not do what Skelpy does without being asked and the program does not say: it keeps no history of what happened and who did it, it clears a forgotten person's columns and not the copies a database's own log holds, it has no quotas by address, no commands for its operator, and no tests that try the orders things may happen in. [docs/compare.md](../docs/compare.md#what-a-port-does-not-do) says each.
