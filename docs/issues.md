# Open problems

Bugs, holes, and gaps that are known and not fixed. This is not [known limits](limits.md), which are things not built yet, and it is not [design limits](design-limits.md), which are rules kept on purpose. Everything here is a mistake, or a thing that is said and not true.

When a problem is fixed, its entry is deleted in the same commit as the fix, and the [changelog](../CHANGELOG.md) says what changed. When a new one is found, it is added with a way to see it. Nothing stays here as history.

Each entry has a number that is not reused, how bad it is, how to see it, and what the fix should be. `high` is a way to break what the language promises or to write outside the program. `medium` is a wrong result without an error, or a rule that can be walked around. `low` is noise, a missing check that costs nothing, or a doc that disagrees with the code.

Found by reading and running the code on 5 December 2026, at `02a3e9e`. The pass covered the compiler, the runtime and its log, the HTTP server and the account routes, the packages, the browser client, the benchmarks, and the release workflow. It did not read every line: `src/client/main.ts` was read for output sinks and for what it sends, not for every layout rule, and the benchmarks were read, not rerun on other machines.

## Medium

**I-22. The release workflow that checks Windows and macOS has not run yet.**
`release.yml` now builds once, starts the Windows and macOS binaries on those systems, and publishes only after both start. It was written without a runner to try it on, and the non-host build of `scripts/release.sh`, which cross-compiles four targets, needs a network that the machine it was written on does not have. The first run of it by hand (`workflow_dispatch`) is the check.
Fix: run it once by hand before the next tag, and correct what it says.

## Low

**I-23. The actions of the workflows are pinned by a tag and not by a commit.**
`actions/checkout`, `oven-sh/setup-bun`, `actions/upload-artifact`, `actions/download-artifact`, and `softprops/action-gh-release` are named by a major version. A tag can be moved. The job that publishes is the only one that can write, and it uses the last of them.
Fix: pin each by the commit that its tag points to, with the tag in a comment, and let Dependabot move them.

**I-24. An effect that assigns to a name that is not shared writes a screen `local` of the caller.**
In `runStmts`, `name <- value` on a name that is not a `shared` calls `setLocal(session, name, value)`. For a `let` variable this makes a `local` of the same name appear on the caller's screen state as well as in the effect. Whether anything reads it was not checked.
Fix: find out. An effect should not write a screen's state under a name it made itself.
