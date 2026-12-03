#!/usr/bin/env bash
# Repeats the measurements in docs/benchmarks.md and writes benchmarks/results/.
#
#   benchmarks/run.sh                          every part below
#   benchmarks/run.sh throughput overload      only these parts
#
# SERVERS, THREADS, ROOMS and SECONDS_PER_RUN shorten the throughput part for a quick look:
#   SERVERS=rust THREADS=1 ROOMS="400 1600" SECONDS_PER_RUN=10 benchmarks/run.sh throughput
# and RESULTS_DIR sends the output elsewhere, so the files in benchmarks/results stay.
#
# Parts: fanout (gateway against python-socketio), throughput (both game servers on
# 1, 2, 4 and 8 hardware threads), overload (what happens past the limit, with and
# without refusing work), two_gateways.
#
# The game server runs on CPUs 0..n-1 and everything else (Redis, the gateway, the
# load generator) on CPUs 8-15, so the server's share of the machine is the only thing
# that changes between rows. Needs backend/.venv, Go, cargo, redis-server, taskset, and
# for fanout a venv with python-socketio in $SIO_VENV.
set -uo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
results="${RESULTS_DIR:-$root/benchmarks/results}"
work="${BENCH_DIR:-$(mktemp -d)}"
venv="$root/backend/.venv/bin"
rust="$root/server/target/release/catan-server"
others="taskset -c 8-15"
mkdir -p "$results"
parts=("$@")
[[ ${#parts[@]} -eq 0 ]] && parts=(fanout throughput overload two_gateways)
wants() { [[ " ${parts[*]} " == *" $1 "* ]]; }
# Waits up to 20 s for a health URL, so a server that fails to start stops the run
up() {
    for _ in $(seq 100); do
        curl -fs --noproxy '*' -m 1 -o /dev/null "$1" && return
        sleep 0.2
    done
    echo "$1 did not come up" >&2
    exit 1
}

export REDIS_URL=redis://localhost:6380/0

(cd "$root/gateway" && go build -o "$work/gateway" ./cmd/gateway && go build -o "$work/loadtest" ./cmd/loadtest)
(cd "$root/server" && PATH="$HOME/.cargo/bin:$PATH" cargo build -q --release -p catan-server)

$others redis-server --port 6380 --save '' --appendonly no > /dev/null 2>&1 &
redis_pid=$!

backend_pid=""
# start_backend python|rust THREADS [extra settings...]: the server on CPUs 0..THREADS-1.
# Python gets one uvicorn worker per thread; Rust one process with that many tokio threads.
start_backend() {
    local server="$1" threads="$2"
    shift 2
    local cpus="0-$((threads - 1))"
    if [[ "$server" == rust ]]; then
        (cd "$root/backend" && exec env PORT=8100 RUST_LOG=error TOKIO_WORKER_THREADS="$threads" "$@" taskset -c "$cpus" "$rust") > "$work/backend.log" 2>&1 &
    else
        (cd "$root/backend" && exec taskset -c "$cpus" "$venv/uvicorn" app.main:app --port 8100 --workers "$threads" --log-level critical "$@") &
    fi
    backend_pid=$!
    up http://localhost:8100/health
}
stop_backend() {
    kill "$backend_pid" 2>/dev/null
    wait "$backend_pid" 2>/dev/null
}
start_gateway() {
    PORT="$1" BACKEND_URL=http://localhost:8100 $others "$work/gateway" 2> /dev/null &
    gateway_pid=$!
    up "http://localhost:$1/health"
}
usage() {
    awk '/VmRSS/ { printf "rss=%.0fMB ", $2 / 1024 }' "/proc/$1/status"
    awk '{ printf "cpu=%.1fs\n", ($14 + $15) / 100 }' "/proc/$1/stat"
}
# Memory of a server with all its workers, after a run
tree_rss() {
    local pids
    pids="$(ps -o pid= --ppid "$1"; echo "$1")"
    # shellcheck disable=SC2086
    ps -o rss= -p $(echo $pids | tr ' ' ',') | awk '{ sum += $1 } END { printf "memory=%.0fMB\n", sum / 1024 }'
}
throughput() {
    timeout 120 $others "$venv/python" "$root/benchmarks/throughput.py" --clients 6 --seconds "${SECONDS_PER_RUN:-20}" "$@" || echo "$* did not finish"
}
trap 'kill $redis_pid 2>/dev/null' EXIT
header() { echo "# CPU: $(grep -c ^processor /proc/cpuinfo) threads, $(awk '/MemTotal/ { printf "%.0f GB", $2 / 1048576 }' /proc/meminfo), $(date -I)"; }

if wants fanout; then
    {
        header
        start_backend rust 4
        for spec in "400 1" "4000 0.25" "4000 1" "10000 0.25" "4000 4"; do
            read -r players rate <<< "$spec"

            echo "## python-socketio players=$players rate=$rate/room/s"
            (cd "$root/benchmarks" && exec "$SIO_VENV/bin/uvicorn" socketio_baseline:app --port 8090 --log-level critical) &
            pid=$!
            until curl -fs --noproxy '*' -m 1 -o /dev/null 'http://localhost:8090/socket.io/?EIO=4&transport=polling'; do sleep 0.2; done
            "$work/loadtest" -redis redis://127.0.0.1:6380/0 -players "$players" -rate "$rate" \
                -socketio 'ws://127.0.0.1:8090/socket.io/?EIO=4&transport=websocket' | tail -1
            usage "$pid"
            kill "$pid"; wait "$pid" 2>/dev/null

            echo "## gateway players=$players rate=$rate/room/s"
            start_gateway 8180
            "$work/loadtest" -api http://127.0.0.1:8100 -ws ws://127.0.0.1:8180/ws -redis redis://127.0.0.1:6380/0 \
                -players "$players" -rate "$rate" | tail -1
            usage "$gateway_pid"
            kill "$gateway_pid"; wait "$gateway_pid" 2>/dev/null
        done
        stop_backend
    } 2>&1 | tee "$results/fanout.txt"
fi

if wants throughput; then
    {
        header
        start_gateway 8180
        for server in ${SERVERS:-python rust}; do
            for threads in ${THREADS:-1 2 4 8}; do
                echo "## $server threads=$threads"
                start_backend "$server" "$threads"
                for rooms in ${ROOMS:-100 400 1600}; do
                    throughput --rooms "$rooms"
                done
                tree_rss "$backend_pid"
                stop_backend
            done
        done
        kill "$gateway_pid"; wait "$gateway_pid" 2>/dev/null
    } 2>&1 | tee "$results/throughput.txt"
fi

# Past the limit of one hardware thread (Rust: about 2,800 actions/s, Python: about 185),
# with the server queueing everything, refusing at once, or waiting a short while first.
if wants overload; then
    {
        header
        start_gateway 8180
        for spec in "0 0" "64 0" "64 200" "256 1000"; do
            read -r cap wait <<< "$spec"
            for rooms in ${OVERLOAD_ROOMS:-1600 3200}; do
                echo "## rust threads=1 MAX_IN_FLIGHT=$cap ADMISSION_WAIT_MS=$wait rooms=$rooms"
                start_backend rust 1 MAX_IN_FLIGHT="$cap" ADMISSION_WAIT_MS="$wait"
                throughput --rooms "$rooms"
                stop_backend
                # Requests that failed with 500 because a Redis reply came later than 500 ms
                echo "redis_timeouts=$(grep -c 'timed out' "$work/backend.log")"
            done
        done
        for limit in none 8; do
            echo "## python threads=1 limit-concurrency=$limit"
            if [[ "$limit" == none ]]; then start_backend python 1; else start_backend python 1 --limit-concurrency "$limit"; fi
            throughput --rooms "${PYTHON_OVERLOAD_ROOMS:-160}"
            stop_backend
        done
        kill "$gateway_pid"; wait "$gateway_pid" 2>/dev/null
    } 2>&1 | tee "$results/overload.txt"
fi

if wants two_gateways; then
    {
        header
        start_backend rust 4
        start_gateway 8180
        first=$gateway_pid
        start_gateway 8181
        echo "## two gateways, players of each room split between them"
        throughput --rooms 200 --ws ws://localhost:8180/ws,ws://localhost:8181/ws
        kill "$first" "$gateway_pid"
        stop_backend
    } 2>&1 | tee "$results/two_gateways.txt"
fi
