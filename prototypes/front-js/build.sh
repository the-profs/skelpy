#!/usr/bin/env bash
# The screens of the three programs compiled by the prototype, and the page of each built for a host:
#
#   prototypes/front-js/build.sh <folder of the built programs> [host...]
#
# The folder is where `skelpy build` wrote each program, <folder>/<program>/dist, as compare/run.sh leaves it in
# target/compare/skelpy. A host is `port`, the page of an application with its own server, or `skelpy`, the page of a
# Skelpy server; both when none is said.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
built=${1:?the folder of the built programs}
shift
hosts=${*:-port skelpy}
cd "$here"
[ -d node_modules ] || npm ci --silent
screens="booking/Page teams/Start teams/Projects courses/Home"
for screen in $screens; do
  program=${screen%/*}
  name=${screen#*/}
  mkdir -p "out/$program"
  node tools/compile.mjs "$built/$program/dist/screens/$name.bin" "../../projects/$program/$name.skyview" ../../runtime >"out/$program/$name.js"
done
for host in $hosts; do
  for program in booking teams courses; do
    HOST=$host PROGRAM=$program npx vite build --logLevel warn
  done
done
