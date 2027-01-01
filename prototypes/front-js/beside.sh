#!/usr/bin/env bash
# Two screens of examples/ that use what the screens of the three programs do not (a tuple and its places, a set, a
# range, a function given to `map`, a text asked what it contains, an event with a condition), compiled, and held to
# the window of today on the same Skelpy server:
#
#   prototypes/front-js/beside.sh
#
# Each example is built, its screen compiled and its page built; the server serves the window of today on one port,
# and the compiled page is served before it on another (hosts/skelpy/before.mjs). tools/beside.mjs does the same
# things in both and holds what the two pages show to each other after each.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work=${PROTO_WORK:-/tmp/proto/work}
skelpy=${SKELPY:-$root/target/release/skelpy}
cd "$here"
[ -d node_modules ] || npm ci --silent
[ -d "$root/scripts/node_modules" ] || npm ci --silent --prefix "$root/scripts"
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true' EXIT
port=4470
for screen in life/Board signup/Page; do
  program=${screen%/*}
  name=${screen#*/}
  built=$work/examples/$program
  rm -rf "$built"
  mkdir -p "$work/examples"
  cp -R "$root/examples/$program" "$built"
  rm -rf "$built/dist"
  (cd "$built" && "$skelpy" build --host)
  mkdir -p "out/$program"
  node tools/compile.mjs "$built/dist/screens/$name.bin" "$root/examples/$program/$name.skyview" ../../runtime >"out/$program/$name.js"
  HOST=skelpy PROGRAM=$program npx vite build --logLevel warn
  data=$work/data/$program-beside
  rm -rf "$data"
  mkdir -p "$data"
  (cd "$built/dist" && exec env PORT=$((port + 100)) SKELPY_DATA="$data" SKELPY_TRUST_PROXY=1 ./"$program"-* >"$work/$program-beside.log" 2>&1) &
  pids+=($!)
  PORT=$port BEHIND=$((port + 100)) PAGES="$here/dist/skelpy/$program" node hosts/skelpy/before.mjs >"$work/$program-beside-before.log" 2>&1 &
  pids+=($!)
  port=$((port + 1))
done
NODE_PATH="$root/scripts/node_modules" node tools/beside.mjs life:4570:4470 signup:4571:4471
