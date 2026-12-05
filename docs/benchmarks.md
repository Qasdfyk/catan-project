# Benchmarks

Everything here comes from `benchmarks/run.sh`, and the raw output is in
[`benchmarks/results/`](../benchmarks/results). All processes, the load generators included,
shared one WSL2 machine with 16 threads and 16 GB of memory, so these numbers show ratios and
limits on this machine, not production capacity.

For scale: a room of 4 players doing one action every 5 seconds produces 0.2 actions per
second and 0.8 messages per second.

## Fan-out: Go gateway and python-socketio

Measured on 2026-11-07, with the FastAPI app as the game server. The game server only
answers the session check of each connection here, so the result does not depend on it.

`gateway/cmd/loadtest` adds 7.7 kB room events to Redis and times their delivery to
rooms of 4. `benchmarks/socketio_baseline.py` does the same job with python-socketio in one
process, and sends each client its own message, as the gateway does.

| Connections | Messages/s | python-socketio | Go gateway |
| --- | --- | --- | --- |
| 400 | 400 | p50 1.3 ms, p99 2.5 ms | p50 0.9 ms, p99 1.7 ms |
| 4,000 | 1,000 | p50 1.3 ms, p99 2.5 ms | p50 0.8 ms, p99 1.8 ms |
| 4,000 | 4,000 | p50 1.0 ms, p99 24.4 ms | p50 0.6 ms, p99 1.3 ms |
| 10,000 | 2,500 | p50 1.1 ms, p99 7.0 ms | p50 0.7 ms, p99 1.3 ms |
| 4,000 | 16,000 requested | 8% delivered in the window, p50 1,022 ms | all delivered at about 11,800/s, p50 0.7 ms, p99 2.5 ms |

What this shows, and what it does not:

- **At the size of a real game there is no meaningful difference.** python-socketio is fine
  for this project until thousands of connections.
- The clear result is the limit: python-socketio falls behind somewhere between 4,000 and
  16,000 messages per second, while the gateway delivered everything the generator could send.
- Below that limit the gateway has a steadier tail. The p99 of python-socketio moves a lot
  between runs: 24 and 7 ms here, 54 and 104 ms for the same two rows in an earlier run. The
  p99 of the gateway stayed at 1.3–1.4 ms.
- Memory and CPU are **not** better in these runs (240–590 MB for both). The gateway's numbers
  include real sessions, with two backend calls per connection, while the baseline has no
  authentication. The comparison is not fine enough to claim a difference either way.
- The other reason for the gateway is design, not speed: it lets backend workers scale
  without sticky sessions, as the next section shows.

## Whole stack: the Rust server against the FastAPI app

`benchmarks/throughput.py` plays real rooms of 2 through the gateway. One action counts when
every player in the room has received the new state. Each room asks for 5 actions per second,
so 100, 400 and 1,600 rooms ask for 500, 2,000 and 8,000 actions per second. The game server
runs on CPUs 0..n-1 (`taskset`); Redis, the gateway and six load-generator processes share
CPUs 8-15. Python gets one uvicorn worker per thread, Rust one process with that many tokio
threads. Measured on 2026-12-03.

The load generator counts what goes wrong instead of dropping it: an action refused with an
error is `refused`, one with no new state after 5 seconds is `late`, and a room whose game
never started is a failed room. Like the browser, a player whose connection the gateway
closes reconnects after 0.5, 1, 2 and 4 seconds. An earlier version of the generator left
late actions out of the latencies, which made an overloaded server look faster than it was:
its table showed a lower p50 at 800 rooms than at 100.

| Threads | Python: best actions/s | Python at 1,600 rooms | Rust: best actions/s | Rust at 1,600 rooms |
| --- | --- | --- | --- | --- |
| 1 | 299 | 70/s, 875 of 1,600 rooms failed | 2,513 | p50 588 ms, p99 829 ms, none failed |
| 2 | 458 | 162/s, 768 failed | 3,411 | p50 437 ms, p99 600 ms |
| 4 | 617 | 327/s, 657 failed | 4,188 | p50 358 ms, p99 467 ms |
| 8 | 918 | 510/s, 233 failed | 4,037, the load generator's limit | p50 370 ms, p99 462 ms |

