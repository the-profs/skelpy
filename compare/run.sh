#!/usr/bin/env bash
# The comparison of docs/compare.md, made again from nothing: the programs of projects/ built on each stack they are
# written in, each started on a database of its own that holds nothing, checked, and loaded.
#
#   compare/run.sh build                      every stack of every program, and the tool that checks and loads them
#   compare/run.sh check [program] [stack]    the checks of a program, against a fresh server of each stack
#   compare/run.sh load  [program] [stack]    the loads: a line for each run in compare/results/<program>.jsonl
#   compare/run.sh table                      the tables of what the loads measured
#   compare/run.sh all                        build, check, load, table
#
# A program is booking, teams, or courses, and a stack skelpy, node, phoenix, or axum; all of them when none is said.
#
# It needs cargo, node with npm, mix (Elixir on Erlang/OTP), python3, and psql with a PostgreSQL it may make databases
# in, said as psql is told: PGHOST, PGPORT, PGUSER, PGPASSWORD. The cost of PostgreSQL is counted with the stacks that
# use it when it runs on this machine and its folder can be read, and a load says so when it is not.
#
# What the loads are: COMPARE_VISITORS, how many visit at once in each run ("1 16 64"); COMPARE_WATCHERS, how many
# pages stay open through a run and are looked at when it ends (8); COMPARE_FORGETS, one visit in how many ends with
# its person asking to be forgotten (100); COMPARE_SECONDS, how long a run is measured (10), after COMPARE_WARM
# seconds that are not (3); COMPARE_ROUNDS, how many times each is run (3), the stacks one after the other in each
# round, so that a machine that changes its pace changes it for all.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
target=${CARGO_TARGET_DIR:-$root/target}
work=${COMPARE_WORK:-$target/compare}
results=$root/compare/results
tool=$target/release/skelpy-compare
key=operator-key
export PGHOST=${PGHOST:-127.0.0.1} PGPORT=${PGPORT:-5432} PGUSER=${PGUSER:-postgres} PGPASSWORD=${PGPASSWORD:-postgres}
postgres=postgres://$PGUSER:$PGPASSWORD@$PGHOST:$PGPORT

programs=${2:-booking teams courses}
stacks=${3:-skelpy node phoenix axum}

# The port of a program on a stack.
port() {
  local program stack
  case $1 in booking) program=0 ;; teams) program=10 ;; courses) program=20 ;; *) echo "$1 is no program" >&2; exit 2 ;; esac
  case $2 in skelpy) stack=1 ;; node) stack=2 ;; phoenix) stack=3 ;; axum) stack=4 ;; *) echo "$2 is no stack" >&2; exit 2 ;; esac
  echo $((${COMPARE_PORT:-4400} + program + stack))
}

# The module of a program on Phoenix.
module() {
  case $1 in booking) echo Booking ;; teams) echo Teams ;; courses) echo Courses ;; esac
}

build() {
  (cd "$root" && cargo build --release --locked -p skelpy -p skelpy-compare)
  for program in $programs; do
    rm -rf "$work/skelpy/$program"
    mkdir -p "$work/skelpy"
    cp -R "$root/projects/$program" "$work/skelpy/$program"
    rm -rf "$work/skelpy/$program/dist"
    (cd "$work/skelpy/$program" && "$target/release/skelpy" build --host)
    (cd "$root/compare/$program/node" && npm ci --silent)
    (cd "$root/compare/$program/phoenix" && MIX_ENV=prod mix do deps.get --only prod + release --overwrite --quiet)
    (cd "$root/compare/$program/axum" && CARGO_TARGET_DIR="$target/compare-axum" cargo build --release --locked)
  done
}

# A database that holds nothing.
fresh() {
  PGOPTIONS=--client-min-messages=warning psql -q -d postgres \
    -c "drop database if exists $1 with (force)" -c "create database $1"
}

# The server of a program on a stack stopped, if it runs, and the databases it was given taken away.
down() {
  local file=$work/$1-$2.pid pid
  [ -f "$file" ] || return 0
  pid=$(cat "$file")
  if kill "$pid" 2>/dev/null; then
    for _ in $(seq 100); do
      kill -0 "$pid" 2>/dev/null || break
      sleep 0.1
    done
    if kill -0 "$pid" 2>/dev/null; then
      echo "the server of $1 on $2, process $pid, does not stop" >&2
      exit 1
    fi
  fi
  rm -f "$file"
  case $2 in
  node | phoenix)
    PGOPTIONS=--client-min-messages=warning psql -q -d postgres \
      -c "drop database if exists $1_$2 with (force)" -c "drop database if exists $1_$2_registry with (force)" || true
    ;;
  esac
}

