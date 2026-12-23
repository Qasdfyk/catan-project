# Design notes

The decisions that shaped the system, what they cost, and what is still missing.

## One authority, and clients that only ask

All game state and every rule live in the game server (`server/`, Rust). The browser, the
gateway and the bots never decide anything: they send an intent, and the server answers with a new state
or a refusal. The server also computes the legal moves for each seat, so the board highlights
and the bots read the same list, and the UI cannot drift from the rules.

## The path of an action

1. The browser sends `{action, payload}` to the gateway over a WebSocket.
2. The gateway forwards it over HTTP with the seat's token.
3. The backend takes the room's Redis lock, loads the state, checks the token, applies the
   action and saves the result.
4. Still under the lock, it appends one event to the Redis stream `catan:events`: the public
   state plus a private part for each seat.
5. Every gateway reads the whole stream and sends each of its clients the public state and
   only that client's private part.

Appending under the lock gives each room a total order of events. A `version` number covers
the one race that is left, when a client reconnects and an event overtakes its snapshot.

## Events go through a stream, chat through pub/sub

Each gateway reads the stream with `XREAD BLOCK` and remembers the ID of the last event it
delivered. A plain reader fits better than a consumer group, because every gateway needs every
event. A new gateway starts at the end of the stream: it has no clients yet, and each client
starts from a snapshot. When its Redis connection drops, it waits with backoff and reads on
from the last ID, so nothing is lost. `gateway/internal/server/events_redis_test.go` checks
that by killing the reader's connection over and over while 3,000 events go through.

The backend caps the stream with `XADD MAXLEN ~ 10000` (`EVENTS_STREAM_MAXLEN`), so Redis
memory stays bounded, at about 10,000 events of a few kB each. The cost is that a gateway
more than that far behind finds events trimmed before it read them. It cannot tell which
rooms they were for, so it fetches a new snapshot for every connected client, the same one a
client gets when it connects, and disconnects any client whose snapshot fails, so the
browser reconnects. It notices a trim when the oldest entry kept is newer than the last one
it delivered. That check costs an `XINFO STREAM` call, so it runs only after a full batch of
100, at the start and after an error: a shorter batch means the gateway had caught up.

Chat stays on pub/sub. A client that misses a message gets the room's last 50 when it
reconnects, which is all the history chat promises.

## Why state is reloaded for every action

The game server keeps nothing in memory between requests. An action costs Redis round trips
and a deserialization (about 2,500 actions per second on one thread of the Rust server, about
300 for one worker of the FastAPI app, [benchmarks](benchmarks.md)), but any process can serve
any room, a crash loses nothing, and processes can be added without sticky sessions. For a
turn-based game that is a good trade.

## Two servers behind one contract

`server/` is the game server rewritten in Rust (axum, tokio, redis-rs), and the default since
2026-12-03. It keeps every part of the contract the rest of the stack depends on: the HTTP
API with its statuses and messages, the Redis keys and lock, the `catan:events` stream and
the record files. The gateway, the bots, the frontend and the end-to-end test therefore do
not know which server runs, and a room saved by one loads in the other.

The FastAPI app in `backend/` is no longer started, but it stays as the reference the tests
compare against: the rules by a differential test against `game.py` in one process, the
rooms by running the same integration tests against both servers (`CATAN_SERVER=rust`). A
change to the rules is written twice, and the test says at once where the two disagree.
The rules also exist a third time, in C++ in the analysis engine; `server/difftest_cpp.py`
plays tens of thousands of random games through Rust and C++ side by side, which the slow
Python could never cover.

### Why Rust for the server and C++ for the engine

- **The server:** a profile of the FastAPI app put 80% of an action's CPU in the rules and the
  legal moves of every seat. Rewritten with fixed tables and bitmasks, the same work takes
  65 µs instead of 2,249 µs, and the whole stack serves 8× the actions per thread. The rest
  of the gain is in what a service needs: one small binary, steady memory (50–115 MB against
  70 MB per Python worker), and phases as enums with data, so states the old dictionaries
  allowed no longer compile.
- **The engine stays in C++**: it already runs at about 10,800 whole games per second per
  core, ships to the browser through Emscripten, and has its own tests and benchmarks.
  Rewriting it would cost weeks for no speed, so the two languages share nothing but the
  record format and the differential test.
- **What it did not change:** at the size of a friends' game a player notices no difference.
  The gain is throughput per process, memory, tests and types.

### The rules without a server

The rules crate knows nothing of HTTP or Redis, so it also compiles to WebAssembly
(`server/rules-wasm`). A page that loads it has the server's authority in the browser: it checks
every action, gives each seat only the view it may see and writes the same game record. The
analysis engine's site uses it for a game against bots, with this repository's `GameScreen`
on top. Only one person can play there, because the page itself holds every hand.

