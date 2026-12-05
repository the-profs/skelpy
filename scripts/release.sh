#!/usr/bin/env bash
# Builds what a release publishes into release/, then starts what it built to see that it runs.
#
#   bash scripts/release.sh          the command and the stock server for four platforms (the release)
#   bash scripts/release.sh --host   the same for this machine only (CI, on every push)
#
# It replaces dist/ and release/. The command is compiled with the browser client inside it, so the script rewrites
# src/serve/browser-runtime.ts for the build and puts it back when it ends. A server is the command of its system
# with the program after it, so the stock server is built by the command it just compiled.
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

if [ "$host" = 1 ]; then
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) targets=darwin-arm64 ;;
    Darwin-*) targets=darwin-x64 ;;
    MINGW*|MSYS*|CYGWIN*) targets=windows-x64 ;;
    *-aarch64|*-arm64) targets=linux-arm64 ;;
    *) targets=linux-x64 ;;
  esac
else
  targets="linux-x64 windows-x64 darwin-x64 darwin-arm64"
fi
exe() { [ "$1" = windows-x64 ] && echo ".exe" || echo ""; }
host_target=${targets%% *}
[ "$host" = 1 ] || host_target=linux-x64

step "bundle the browser client and put it in the command"
bun -e 'import { bundleRuntime } from "./src/serve/http.ts"; import { mkdirSync, writeFileSync } from "fs"; const js = await bundleRuntime(); mkdirSync("dist", { recursive: true }); writeFileSync("dist/runtime.js", js); writeFileSync("src/serve/browser-runtime.ts", "export const browserRuntime: string | null = " + JSON.stringify(js) + ";\n");'

step "compile the command"
for target in $targets; do
  bun build src/serve/cli.ts --compile --target="bun-$target" --outfile="release/skelpy-$target$(exe "$target")"
done

# The stock server is built by the command that was just compiled, as a person who downloaded it would build one,
# from the commands of every system that this release has.
step "build the stock server with the command"
command_bin="release/skelpy-$host_target$(exe "$host_target")"
chmod +x release/skelpy-* 2>/dev/null || true
"$command_bin" build examples/stock.sky --runtime release
for target in $targets; do
  cp "dist/stock-$target$(exe "$target")" "release/stock-$target$(exe "$target")"
done
stock_bin="release/stock-$host_target$(exe "$host_target")"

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
bun scripts/keeps.ts "$stock_bin"
serves "the command" "$command_bin" dev examples/stock.sky
if [ "$host" = 0 ]; then
  # What a person downloads is checked against what was built here.
  (cd release && sha256sum skelpy-* stock-* > SHA256SUMS)
fi
ls -la release
printf '\nrelease build ok\n'