# Whatever stops this, the servers it started stop with it.
stop_all() {
  local file name
  for file in "$work"/*.pid; do
    [ -f "$file" ] || continue
    name=$(basename "$file" .pid)
    down "${name%-*}" "${name##*-}" || true
  done
}
trap stop_all EXIT

# A server of a program on a stack started, on a database that holds nothing.
up() {
  local program=$1 stack=$2 port data log said
  port=$(port "$program" "$stack")
  data=$work/data/$program-$stack
  log=$work/$program-$stack.log
  down "$program" "$stack"
  rm -rf "$data"
  mkdir -p "$data"
  case $stack in
  skelpy)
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
      exec env "${said[@]}" ./"$program"-* >"$log" 2>&1
    ) &
    ;;
  node)
    fresh "${program}_node"
    psql -q -d "${program}_node" -f "$root/compare/$program/node/schema.sql"
    if [ "$program" = courses ]; then
      fresh courses_node_registry
      psql -q -d courses_node_registry -f "$root/compare/courses/node/registry.sql"
    fi
    said=(DATABASE_URL="$postgres/${program}_node" REGISTRY_URL="$postgres/${program}_node_registry")
    (
      cd "$root/compare/$program/node"
      exec env "${said[@]}" OPERATOR_KEY="$key" PORT="$port" node server.mjs >"$log" 2>&1
    ) &
    ;;
  phoenix)
    fresh "${program}_phoenix"
    if [ "$program" = courses ]; then
      fresh courses_phoenix_registry
    fi
    local release=$root/compare/$program/phoenix/_build/prod/rel/$program/bin/$program
    said=(DATABASE_URL="$postgres/${program}_phoenix" REGISTRY_URL="$postgres/${program}_phoenix_registry")
    said+=(OPERATOR_KEY="$key" PORT="$port" RELEASE_DISTRIBUTION=none)
    env "${said[@]}" "$release" eval "$(module "$program").Release.migrate()" >"$log" 2>&1
    (exec env "${said[@]}" "$release" start >>"$log" 2>&1) &
    ;;
  axum)
    said=(DATABASE="$data/$program.db" REGISTRY="$data/registry.db" OPERATOR_KEY="$key" PORT="$port")
    (exec env "${said[@]}" "$target/compare-axum/release/$program-axum" >"$log" 2>&1) &
    ;;
  esac
  echo $! >"$work/$program-$stack.pid"
  for _ in $(seq 150); do
    if (exec 3<>"/dev/tcp/127.0.0.1/$port") 2>/dev/null; then
      return 0
    fi
    sleep 0.1
  done
  echo "the server of $program on $stack does not listen on $port: see $log" >&2
  exit 1
}

# How the operator of a server is reached: the key a port was started with, and of Skelpy the server and its data.
operator() {
  case $2 in
  skelpy) echo "$(ls "$work/skelpy/$1/dist/$1"-*) $work/data/$1-skelpy" ;;
  *) echo "$key" ;;
  esac
}

# The processes whose cost is the stack's: its server, and the PostgreSQL of those that use one.
processes() {
  local server folder
  server=$(cat "$work/$1-$2.pid")
  case $2 in
  node | phoenix)
    folder=$(psql -Atq -d postgres -c 'show data_directory' 2>/dev/null || true)
    if [ -r "$folder/postmaster.pid" ]; then
      echo "$server,$(head -1 "$folder/postmaster.pid")"
      return 0
    fi
    echo "the cost of PostgreSQL is not counted: its folder is not read from here" >&2
    ;;
  esac
  echo "$server"
}

# The command that prints how many rows the registry of the courses holds on a stack, read where it is kept.
registry() {
  local rows='select count(*) from registrations'
  case $1 in
  node | phoenix) echo "psql -Atq -d courses_$1_registry -c '$rows'" ;;
  *)
    echo "python3 -c 'import sqlite3, sys; print(sqlite3.connect(sys.argv[1]).execute(\"$rows\").fetchone()[0])'" \
      "'$work/data/courses-$1/registry.db'"
    ;;
  esac
}

check() {
  local failed=0
  for program in $programs; do
    for stack in $stacks; do
      up "$program" "$stack"
      echo "== $program on $stack"
      # shellcheck disable=SC2046
      "$tool" check "$program" "$stack" "$(port "$program" "$stack")" $(operator "$program" "$stack") || failed=1
      down "$program" "$stack"
    done
  done
  return $failed
}

load() {
  local file kept more
  mkdir -p "$results"
  # The runs measured before of what is measured now are replaced by these.
  for program in $programs; do
    file=$results/$program.jsonl
    for stack in $stacks; do
      if [ -f "$file" ]; then
        kept=$(grep -v "\"stack\":\"$stack\"" "$file" || true)
        printf '%s' "${kept:+$kept
}" >"$file"
      fi
    done
  done
  for round in $(seq "${COMPARE_ROUNDS:-3}"); do
    for visitors in ${COMPARE_VISITORS:-1 16 64}; do
      for program in $programs; do
        for stack in $stacks; do
          up "$program" "$stack"
          echo "== round $round: $program on $stack, $visitors at once" >&2
          more=()
          if [ "$program" = courses ]; then
            more=(--registry "$(registry "$stack")")
          fi
          # shellcheck disable=SC2046
          "$tool" load "$program" "$stack" "$(port "$program" "$stack")" $(operator "$program" "$stack") \
            --visitors "$visitors" --watchers "${COMPARE_WATCHERS:-8}" --forgets "${COMPARE_FORGETS:-100}" \
            --seconds "${COMPARE_SECONDS:-10}" --warm "${COMPARE_WARM:-3}" \
            --pids "$(processes "$program" "$stack")" "${more[@]}" \
            >>"$results/$program.jsonl"
          down "$program" "$stack"
        done
      done
    done
  done
}

table() {
  "$tool" table "$results"/*.jsonl
}

case ${1:-} in
build) build ;;
check) check ;;
load) load ;;
table) table ;;
all)
  build
  check
  load
  table
  ;;
*)
  sed -n '2,21p' "$0" | sed 's/^# \{0,1\}//'
  exit 2
  ;;
esac