## Sessions

A seat is identified by a secret token, checked on every action, so taking a seat over ends
the old session at once. Other players only see seat numbers. A token lives in
`sessionStorage`, which keeps each tab a separate player and makes local testing easy.

Returning to a game needs only the name, so there are no accounts, but anyone who knows the
room link and a name could take a seat that is not connected. That is acceptable between
friends, and not for a public service.

## Seats do not move

The gateway remembers a connection's seat and routes private state by it, so a seat number
must never change. Bots can therefore only be removed from the last seat. The alternative was
to have the gateway track seat changes, which is more code to protect a rare lobby action.

## Bots are ordinary clients

A bot connects to the gateway like a browser and picks from the moves the server lists as
legal. It has its own heuristics, but no rule is written twice, and the easy, medium and hard
bots cannot cheat because they only see their own view. If the server refuses a move, a
fallback does only what cannot fail, which keeps a bug in the strategy from stopping a game.

The expert bot is the exception, by design. It searches its moves in
[catan-analysis-engine](https://github.com/Qasdfyk/catan-analysis-engine), which needs the
history of the game to know what its seat has seen of the other hands. So on its move it reads
the record of the running game from `POST /internal/rooms/{id}/record` (internal key only) and
hands it to `catan_expert`, a separate C++ program the bots service keeps running and talks to
over stdin and stdout. The record holds hidden cards; the engine reads only what the seat
could know, which its tests check (a search does not change when only hidden cards do). The
hard bot decides first whether the seat has a move at all, and plays instead whenever the
engine fails or is not installed, so an expert seat never stalls a game. Details:
[docs/expert.md](https://github.com/Qasdfyk/catan-analysis-engine/blob/main/docs/expert.md)
in the engine.

The backend asks for a bot by adding an entry to the Redis stream `catan:bots`, which the bot
service reads as the consumer group `bots`. An entry stays pending while its bot plays and is
acknowledged only when the seat is over, so a summon is kept while the service is down and
any number of instances can share the seats. Each instance refreshes its pending entries every
30 s, and claims entries idle for 2 minutes, which are those of an instance that stopped. A
bot whose entry another instance claimed stops, so a seat has one bot. The group starts at the
beginning of the stream, so seats summoned before the service first ran are played too.

An instance is named by `BOTS_CONSUMER` or its host name, and resumes the seats pending under
its name at once on start. If another live instance holds the name, a random suffix is added.
Every instance also runs the turn timer, which is safe because the backend ends a turn only
once its deadline has passed.

## Failure behaviour

| Failure | What happens |
| --- | --- |
| A tab closes | The seat shows as offline. The player returns by name, or anyone hands the seat to a bot |
| The gateway restarts | Clients reconnect with backoff and resync from a snapshot |
| A gateway loses Redis for a while | It reads on from its last event when Redis is back; if the stream was trimmed past that, every client gets a new snapshot |
| A client cannot keep up | Its connection is dropped, so it cannot block others, and it resyncs on reconnect |
| The bot service restarts | Bots resume their seats at once after a clean stop, within about 2 minutes after a crash |
| One of several bot instances dies | The others take its seats over within about 2 minutes |
| A gateway crashes | Presence keys expire within 45 s, which frees its seats |
| The room lock times out | The action is refused with 503, and nothing changes |
| More requests than the server can work on | Up to 256 run at once; the next waits up to 1 s for a slot, then gets 503 "The server is busy, try again.", which the gateway passes to the player ([benchmarks](benchmarks.md), "Overload") |

## Known limits

- Redis is a single point of failure. Room events survive a dropped connection, but chat is
  still delivered at most once, and a message sent while a gateway is cut off reaches its
  clients only with the history on their next connection.
- An offline player is replaced only when someone asks for it. The turn timer, if the room
  has one, only finishes their turns.
- The bot stream is capped at about 10,000 entries. A seat summoned that many summons ago and
  still playing loses its entry, and is not resumed if its instance then dies.
- A bot instance cut off from Redis for over 2 minutes keeps playing its seats until it can
  reach Redis again, while another instance plays them too.
- Bots play by heuristics and do not make trade offers of their own.
- REST endpoints have no rate limit, and there are no accounts.
- Under overload the server refuses only what waits over a second for a slot, so up to that
  point it gets slower rather than refusing. For a turn-based game a slower turn is better
  than an error ([benchmarks](benchmarks.md), "Overload").
- A request whose client hangs up gives its admission slot back at once, while its work
  finishes in a task of its own (`server/README.md`). The cap can then be exceeded by such
  tasks, for at most the 5 s a request waits for a room lock.
- The three implementations of the rules (Rust, Python, C++) are checked against each other,
  not against an outside reference: a rule all three get wrong the same way goes unnoticed.
