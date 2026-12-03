# server: the game's rules in Rust

The rules of `backend/app/models/game.py`, rewritten in Rust as the first step of
moving the backend there. Nothing runs on them yet: the FastAPI backend still serves
every game. The next step is an HTTP server on top of this crate with the same API,
Redis keys and event stream, so the gateway, the bots and the frontend do not change.

| Crate | What |
| --- | --- |
| `rules/` (`catan-rules`) | The rules, the saved state, the views each seat gets, game records |
| `rules-py/` (`catan_rules` for Python) | Bindings for the differential test |

## Why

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
(self-play through JSON at every step, time-outs, record replay, topology) and a short
differential run.
