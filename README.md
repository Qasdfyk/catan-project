# Catan

**The board game for 2–4 players in the browser, built like a real-time service.** Play with friends over an invite link or against bots at four levels, the strongest of which searches its moves in a C++ engine. The rules live in one Rust service; a Go gateway holds the WebSockets; Redis keeps the state and streams the events.

![Rust](https://img.shields.io/badge/Rust-axum%20%2B%20tokio-000000?logo=rust&logoColor=white)
![Go](https://img.shields.io/badge/Go-gateway%20%26%20bots-00ADD8?logo=go&logoColor=white)
![TypeScript](https://img.shields.io/badge/TypeScript-React%20%2B%20SVG-3178C6?logo=typescript&logoColor=white)
![Redis](https://img.shields.io/badge/Redis-state%20%26%20streams-DC382D?logo=redis&logoColor=white)
![Python](https://img.shields.io/badge/Python-reference%20%26%20tests-3776AB?logo=python&logoColor=white)
![License: MIT](https://img.shields.io/badge/license-MIT-green)

![A game in progress](docs/images/game.png)

## Highlights

- **The whole base game:** setup, dice, building, the robber, development cards, bank, port and player trade, Longest Road, Largest Army, chat.
- **Stateless rules service in Rust:** every action is load, validate, save and publish under a per-room Redis lock, so processes scale without sticky sessions. One thread serves 2,513 actions/s through the whole stack, where the FastAPI app it replaced reached 918 with 8 workers.
- **Rewritten without a big bang:** the Rust server keeps the old server's contract, so nothing else changed. The rules are checked move by move against the old Python rules and the C++ analysis engine, the rooms by the same integration tests run against both servers.
- **Overload ends in a clear answer, not an error:** a cap on the work in flight with a short wait for a slot keeps twice the capacity slow but working, and six times the capacity refused in part with 503 instead of failing with timeouts.
- **Go gateway that knows no rules:** p99 of 1.3 ms fanning out 4,000 messages/s to 4,000 connections, where python-socketio reached 24.4 ms.
- **Nothing lost on a dropped connection:** room events and bot seats go through Redis Streams; the gateway resumes from the last event it delivered, and bot seats survive restarts and crashes.
- **Bots measured, not guessed:** in 400-game tournaments a hard bot wins 71.5% against three medium bots, where a fair share is 25%.
- **Tested at every level:** unit and integration tests with a 90% coverage gate, random full games that check the rules after every action, and a Playwright game in real browser tabs against hard bots.

All numbers come from [docs/benchmarks.md](docs/benchmarks.md); the trade-offs are in [docs/design.md](docs/design.md).

## The game

The host can change the rules in the lobby: points to win (6–15), the hand limit on a 7,
the desert in the centre and a friendly robber that spares players with 2 points or fewer.
One click sets the rules we recommend for two players. The server checks every setting,
and they cannot change once the game has started.

<img src="docs/images/lobby.png" alt="The lobby with the rules recommended for two players" width="360">

A turn can have a time limit of 60 to 180 seconds, shown as a countdown to everyone. When it
runs out, the server makes the moves the rules require (rolling, discarding, moving the robber)
and passes the turn. After a game the host can start a rematch, which moves every player to a
new room with the same seats and rules.

Bots play at three levels, chosen by the host for each bot, and a fourth that searches. In 400 games against three medium
bots an easy bot won 10% of the time and a hard bot 71.5%
([docs/benchmarks.md](docs/benchmarks.md#bot-tournament)). The hard bot saves for a goal,
plans its roads toward the best free spot and offers trades to the other players; an offer
nobody took it does not repeat for three turns.
A fourth level, expert, is the hard bot with a search on top: for each decision it plays the
game out many times from every move it could make, with the other hands drawn from what its
seat has seen, and picks the move that won most. The search runs in
[catan-analysis-engine](https://github.com/Qasdfyk/catan-analysis-engine) (C++); without it
installed, expert plays as hard ([docs/design.md](docs/design.md#bots-are-ordinary-clients)).
For tournaments there is also a zoo of hard bots with sixteen styles (what they build toward,
how they trade) and every weight shaken per game, to produce varied games for the analysis
engine ([docs/bot-zoo.md](docs/bot-zoo.md)).
If a player leaves, anyone can hand their seat to a bot, and they can take it back by name.

After each roll the board lights up the tiles that produced and shows who got how many cards.
The hand, the actions with their prices and the turn button share the lower bar. What the game asks
of you (an offer, a discard, whom to rob) pops up over the board. The side panel keeps a histogram
of the dice totals and a log in the players' colours.
Shortcuts in the game: `R` rolls, `E` ends the turn, `Esc` leaves build mode.

## Running

With Docker:

```bash
docker compose up --build
```

The game is at <http://localhost:3000>. Create a room and open the invite link in another
tab or browser. Set `INTERNAL_API_KEY` in the environment outside of local play.

Without Docker you need Rust (`rustup`), Python 3.12, Go, Node and `redis-server`:

```bash
cd backend && python -m venv .venv && .venv/bin/pip install -r requirements-dev.txt
```

```bash
cd frontend && npm ci
```

```bash
scripts/dev.sh
```

The game is then at <http://localhost:5173>, and `Ctrl+C` stops everything.

## Architecture

```
browser ── /api ──▶ Rust server (rules, rooms) ──▶ Redis (state, lock, stream)
   └────── /ws ───▶ Go gateway (connections) ◀── room events ──┘
                       ▲ └── actions over HTTP ──▶ Rust server
    Go bots ── /ws ────┘
```

- **server/** (Rust, axum and tokio) decides everything. Each change runs load, validate,
  save and append to the event stream under a per-room Redis lock, so any number of
  processes can serve a room ([server/README.md](server/README.md)).
- **gateway/** (Go) holds the WebSocket connections and room membership. It forwards actions
  and fans out events, giving each seat only its own private state. It knows no game rules.
- **gateway/cmd/bots** (Go) runs one goroutine per bot. A bot is an ordinary client that picks
  from the moves the server calls legal, so it repeats no rule. Seats come from a Redis
  stream with a consumer group, so several instances can share them and seats are resumed
  after a restart.
- **frontend/** (React, TypeScript, SVG) renders the state and the legal moves it receives.
- **backend/** (Python, FastAPI) is the game server this one replaced, kept with the same
  API, Redis keys and record files as the reference the tests compare against: the rules
  move by move, the rooms by running its integration tests against both servers.
  `SERVER=python scripts/dev.sh` still starts it.

Each seat has a secret token, kept in `sessionStorage`, so every tab is a separate player.
The token is checked on every action. Other players only ever see seat numbers and card
counts. A player whose seat is not connected can return by entering the same name.

The gateway also handles what needs no rules: chat with history, a limit of 10 messages per
second per connection, and counters at `/metrics` in the Prometheus format.

### Why Go is the gateway and the bots

Go holds the connections, because that part has to survive a few slow clients and
lets backend workers scale without sticky sessions. Bots are many idle connections, which
goroutines handle cheaply.

At the size of a friends' game Go changes nothing you could notice. The measured difference
starts at thousands of messages per second, with the numbers below from
[docs/benchmarks.md](docs/benchmarks.md):

| Measured on one 16-thread machine | Result |
| --- | --- |
| Whole stack, one thread of the Rust server | 2,513 actions/s; the FastAPI app: 299 with one worker, 918 with 8 |
| Action to all players at 2,000 actions/s, one Rust thread | p50 5.4 ms, p99 76 ms |
| Fan-out at 4,000 messages/s, 4,000 connections | p99 1.3 ms, python-socketio 24.4 ms |
| Fan-out at the load generator's limit, 4,000 connections | about 11,800 messages/s, all delivered; python-socketio delivered 8% |
| Rooms split between two gateways | 981 actions/s (all that was asked), no failed rooms |

The trade-offs and known limits are in [docs/design.md](docs/design.md).

Every game can be described by a [game record](docs/game-record.md): one JSON document with the
board, each action and the outcome of each chance, from which the rules engine replays the game
exactly. It is the input of the [analysis engine](https://github.com/Qasdfyk/catan-analysis-engine).
The platform records every game and offers the file for download when it ends.
When every person at the table ticks *Share this game for research* in the lobby, an anonymous
copy also goes into a separate [human games dataset](docs/human-records.md), used only to
measure the analysis engine on human play. The terms are at `/terms`.

## Tests

```bash
cd backend && .venv/bin/ruff check . && .venv/bin/python -m pytest --cov=app
```

```bash
cd server && cargo clippy --workspace --all-targets && cargo test --release -p catan-rules -p catan-server
```

```bash
cd gateway && go test -race ./...
```

```bash
cd frontend && npm test && npm run lint && npm run build
```

`scripts/check.sh` runs all of these, and `scripts/check.sh --e2e` then also plays a game in a
browser against 3 hard bots. It replaces CI, so it runs before every merge.

Integration tests need Redis on `localhost:6379`; `CATAN_SERVER=rust` runs them against the
Rust server. `tests/simulation` plays whole
random games through serialization and checks the rules after every action.

`e2e/play.mjs` plays a full game in real browser tabs against a running stack, by clicking
the UI, and checks the lobby, errors and returning by name on the way:

```bash
cd e2e && npm ci && npx playwright install chromium
```

```bash
BASE_URL=http://localhost:5173 PLAYERS=2 BOTS=0 npm test
```

`BOTS` adds bots to the room, `BOT_LEVEL` sets their level, and `PLAYERS` sets the number of
tabs. A game takes several minutes, because the tabs play by clicking, with a simple strategy.

## The review

[catan-analysis-engine](https://github.com/Qasdfyk/catan-analysis-engine) reviews finished games from this one, in the spirit of a chess game review: a grade for every decision, the better move and how the chances of winning changed. The same rules and game screen also run [without a server](https://qasdfyk.github.io/catan-analysis-engine/play.html), one player against three bots.

## License

MIT. Catan is a trademark of its owner; this is a non-commercial fan project, not affiliated with it.
