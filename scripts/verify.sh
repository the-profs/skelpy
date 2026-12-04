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
bun src/serve/cli.ts test examples/stock.sky
bun src/serve/cli.ts test examples/register.sky
step "commit cost, short and long log"
bun bench/commit.ts
step "commit cost, personal fields"
bun bench/personal.ts
step "build the stock example"
had_dist=0
[ -e dist ] && had_dist=1
bun src/serve/cli.ts build examples/stock.sky
test -s dist/runtime.js
[ "$had_dist" = 1 ] || rm -rf dist
step "browser"
bun scripts/browser.ts
printf '\nall checks passed\n'
