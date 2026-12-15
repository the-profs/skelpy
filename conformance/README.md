# Conformance

The behaviour of `skelpy`, held from outside its code, so that any build of it can be measured: the TypeScript build
of today, and the Rust build of the [foundation](../docs/design/foundation.md), which replaces it only when it passes
every case ([foundation roadmap](../docs/foundation-roadmap.md), steps A2 and A3).

```sh
cargo run -p skelpy-conformance -- conformance/cases -- bun src/serve/cli.ts
cargo run -p skelpy-conformance -- conformance/cases -- target/debug/skelpy
```

What comes before `--` is the cases: a folder, or many, searched for cases. What comes after is the command that is
`skelpy`; a word of it that is a path from where the runner starts is made absolute. CI runs every case against the
TypeScript build on Linux, Windows, and macOS.

## A case

A case is a folder of `cases/`: the files of a program, and `case.toml`, which says what is run and what it gives.
Each case runs in a copy of its folder, made for it and removed after, so a log or a file a step writes is there for
the next step and for no other case.

```toml
about = "check --json gives a mistake with its file, line, column, and reason, and exits 1"

[[step]]
run = ["check", "app.sky", "--json"]
exit = 1
stdout_json = '{"ok": false, "errors": [{"file": "app.sky", "line": 5, "col": 10, "reason": "cannot + Int and Text"}]}'
```

A step is one run of `skelpy`, with:

- `run`, the arguments; `stdin`, what it is given to read;
- `exit`, its exit code, 0 when not said;
- `stdout` or `stdout_json`, and `stderr`, what it writes; a stream a step does not name must be empty, so a case says
  all that comes out;
- `files`, files of the folder after it, with what each holds; `absent`, files that must not be there;
- `timeout`, in seconds, 60 when not said.

A text may hold placeholders where a value differs from run to run: `{{id}}`, `{{int}}`, `{{time}}`, `{{short}}`,
`{{port}}`, `{{text}}` for the rest of a line, `{{any}}` for anything across lines, and `{{dir}}` for the folder the
case runs in. A placeholder may be named, `{{id:order}}`, and each place that names it then holds the same value. In
JSON, a text holds them, and objects are compared whatever the order of their keys. Lines end in `\n` on every
system. A command runs with `NO_COLOR=1` and `TZ=UTC`, and without the `SKELPY_` variables of whoever runs it.

A difference is said with the case, the step, and the first line, or the path in the JSON, where it is.
