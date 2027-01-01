#!/usr/bin/env bash
# The comparison of docs/compare.md, made again from nothing: the programs of projects/ built on each stack they are
# written in, each started on a database of its own that holds nothing, checked, and loaded.
#
#   compare/run.sh build                      every stack of every program, and the tool that checks and loads them
#   compare/run.sh check [program] [stack]    the checks of a program, against a fresh server of each stack
#   compare/run.sh load  [program] [stack]    the loads: a line for each run in compare/results/<program>.jsonl
#   compare/run.sh table                      the tables of what the loads measured
#   compare/run.sh all                        build, check, load, table
#   compare/run.sh stores                     the stores side by side: compare/store/results.jsonl, and its tables
#   compare/run.sh pages [program]            the screens side by side: compare/pages/results.jsonl, and its tables
#   compare/run.sh same [program]             the first part of pages alone: the sides built, and held to the first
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
#
# The stores are Skelpy's, SQLite, PostgreSQL, and KurrentDB, each asked the same three things (compare/store/). They
# need cargo, python3, curl, and the PostgreSQL above; KurrentDB is measured when KURRENTDB is the path of its server,
# kurrentd, which is started on a database of its own on the port COMPARE_KURRENT_PORT (2113), and left out, and said
# so, when it is not. STORES_SECONDS is how long commits are counted (5), after STORES_WARM that are not (2);
# STORES_EVENTS how many events the log read holds (1000000) and STORES_READS how many of them are read (20000);
# STORES_HISTORY how many notes the person erased wrote (1000,10000,100000); and COMPARE_ROUNDS how many times each
# is run (3).
#
# The screens are Skelpy's, as its server draws them; the same screens compiled and drawn on the page of the port for
# Node.js, with nothing else of Skelpy (front); and the same pages written for React, Vue, and Svelte, served by that
# port (compare/pages/). PAGES_SIDES says which of them ("skelpy front react vue svelte"), the first the one the
# others must show the same as. They need cargo, node with npm, python3, the PostgreSQL above, and the Chromium of
# the Playwright that scripts/ installs. PAGES_VISITS is how many times each visit is made (7), PAGES_PHONE how many on a phone's
# network (3), PAGES_WINDOWS how many windows are open through the changes (8), PAGES_TRIPS how many changes of each
# kind are timed and as many again counted for their work (20), after PAGES_WARM that are neither (5), and
# COMPARE_ROUNDS how many times each side is measured (3), another side first in each round.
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
  case $2 in
  skelpy) stack=1 ;; node) stack=2 ;; phoenix) stack=3 ;; axum) stack=4 ;;
  react) stack=5 ;; vue) stack=6 ;; svelte) stack=7 ;; front) stack=8 ;;
  *) echo "$2 is no stack" >&2; exit 2 ;;
  esac
  echo $((${COMPARE_PORT:-4400} + program + stack))
}

# The module of a program on Phoenix.
module() {
  case $1 in booking) echo Booking ;; teams) echo Teams ;; courses) echo Courses ;; esac
}

# The server of each program, built by the skelpy of this checkout.
build_skelpy() {
  for program in $programs; do
    rm -rf "$work/skelpy/$program"
    mkdir -p "$work/skelpy"
    cp -R "$root/projects/$program" "$work/skelpy/$program"
    rm -rf "$work/skelpy/$program/dist"
    (cd "$work/skelpy/$program" && "$target/release/skelpy" build --host)
  done
}

build() {
  (cd "$root" && cargo build --release --locked -p skelpy -p skelpy-compare)
  build_skelpy
  for program in $programs; do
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
  node | phoenix | react | vue | svelte | front)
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
  # The port for Node.js, alone or serving the pages written for a framework or compiled by Skelpy, the folder PAGES
  # names.
  node | react | vue | svelte | front)
    fresh "${program}_$stack"
    psql -q -d "${program}_$stack" -f "$root/compare/$program/node/schema.sql"
    if [ "$program" = courses ]; then
      fresh "courses_${stack}_registry"
      psql -q -d "courses_${stack}_registry" -f "$root/compare/courses/node/registry.sql"
    fi
    said=(DATABASE_URL="$postgres/${program}_$stack" REGISTRY_URL="$postgres/${program}_${stack}_registry")
    if [ "$stack" != node ]; then
      said+=(PAGES="$root/compare/pages/$stack/dist/$program")
    fi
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

# The client of KurrentDB for Rust as it was published, with the one line that the comparison adds to it, in the
# folder the tool of the stores is built with (compare/store/Cargo.toml says why).
kurrent_client() {
  local folder=$root/compare/store/kurrentdb-1.2.0
  [ -d "$folder" ] && return 0
  mkdir -p "$work/stores"
  curl -sSfL -o "$work/stores/kurrentdb.crate" https://static.crates.io/crates/kurrentdb/kurrentdb-1.2.0.crate
  python3 - "$work/stores/kurrentdb.crate" "$root/compare/store" <<'PY'
import hashlib, pathlib, sys, tarfile
crate, into = sys.argv[1], pathlib.Path(sys.argv[2])
published = "c28854f6a36ee0a68af34dd807cfc121956fd49e1911c9af3934ad7a892cc830"
if hashlib.sha256(open(crate, "rb").read()).hexdigest() != published:
    sys.exit("the crate fetched is not kurrentdb 1.2.0 as it was published")
tarfile.open(crate).extractall(into, filter="data")
source = into / "kurrentdb-1.2.0" / "src" / "grpc.rs"
text, line = source.read_text(), "        http.enforce_http(false);\n"
if text.count(line) != 1:
    sys.exit("the client is not written as the line added expects")
source.write_text(text.replace(line, line + "        http.set_nodelay(true);\n"))
PY
}

