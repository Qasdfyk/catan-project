# server: the game server in Rust

The game server rewritten in Rust: the rules of `backend/app/models/game.py` and the
rooms of `backend/app/services/room_service.py`. It keeps the FastAPI backend's contract,
so the gateway, the bots, the frontend and the end-to-end test work with either: the same
HTTP API, the same Redis keys, the same `catan:events` stream and the same record files.

    SERVER=rust scripts/dev.sh

It is the default game server of `scripts/dev.sh` and docker compose. The FastAPI app in
`backend/` stays in the repository as the reference: the differential test runs the rules
against it, and the integration tests run against both servers (`SERVER=python
scripts/dev.sh` still starts it). Measured side by side in
[docs/benchmarks.md](../docs/benchmarks.md).

| Crate | What |
| --- | --- |
| `rules/` (`catan-rules`) | The rules, the saved state, the views each seat gets, game records |
| `app/` (`catan-server`) | The HTTP server: rooms, sessions, the room lock, the turn timer, records on disk |
| `rules-py/` (`catan_rules` for Python) | Bindings for the differential test |
| `rules-wasm/` (`catan-rules-wasm`) | The rules in a browser: a table without a server, for the game against bots on [the analysis engine's site](https://qasdfyk.github.io/catan-analysis-engine/) |

## The server

axum on tokio, with one multiplexed Redis connection (`redis::aio::ConnectionManager`)
shared by every request.

| File | What |
| --- | --- |
| `app/src/api.rs` | Routes, JSON bodies, FastAPI-shaped errors, the internal key |
| `app/src/rooms.rs` | Lobby, actions, rematch, turn timer, the commit path |
| `app/src/room.rs` | The stored room and the views built from it, settings checks |
| `app/src/store.rs` | Every Redis key and stream, the room lock |
| `app/src/records.rs` | Record header and result, files on disk, anonymous copies |
| `app/src/hooks.rs` | Test hooks (clock, dice, first player, broken disk), off unless `CATAN_TEST_HOOKS=1` |

A change to a room goes the same way as in Python: take the room lock (`SET NX PX` with
a random token, released by a Lua script that checks the token), load the room and the
game, check the session token, apply, then commit: a new room version, the turn
deadline, the state with its record events in one `MULTI`, the record file when the game
ends, and one event on the stream. Two things differ on purpose:

- **Each request's work runs in a task of its own** (`tokio::spawn`). When a client hangs
  up, axum drops the handler's future at whatever `.await` it is in. Run inside the
  handler, a commit could stop between saving the state and publishing the event, and the
  lock would stay taken until it expires. A spawned task always runs to the end.
- **Admission control** (`app/src/admission.rs`): at most `MAX_IN_FLIGHT` requests
  (256) are worked on at once; one more waits for a slot up to `ADMISSION_WAIT_MS`
  (1,000 ms), in arrival order, and then gets 503 "The server is busy, try again." The
  FastAPI app has no such limit. Why a wait and not a refusal at once, and why these
  numbers: [docs/benchmarks.md](../docs/benchmarks.md), "Overload".
- **A lock that expired before it was released is logged, not turned into a 503.** The
  work under it is already saved; reporting a failure would make the client retry an
  action that happened.

### The same behaviour, checked

The integration tests in `backend/tests/integration` (136 of them: lobby, bots, rematch,
turn timer, records, the human dataset) talk to the server only over HTTP and Redis, so
they run against both:

    backend/.venv/bin/python -m pytest backend/tests/integration
    CATAN_SERVER=rust backend/.venv/bin/python -m pytest backend/tests/integration

Against Rust each test starts its own `catan-server` with fresh record directories. What
the Python tests did by swapping functions inside the process (a fixed clock, fixed dice,
a disk that fails), the Rust server reads from Redis keys under `test:hooks:` when
`CATAN_TEST_HOOKS=1` (`app/src/hooks.rs`). Games the Rust server records are replayed by
Python's `game_record.replay`, and every state it saves is loaded by Python's serializer,
so the two implementations check each other's files too.

## Why Rust for the rules

A profile of one action in the backend, without Redis (3,700 actions of random games):
about 2.4 ms of CPU, 80% of it the rules and the legal moves of every seat. Corners
and sides are objects hashed on every lookup (5 million `get_canonical` calls).
Here they are small indices into fixed tables, and refusals are an enum that costs
nothing until it is printed, because the legal-move lists try every corner and most
of them fail.

## The same game, checked

The Rust rules repeat game.py's checks in the same order, so a refused action gives
the same message, and they write the same JSON state and the same game-record events.
`difftest.py` runs both in one Python process and compares, after every action, the
state, the events, the public view and every seat's private view. It also loads
Python's state into Rust and checks that writing it back changes nothing.

    scripts/pymodule.sh                                   # builds the module into target/py
    backend/.venv/bin/python server/difftest.py --games 50 --records DIR

What it plays:

- **records**: every saved game (`backend/records` and each `--records` directory),
  event by event;
- **random games**: game.py's random player, with house rules drawn at random, plus
  probes: random actions with random arguments, most of them illegal and some
  malformed, which both must refuse with the same message; some turns time out and
  are finished by `auto_finish_turn`; every other game fills a hand until the bank
  runs short.

`scripts/mutants.py` tests the test: it plants one bug at a time in a copy of the
crate and checks that difftest.py notices. Two of the 14 get through. One is in a
branch random play almost never reaches: the friendly robber protecting every hex but
the one it stands on. The other is a change no game can show at all.

## Against the C++ rules

The analysis engine ([catan-analysis-engine](https://github.com/Qasdfyk/catan-analysis-engine))
has a third implementation of the rules, in C++. `difftest_cpp.py` runs the Rust rules
against it in one process (the engine's `cae_py` module). game.py is not in the loop, so a
step costs microseconds instead of milliseconds: games are made and played inside Rust by
a seeded random player (`rules-py/src/engine.rs`, the same moves as `random_player.py`), and
Python only compares the whole state and the legal moves in the engine's form after every
step, and sends probes both must refuse. Games run in parallel processes.

    (cd ../catan-analysis-engine && cmake --preset python && cmake --build --preset python)
    scripts/pymodule.sh
    backend/.venv/bin/python server/difftest_cpp.py --games 100000

`scripts/mutants.py --cpp` runs the planted bugs against this test instead, 3,000 games
each. It catches 9 of the 13 it can reach (the mutant in `views.rs` is out of reach,
since it compares no views). Of the four it misses, two say what it is not: the C++
engine replays records, so it reports only whether an action is refused, not the
message (a discard of -1 cards still fails, with another message), and it never reads a
client's malformed JSON (a non-boolean answer to a trade). The other two are the ones
difftest.py misses as well. The two tests cover each other's gaps, so check.sh runs both.

A full run, 30,000 games (18.6 million steps, 6.2 million probes), took 12 minutes on
16 processes of the machine in [docs/benchmarks.md](../docs/benchmarks.md), with no
differences.

## Speed

`rules/examples/pipeline.rs` and `bench_pipeline.py` do what the server does for one
action, without Redis: load the saved state, apply the action, save the state, and
build the views it sends, for every event of the same game records.

    cargo run --release --example pipeline -- ~/dev/catan/records/levels2
    backend/.venv/bin/python server/bench_pipeline.py ~/dev/catan/records/levels2

On 40 recorded 4-player games (17,866 actions, one core of the machine in
[docs/benchmarks.md](../docs/benchmarks.md)):

| | Per action | Actions/s |
| --- | --- | --- |
| Python (game.py, serializer.py, views.py) | 2,249 us | 445 |
| Rust | 65 us | 15,500 |

In Rust the parts are: loading the state 25 us, the rule itself 1.4 us, saving 15 us,
the views 21 us. Nearly all of it is JSON. A first version of the views built a
`serde_json::Value` tree and copied fields out of it, which took 279 us, more than
everything else together; the views are now structs that serde writes straight to text.

## Checks

`scripts/check.sh` runs `cargo fmt --check`, `cargo clippy -D warnings`, the Rust tests
(self-play through JSON at every step, time-outs, record replay, topology, settings and
record files), a short differential run against game.py and, when the engine's module is
built next to this repository, against the C++ rules, the integration tests against the
Rust server, and with `--e2e` a whole game in a browser.
