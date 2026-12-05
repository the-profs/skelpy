#!/usr/bin/env bash
# Builds what a release publishes into release/, then starts what it built to see that it runs.
#
#   bash scripts/release.sh          the command and the stock server for four platforms (the release)
#   bash scripts/release.sh --host   the same for this machine only (CI, on every push)
#
# It replaces dist/ and release/. The command is compiled with the browser client inside it, so the script rewrites
# src/serve/browser-runtime.ts for the build and puts it back when it ends.
set -euo pipefail
cd "$(dirname "$0")/.."

host=0
[ "${1:-}" = "--host" ] && host=1

step() { printf '\n== %s\n' "$1"; }

backup=$(mktemp)
cp src/serve/browser-runtime.ts "$backup"
restore() { cp "$backup" src/serve/browser-runtime.ts; rm -f "$backup"; }
trap restore EXIT

rm -rf dist release
mkdir release

step "build the stock example"
if [ "$host" = 1 ]; then bun src/serve/cli.ts build examples/stock.sky --host; else bun src/serve/cli.ts build examples/stock.sky; fi

step "embed the browser client in the command"
bun -e 'import { readFileSync, writeFileSync } from "fs"; const js = readFileSync("dist/runtime.js", "utf8"); writeFileSync("src/serve/browser-runtime.ts", "export const browserRuntime: string | null = " + JSON.stringify(js) + ";\n");'

step "compile"
if [ "$host" = 1 ]; then
  bun build src/serve/cli.ts --compile --outfile=release/skelpy
  cp dist/skelpy-bun-* release/stock
  command_bin=release/skelpy
  stock_bin=release/stock
else
  for target in linux-x64 windows-x64 darwin-x64 darwin-arm64; do
    ext=""
    [ "$target" = windows-x64 ] && ext=".exe"
    bun build src/serve/cli.ts --compile --target="bun-$target" --outfile="release/skelpy-$target$ext"
    cp "dist/skelpy-bun-$target$ext" "release/stock-$target$ext"
  done
  chmod +x release/skelpy-linux-x64 release/skelpy-darwin-x64 release/skelpy-darwin-arm64
  chmod +x release/stock-linux-x64 release/stock-darwin-x64 release/stock-darwin-arm64
  command_bin=release/skelpy-linux-x64
  stock_bin=release/stock-linux-x64
fi

# A server is started and asked for its page and its client, the way a person who downloaded it would.
# It listens on a port that is free, which the server reads from PORT.
port=$(bun -e 'const s = Bun.serve({ port: 0, fetch: () => new Response("") }); console.log(s.port); s.stop(true);')
export PORT="$port"
serves() {
  local what="$1"
  shift
  "$@" >"$tmp/server.log" 2>&1 &
  local pid=$!
  local ready=0
  for _ in $(seq 1 50); do
    if curl -fs -o /dev/null "http://localhost:$port/"; then ready=1; break; fi
    kill -0 "$pid" 2>/dev/null || break
    sleep 0.2
  done
  local ok=0
  if [ "$ready" = 1 ] && [ "$(curl -fs "http://localhost:$port/runtime.js" | wc -c)" -gt 1000 ]; then ok=1; fi
  kill "$pid" 2>/dev/null || true
  wait "$pid" 2>/dev/null || true
  if [ "$ok" != 1 ]; then
    echo "$what did not serve its page and its client:" >&2
    cat "$tmp/server.log" >&2
    exit 1
  fi
  echo "$what serves its page and its client"
}

step "run what was built"
tmp=$(mktemp -d)
trap 'restore; rm -rf "$tmp"' EXIT
"$command_bin" test examples/stock.sky
# The stock server goes alone into a folder, because that is how it is downloaded.
cp "$stock_bin" "$tmp/stock"
serves "the stock server" "$tmp/stock"
serves "the command" "$command_bin" dev examples/stock.sky
if [ "$host" = 0 ]; then
  # What a person downloads is checked against what was built here.
  (cd release && sha256sum skelpy-* stock-* > SHA256SUMS)
fi
ls -la release
printf '\nrelease build ok\n'