# The node of KurrentDB the stores are measured on, stopped if it runs, and started on a database that holds nothing.
kurrent_up() {
  local port=${COMPARE_KURRENT_PORT:-2113} data=$work/stores/kurrent
  down stores kurrent
  rm -rf "$data"
  mkdir -p "$data"
  (
    export KURRENTDB_TELEMETRY_OPTOUT=true
    exec "$KURRENTDB" --insecure --db "$data/db" --index "$data/index" --log "$data/log" --node-ip 127.0.0.1 \
      --node-port "$port" --run-projections None --stats-storage None --disable-log-file >"$work/stores-kurrent.log" 2>&1
  ) &
  echo $! >"$work/stores-kurrent.pid"
  for _ in $(seq 600); do
    if [ "$(curl -s -o /dev/null -w '%{http_code}' --noproxy 127.0.0.1,localhost "http://127.0.0.1:$port/health/live")" = 204 ]; then
      return 0
    fi
    sleep 0.1
  done
  echo "the node of KurrentDB does not answer on $port: see $work/stores-kurrent.log" >&2
  exit 1
}

stores() {
  local tool=$target/compare-stores/release/skelpy-stores file=$root/compare/store/results.jsonl
  local systems="skelpy sqlite postgres" folder said
  kurrent_client
  (cd "$root/compare/store" && CARGO_TARGET_DIR="$target/compare-stores" cargo build --release --locked)
  if [ -n "${KURRENTDB:-}" ]; then
    systems="$systems kurrent"
  else
    echo "KurrentDB is not measured: KURRENTDB is not the path of its server" >&2
  fi
  folder=$(psql -Atq -d postgres -c 'show data_directory' 2>/dev/null || true)
  : >"$file"
  for round in $(seq "${COMPARE_ROUNDS:-3}"); do
    for system in $systems; do
      rm -rf "$work/stores/$system"
      said=(--work "$work/stores/$system" --seconds "${STORES_SECONDS:-5}" --warm "${STORES_WARM:-2}")
      said+=(--events "${STORES_EVENTS:-1000000}" --reads "${STORES_READS:-20000}")
      said+=(--history "${STORES_HISTORY:-1000,10000,100000}")
      case $system in
      postgres)
        fresh skelpy_stores
        said+=(--postgres "$postgres/skelpy_stores")
        if [ -r "$folder/PG_VERSION" ]; then
          said+=(--postgres-data "$folder")
        fi
        ;;
      kurrent)
        kurrent_up
        said+=(--kurrent "kurrentdb://127.0.0.1:${COMPARE_KURRENT_PORT:-2113}?tls=false" --kurrent-data "$work/stores/kurrent")
        ;;
      esac
      for measure in read commits erase; do
        echo "== round $round: $measure of $system" >&2
        "$tool" run "$system" "$measure" "${said[@]}" >>"$file"
      done
      case $system in
      postgres) PGOPTIONS=--client-min-messages=warning psql -q -d postgres -c 'drop database if exists skelpy_stores with (force)' ;;
      kurrent) down stores kurrent ;;
      esac
      rm -rf "$work/stores/$system"
    done
  done
  "$tool" table "$file"
}

# A side of the screens, as compare/pages/sides.ts reads it: where its page is, and how its operator is reached.
side() {
  case $2 in
  skelpy) echo "skelpy:$(port "$1" skelpy):$(ls "$work/skelpy/$1/dist/$1"-*):$work/data/$1-skelpy" ;;
  *) echo "$2:$(port "$1" "$2"):$key" ;;
  esac
}

# The sides of the screens built, and held to the first: the people of each program do the same things in the windows
# of each side, which must show the same after each.
same() {
  local sides=${PAGES_SIDES:-skelpy front react vue svelte} said failed=0
  (cd "$root" && cargo build --release --locked -p skelpy)
  build_skelpy
  [ -d "$root/scripts/node_modules" ] || npm ci --silent --prefix "$root/scripts"
  for program in $programs; do
    (cd "$root/compare/$program/node" && npm ci --silent)
  done
  # Each page is packed by the same tool: those of the frameworks, and the screens `skelpy build` compiled, which the
  # page of a port takes from the folder the build wrote them to.
  for framework in $sides; do
    [ "$framework" != skelpy ] || continue
    (cd "$root/compare/pages/$framework" && npm ci --silent)
    for program in $programs; do
      (cd "$root/compare/pages/$framework" && PROGRAM=$program BUILT=$work/skelpy/$program/dist npx vite build --logLevel warn)
    done
  done
  # The sides of a program do the same things, and must show the same after each, before any is measured.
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
  [ $failed = 0 ]
}

pages() {
  local file=$root/compare/pages/results.jsonl sides=${PAGES_SIDES:-skelpy front react vue svelte} order
  same
  : >"$file"
  order=$sides
  for round in $(seq "${COMPARE_ROUNDS:-3}"); do
    for program in $programs; do
      for stack in $order; do
        up "$program" "$stack"
        echo "== round $round: the screens of $program on $stack" >&2
        node "$root/compare/pages/measure.ts" "$program" "$(side "$program" "$stack")" >>"$file"
        down "$program" "$stack"
      done
    done
    # Another side is measured first in each round, so what the machine does with time is not one side's.
    order="${order#* } ${order%% *}"
  done
  node "$root/compare/pages/table.ts" "$file"
}

case ${1:-} in
build) build ;;
check) check ;;
load) load ;;
table) table ;;
stores) stores ;;
pages) pages ;;
same) same ;;
all)
  build
  check
  load
  table
  ;;
*)
  awk 'NR > 1 && /^set / { exit } NR > 1 { sub(/^# ?/, ""); print }' "$0"
  exit 2
  ;;
esac
