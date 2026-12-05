#!/usr/bin/env bash
# Runs everything that can be run on one machine: the suite, the program tests, the benchmarks,
# the build the release uses, and a real browser when Playwright is installed.
# It stops at the first failure. Run it from the repository root: bash scripts/verify.sh
set -euo pipefail
cd "$(dirname "$0")/.."

step() { printf '\n== %s\n' "$1"; }

step "bun $(bun --version)"
step "interpreter suite"
bun test
step "program tests"
bun src/serve/cli.ts test
step "commit cost, short and long log"
bun bench/commit.ts
step "commit cost, personal fields"
bun bench/personal.ts
step "a row update reaching 300 windows"
bun bench/fanout.ts
bun bench/mine.ts
step "commit cost with the disk"
bun bench/disk.ts
step "release build"
# The release script replaces dist/ and release/, so what was there is put away first and put back after.
kept=$(mktemp -d)
for dir in dist release; do [ -e "$dir" ] && mv "$dir" "$kept/$dir"; done
trap 'rm -rf dist release; for dir in dist release; do [ -e "$kept/$dir" ] && mv "$kept/$dir" "$dir"; done; rm -rf "$kept"' EXIT
bash scripts/release.sh --host
test -s dist/runtime.js
step "browser"
bun scripts/browser.ts
bun scripts/field.ts
bun scripts/tls.ts
bun projects/booking/browser.ts
printf '\nall checks passed\n'