At 400 rooms (2,000 actions/s asked) one Rust thread delivers 1,944 actions/s with p50 5.4 ms
and p99 76 ms; Python reaches 918/s with 8 workers, at p50 381 ms.

What this shows:

- **One Rust thread does the work of more than eight Python workers**: 2,513 actions/s
  against 918. Per thread the ratio is about 8×, not the 35× of the rules alone
  ([server/README.md](../server/README.md), "Speed"): what is left is Redis round trips,
  HTTP and the gateway, which a faster language does not remove.
- **Past 4 threads the server is no longer the limit.** At 8 threads the six load-generator
  processes ran at 80–100% CPU each while the server used 2.3 cores; the measurement ends
  where the generator does.
- **Python past its limit fails rooms**, not just actions: refusals from the room lock (503
  after 5 s of waiting), late actions and broken connections add up until a room never gets
  its game started.
- **Memory.** The resident memory of the whole server after its runs: Python 76 MB with one
  worker, growing by about 70 MB per worker to 574 MB with 8; Rust 50–115 MB at any thread
  count, most of it buffers kept from the busiest run.

## Overload: queue, refuse, or wait a little

What should a server do when asked for more than it can do? One Rust thread (about 2,700
actions/s) was asked for twice that (1,100 rooms) and about six times that (3,200 rooms),
with four policies set by `MAX_IN_FLIGHT` and `ADMISSION_WAIT_MS`
([server/app/src/admission.rs](../server/app/src/admission.rs)). `benchmarks/run.sh overload`
repeats it; the raw output is in `benchmarks/results/overload.txt`.

| Policy | 1,100 rooms | 3,200 rooms |
| --- | --- | --- |
| No cap: everything queues | 2,876/s, p50 359 ms, p99 602 ms, nothing refused | 2,256/s, p50 1,244 ms, p99 1,648 ms, 17 requests failed with 500 |
| 64 at once, refuse the rest at once | 2,597/s, p50 16 ms, p99 46 ms, 23,419 refused, 71 rooms failed | 1,887/s, p50 41 ms, 72,589 refused, 1,565 rooms failed |
| 64 at once, wait up to 200 ms | 2,614/s, p50 224 ms, p99 270 ms, 31,247 refused, 17 rooms failed | 1,555/s, p50 264 ms, 69,387 refused, 1,391 rooms failed |
| **256 at once, wait up to 1 s (default)** | 2,606/s, p50 395 ms, p99 604 ms, nothing refused | 2,052/s, p50 1,065 ms, p99 1,247 ms, 7,357 refused, 32 rooms failed, no 500 |

The FastAPI app, with one worker at about twice its load (80 rooms): 272/s at p50 270 ms
with no cap; with `uvicorn --limit-concurrency 8`, which refuses at once, 129/s at p50
9.7 ms, with 626 refusals and 26 failed rooms.

What this shows:

