#!/usr/bin/env bash
# The expressions the prototype writes as JavaScript, held to what the evaluator gives of them:
#
#   prototypes/front-js/conform.sh [chromium] [firefox] [webkit]
#
# Twice. First by the record of the conformance suite (conformance/spec/eval.jsonl): tools/pures, built here, writes
# the pures of its programs as a window is sent them, and tools/conform.mjs calls each on the arguments of the record.
# Then by the edges: tools/edges.mjs writes calls of the pures of tools/edges/edges.sky on the values where
# JavaScript and the evaluator could part, tools/pures has the evaluator write the record of them, and
# tools/conform.mjs holds the compiled pures to it. Both are run in Node, and then in a page of each browser named,
# by tools/conform-browsers.mjs.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
out=${PROTO_WORK:-/tmp/proto/work}
mkdir -p "$out"
export CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$out/pures-target}
cargo build --release --quiet --manifest-path "$here/tools/pures/Cargo.toml"
python3 -c 'import json, sys
seen = {}
for line in open(sys.argv[1]):
    seen.setdefault(json.loads(line)["file"])
print("\n".join(seen))' "$root/conformance/spec/eval.jsonl" | "$CARGO_TARGET_DIR/release/pures" "$root/conformance/cases" "$out/pures.bin"
echo "== the record of the conformance suite"
node "$here/tools/conform.mjs" "$out/pures.bin" "$root/conformance/spec/eval.jsonl" "$out/calls.json"
echo "== the edges"
node "$here/tools/edges.mjs" "$here/tools/edges/edges.sky" >"$out/edges.calls"
"$CARGO_TARGET_DIR/release/pures" record "$here/tools/edges" edges.sky <"$out/edges.calls" >"$out/edges.jsonl"
echo edges.sky | "$CARGO_TARGET_DIR/release/pures" "$here/tools/edges" "$out/edges.bin"
node "$here/tools/conform.mjs" "$out/edges.bin" "$out/edges.jsonl" "$out/edges-calls.json"
if [ $# -gt 0 ]; then
  [ -d "$root/scripts/node_modules" ] || npm ci --silent --prefix "$root/scripts"
  echo "== the record of the conformance suite, in a page"
  node "$here/tools/conform-browsers.mjs" "$out/calls.json" "$@"
  echo "== the edges, in a page"
  node "$here/tools/conform-browsers.mjs" "$out/edges-calls.json" "$@"
fi
