#!/usr/bin/env bash
# The prototype measured as the screens side by side are (compare/run.sh pages, docs/compare.md), with the same tools:
# compare/pages/check.ts, which does the same things on each side and reads that they show the same, and
# compare/pages/measure.ts, which measures one side in Chromium.
#
#   prototypes/front-js/run.sh build              the Skelpy servers, and the pages of the sides that are run
#   prototypes/front-js/run.sh check [program]    the sides do the same things and must show the same
#   prototypes/front-js/run.sh measure [program]  each side measured, a line for each in results.jsonl
#   prototypes/front-js/run.sh table              the tables of results.jsonl
#
# The sides: `skelpy`, the window of today on its Skelpy server; `react`, `vue`, `svelte`, the pages of
# compare/pages on the port of the program for Node.js; `compiled`, the screens compiled by the prototype on that
# same port, which is Skelpy Front taken alone; `together`, the same compiled screens on the Skelpy server as it is;
# and `lean`, the same on a Skelpy server that sends a compiled page no nodes (hosts/skelpy/before.mjs does it).
# SIDES says which are run, and COMPARE_ROUNDS how many times each is measured (3), another side first each round.
# BROWSER names the browser of a check: chromium, firefox or webkit. A measure is of Chromium alone.
#
# It needs what compare/run.sh pages needs: cargo, node with npm, python3, psql with a PostgreSQL it may make
# databases in (PGHOST, PGPORT, PGUSER, PGPASSWORD), and the Chromium of the Playwright of scripts/.
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
work=${PROTO_WORK:-/tmp/proto/work}
key=operator-key
export PGHOST=${PGHOST:-127.0.0.1} PGPORT=${PGPORT:-5432} PGUSER=${PGUSER:-postgres} PGPASSWORD=${PGPASSWORD:-postgres}
postgres=postgres://$PGUSER:$PGPASSWORD@$PGHOST:$PGPORT
programs=${2:-booking teams courses}
sides=${SIDES:-skelpy react vue svelte compiled together lean}

port() {
  local program stack
  case $1 in booking) program=0 ;; teams) program=10 ;; courses) program=20 ;; *) echo "$1 is no program" >&2; exit 2 ;; esac
  case $2 in
  skelpy) stack=1 ;; react) stack=5 ;; vue) stack=6 ;; svelte) stack=7 ;; compiled) stack=8 ;; together) stack=9 ;; lean) stack=209 ;;
  *) echo "$2 is no side" >&2; exit 2 ;;
  esac
  echo $((${COMPARE_PORT:-4400} + program + stack))
}

fresh() {
  PGOPTIONS=--client-min-messages=warning psql -q -d postgres -c "drop database if exists $1 with (force)" -c "create database $1"
}

stop() {
  local file=$1 pid
  [ -f "$file" ] || return 0
  pid=$(cat "$file")
  if kill "$pid" 2>/dev/null; then
    for _ in $(seq 100); do
      kill -0 "$pid" 2>/dev/null || break
      sleep 0.1
    done
  fi
  rm -f "$file"
}

down() {
  stop "$work/$1-$2.pid"
  stop "$work/$1-$2-behind.pid"
  case $2 in
  react | vue | svelte | compiled)
    PGOPTIONS=--client-min-messages=warning psql -q -d postgres \
      -c "drop database if exists $1_$2 with (force)" -c "drop database if exists $1_$2_registry with (force)" || true
    ;;
  esac
}