- **Players here wait for their own action, so the queue cannot grow without end.** Each
  room has at most one action in flight, so the queue holds at most one request per room,
  and the time in it is about rooms ÷ throughput (Little's law): 1,100 ÷ 2,876 ≈ 0.38 s,
  close to the measured p50. At twice the load "no cap" is slow, but nothing breaks.
- **Refusing at once keeps the admitted requests fast and fails the players.** p50 drops to
  16 ms, but a quarter of all attempts are refused, and when many players connect at once
  their session requests are refused too: the gateway closes such a connection, and some
  rooms never start. Each refusal also costs work, so throughput fell.
- **The 500s are the real danger.** At six times the load the single tokio thread was so far
  behind that Redis replies waited longer than redis-rs's 500 ms response timeout. A request
  that times out after its commit was sent reports a failure for an action that happened.
  Capping the work in flight keeps the thread able to read its replies in time.
- **The default keeps both:** with up to 256 requests at work and up to 1 s of waiting for a
  slot, twice the load looks like no cap at all, and six times the load is refused in part
  instead of timing out. A short wait instead of an instant refusal also lets a burst of
  connections through, which clears in a few milliseconds.

## Two gateways

Run with the two players of each room connected to different gateways, so each event had to
reach a client through the other instance:

| Rooms | Result |
| --- | --- |
| 200, Rust server on 4 threads | 981 actions/s (all that was asked), p50 5.0 ms, p99 11.5 ms, no failed rooms, no refused actions |

This confirms that the path works across instances. With the FastAPI app and 4 workers the
same run gave 483 actions/s at p50 371 ms (2026-11-07), with the machine at its limit.

## Redis Streams

Room events moved from pub/sub to a Redis stream (see the [design notes](design.md)), with
the FastAPI app as the game server. The
event-path part of `benchmarks/run.sh` (gateway fan-out, and throughput.py through one
gateway) ran twice on the code before and twice after, alternating, on the machine above on
2026-11-07. Each cell shows both runs.

| Measurement | Pub/sub | Stream |
| --- | --- | --- |
| Fan-out, 400 connections, 400 messages/s | p50 0.6 / 0.6 ms, p99 1.1 / 0.9 ms | p50 0.6 / 0.5 ms, p99 1.3 / 1.0 ms |
| Fan-out, 4,000 connections, 4,000 messages/s | p50 0.4 / 0.4 ms, p99 0.8 / 2.2 ms | p50 0.5 / 0.4 ms, p99 1.0 / 0.8 ms |
| Fan-out, 4,000 connections, 16,000/s requested | 55,801 / 57,557 events, p99 1.3 / 0.9 ms | 52,692 / 57,674 events, p99 1.7 / 1.0 ms |
| 4 workers, 100 rooms | 495 / 495 actions/s, p50 5.3 / 7.3 ms | 496 / 495 actions/s, p50 7.6 / 5.3 ms |
| 4 workers, 400 rooms | 830 / 830 actions/s, p50 440 / 436 ms | 815 / 820 actions/s, p50 448 / 448 ms |
| 8 workers, 400 rooms | 992 / 1,143 actions/s | 1,073 / 1,178 actions/s |

The differences are within the spread between runs, so the stream costs nothing measurable.
A first version that called `XINFO STREAM` after every read to look for trimmed events did
cost a lot: 561 actions/s instead of 830 with 4 workers, and a fan-out p50 of 1.2 ms at the
top rate: one more round trip per batch, and its reply carries the first and last events
in full. Checking only after a full batch removed that.

## Measured once, not part of the script

- 600 idle bots in one process took 28 MB of memory on top of 9 MB at rest.

## Bot tournament

`benchmarks/tournament.sh <name> [flags]` starts its own Redis, backend and gateway and runs
`gateway/cmd/tournament`, which plays whole games between bot levels with no bots service:
it opens each room through the REST API and runs every seat in one process. The levels move
one seat per game, so no level always plays first. The report, with the win rate of each
level and seat and a 95% Wilson interval, goes to `benchmarks/results/tournament_<name>.txt`.
`-record file.jsonl` also appends every decision and result as training data, and
`-records DIR` saves the full [game record](game-record.md) of every finished game. The level
`zoo` seats a different [zoo bot](bot-zoo.md) every game; its results are in that document.

    benchmarks/tournament.sh easy_vs_medium -games 400 -parallel 64 -levels easy,medium,medium,medium

Bots wait 100 ms before each move, because the gateway takes 10 messages a second per
connection and a faster bot gets refused. A game then takes about 40 seconds, and 64 games at
once finish about one game a second on the machine above.

Baseline from 400 games per line, measured on 2026-11-05:

| Table | Result |
| --- | --- |
| 4 × medium | each seat wins 23.5–26.5%, so the seat order gives no edge |
| easy against 3 × medium | easy wins 10.2% (95% CI 7.6–13.6%), against a fair share of 25% |

Games took 96–99 turns and about 41 seconds each. The full reports are in
`benchmarks/results/tournament_medium_x4.txt` and `tournament_easy_vs_medium.txt`.

### Hard level

Hard plays medium's moves where it has nothing better, and adds five heuristics, each on its
own switch in the `style` struct of `gateway/internal/bot/strategy.go`:

- `planner`: picks a goal for the next turns (city, settlement with the roads to it, or a
  development card) by its value over the turns it takes to collect, saves for it instead of
  spending on anything affordable, trades spare cards with the bank toward it, discards what
  the goal does not need and spends down to the discard limit before ending a turn.
- `spots`: rates corners by pips weighted by how rare each resource is on the board, new
  resources and usable ports, less for what the bot already collects (so the second
  settlement complements the first), and builds roads toward the best free corner up to three
  roads away.
- `leader`: puts the robber on the tile that costs the leaders most, never its own, and
  steals from the leader.
- `offers`: proposes 1:1 trades to players for a card the goal needs (at most two offers a
  turn), waits for every answer, confirms the first player to accept or withdraws the offer
  (after 5 seconds without answers too). It declines offers from the leader or from someone
  two points from winning, and accepts only those that bring its own goal closer.
- `longestRoad`: builds roads that lengthen its longest road when two roads or fewer would
  take the Longest Road.

Knights are played to free its own tile and to take the Largest Army; Monopoly names the
resource the others hold most of, which is what is neither in the bank nor in its hand.

Measured on 2026-11-05, one hard against three medium, switching the heuristics on one after
the other (200 games per line, the last 400):

| Hard plays with | Hard wins | 95% CI |
| --- | --- | --- |
| nothing (a copy of medium) | ≈25% | from 4 × medium |
| `planner` | 39.5% | 33.0–46.4% |
| + `spots` | 50.0% | 43.1–56.9% |
| + `leader` | 48.0% | 41.2–54.9% |
| + `offers` | 77.0% | 70.7–82.3% |
| + `longestRoad` (all, 400 games) | 71.5% | 66.9–75.7% |

Most of the gain comes from saving for a goal, better spots and trading with players. Medium
accepts any offer that is not worse for it in card count while it keeps one card of what it
gives, so 1:1 offers usually go through; that part of the gain is against medium in
particular. The robber and the Longest Road add nothing measurable at this sample size.

| Table | Result |
| --- | --- |
| hard against 3 × medium | hard wins 71.5% (95% CI 66.9–75.7%), 0.9 refused moves per game |
| 4 × hard | each seat wins 22.0–28.5%, no game timed out, 4.2 refused moves per game |

Hard games are shorter (72 turns against 96), but with four hard bots a game takes about
73 seconds, as offers wait for every answer. Most refused moves at a table of hard bots are
answers or withdrawals that arrive just after the offer closed. The full reports are in
`benchmarks/results/tournament_hard_vs_medium.txt` and `tournament_hard_x4.txt`.

### All four levels at one table

One easy, medium, hard and expert at each table, the seats rotating one place per game, 40
games (2026-12-01, seed 7). The analyzer reviews these games to check that its accuracy score
orders the levels as their results do (catan-analysis-engine's `docs/accuracy.md`).

| Level | Wins | Win | 95% CI |
| --- | --- | --- | --- |
| easy | 2 | 5.0% | 1.4–16.5% |
| medium | 0 | 0.0% | 0.0–8.8% |
| hard | 15 | 37.5% | 24.2–53.0% |
| expert | 23 | 57.5% | 42.2–71.5% |

A game takes 65 turns and 71 seconds on average. The full report is in
`benchmarks/results/tournament_levels2.txt`.
