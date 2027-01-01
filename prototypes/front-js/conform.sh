#!/usr/bin/env bash
# The expressions the prototype writes as JavaScript, held to the record of what an evaluator gives:
#
#   prototypes/front-js/conform.sh
#
# It builds tools/pures, which writes the pures of the programs of the conformance suite as a window is sent them,
# and runs tools/conform.mjs on them.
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
node "$here/tools/conform.mjs" "$out/pures.bin" "$root/conformance/spec/eval.jsonl"