stop_all() {
  local file name
  for file in "$work"/*.pid; do
    [ -f "$file" ] || continue
    name=$(basename "$file" .pid)
    name=${name%-behind}
    down "${name%-*}" "${name##*-}" || true
  done
}
trap stop_all EXIT

listens() {
  for _ in $(seq 150); do
    if (exec 3<>"/dev/tcp/127.0.0.1/$1") 2>/dev/null; then
      return 0
    fi
    sleep 0.1
  done
  echo "nothing listens on $1: see $2" >&2
  exit 1
}

# A Skelpy server of a program on a port, on data that holds nothing.
skelpy_up() {
  local program=$1 name=$2 port=$3 data=$work/data/$1-$2 said
  rm -rf "$data"
  mkdir -p "$data"
  said=(PORT="$port" SKELPY_DATA="$data" SKELPY_TRUST_PROXY=1)
  if [ "$program" = courses ]; then
    python3 -c 'import sqlite3, sys
db = sqlite3.connect(sys.argv[1])
db.execute("pragma journal_mode = wal")
db.executescript(open(sys.argv[2]).read())' "$data/registry.db" "$root/projects/courses/registry.sql"
    said+=(COURSES_DB="$data/registry.db")
  fi
  (
    cd "$work/skelpy/$program/dist"
    exec env "${said[@]}" ./"$program"-* >"$work/$program-$name.log" 2>&1
  ) &
  echo $! >"$work/$program-$name.pid"
  listens "$port" "$work/$program-$name.log"
}

up() {
  local program=$1 stack=$2 port pages said
  port=$(port "$program" "$stack")
  down "$program" "$stack"
  case $stack in
  skelpy) skelpy_up "$program" skelpy "$port" ;;
  # The compiled screens on the Skelpy server: the server behind, and before it what serves the compiled page at the
  # server's own origin and passes its socket on.
  together | lean)
    skelpy_up "$program" "$stack-behind" $((port + 100))
    (
      [ "$stack" = lean ] && export LEAN=1
      exec env PORT="$port" BEHIND=$((port + 100)) PAGES="$here/dist/skelpy/$program" node "$here/hosts/skelpy/before.mjs" >"$work/$program-$stack.log" 2>&1
    ) &
    echo $! >"$work/$program-$stack.pid"
    listens "$port" "$work/$program-$stack.log"
    ;;
  react | vue | svelte | compiled)
    fresh "${program}_$stack"
    psql -q -d "${program}_$stack" -f "$root/compare/$program/node/schema.sql"
    if [ "$program" = courses ]; then
      fresh "courses_${stack}_registry"
      psql -q -d "courses_${stack}_registry" -f "$root/compare/courses/node/registry.sql"
    fi
    pages=$root/compare/pages/$stack/dist/$program
    [ "$stack" = compiled ] && pages=$here/dist/port/$program
    said=(DATABASE_URL="$postgres/${program}_$stack" REGISTRY_URL="$postgres/${program}_${stack}_registry" PAGES="$pages")
    (
      cd "$root/compare/$program/node"
      exec env "${said[@]}" OPERATOR_KEY="$key" PORT="$port" node server.mjs >"$work/$program-$stack.log" 2>&1
    ) &
    echo $! >"$work/$program-$stack.pid"
    listens "$port" "$work/$program-$stack.log"
    ;;
  esac
}

# A side as compare/pages/sides.ts reads it. The operator of the compiled screens on a Skelpy server is that server's.
side() {
  case $2 in
  skelpy) echo "skelpy:$(port "$1" skelpy):$(ls "$work/skelpy/$1/dist/$1"-*):$work/data/$1-skelpy" ;;
  together | lean) echo "skelpy:$(port "$1" "$2"):$(ls "$work/skelpy/$1/dist/$1"-*):$work/data/$1-$2-behind" ;;
  *) echo "$2:$(port "$1" "$2"):$key" ;;
  esac
}

# Whether a side is among those that are run.
among() {
  case " $sides " in *" $1 "*) return 0 ;; esac
  return 1
}

# What the sides that are run need, and nothing of the others.
build() {
  local ported=0 hosts=()
  for stack in react vue svelte compiled; do
    among "$stack" && ported=1
  done
  (cd "$root" && cargo build --release --locked -p skelpy)
  mkdir -p "$work/skelpy"
  for program in booking teams courses; do
    rm -rf "$work/skelpy/$program"
    cp -R "$root/projects/$program" "$work/skelpy/$program"
    rm -rf "$work/skelpy/$program/dist"
    (cd "$work/skelpy/$program" && "$root/target/release/skelpy" build --host)
    [ $ported = 0 ] || (cd "$root/compare/$program/node" && npm ci --silent)
  done
  [ -d "$root/scripts/node_modules" ] || npm ci --silent --prefix "$root/scripts"
  for framework in react vue svelte; do
    among "$framework" || continue
    (cd "$root/compare/pages/$framework" && npm ci --silent)
    for program in booking teams courses; do
      (cd "$root/compare/pages/$framework" && PROGRAM=$program npx vite build --logLevel warn)
    done
  done
  among compiled && hosts+=(port)
  if among together || among lean; then hosts+=(skelpy); fi
  [ ${#hosts[@]} = 0 ] || "$here/build.sh" "$work/skelpy" "${hosts[@]}"
}

check() {
  local failed=0 said
  for program in $programs; do
    said=()
    for stack in $sides; do
      up "$program" "$stack"
      said+=("$(side "$program" "$stack")")
    done
    node "$root/compare/pages/check.ts" "$program" "${said[@]}" || failed=1
    for stack in $sides; do
      down "$program" "$stack"
    done
  done
  return $failed
}

measure() {
  local file=${RESULTS:-$here/results.jsonl} order=$sides line
  for round in $(seq "${COMPARE_ROUNDS:-3}"); do
    # ROUND_FROM takes up a run that stopped: the rounds before it are passed over, and the order is as it was.
    if [ "$round" -ge "${ROUND_FROM:-1}" ]; then
      for program in $programs; do
        for stack in $order; do
          line=
          # A visit that never says it was painted stops the measure of a side: the side is measured again, twice at most.
          for _ in 1 2 3; do
            up "$program" "$stack"
            echo "== round $round: the screens of $program on $stack" >&2
            if line=$(node "$root/compare/pages/measure.ts" "$program" "$(side "$program" "$stack")"); then
              break
            fi
            line=
            echo "== it stopped, and is measured again" >&2
          done
          down "$program" "$stack"
          if [ -z "$line" ]; then
            echo "== round $round: no measure of $program on $stack" >&2
            continue
          fi
          # The line says the side by the name it has here: the compiled screens on a Skelpy server are no `skelpy`.
          echo "${line/\"side\":\"skelpy\"/\"side\":\"$stack\"}" >>"$file"
        done
      done
    fi
    order="${order#* } ${order%% *}"
  done
}

case ${1:-} in
build) build ;;
check) check ;;
measure) measure ;;
table) node "$root/compare/pages/table.ts" "${RESULTS:-$here/results.jsonl}" ;;
*)
  awk 'NR > 1 && /^set / { exit } NR > 1 { sub(/^# ?/, ""); print }' "$0"
  exit 2
  ;;
esac
